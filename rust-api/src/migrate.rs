use deadpool_postgres::Pool;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use time::OffsetDateTime;

const CREATE_PRISMA_MIGRATIONS_TABLE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS "_prisma_migrations" (
    "id"                    VARCHAR(36) PRIMARY KEY NOT NULL,
    "checksum"              VARCHAR(64) NOT NULL,
    "finished_at"           TIMESTAMPTZ,
    "migration_name"        VARCHAR(255) NOT NULL,
    "logs"                  TEXT,
    "rolled_back_at"        TIMESTAMPTZ,
    "started_at"            TIMESTAMPTZ NOT NULL DEFAULT now(),
    "applied_steps_count"   INTEGER NOT NULL DEFAULT 0
)
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationFile {
    pub name: String,
    pub sql: String,
    pub checksum: String,
    pub statement_count: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationStatus {
    pub migrations_dir: String,
    pub total_on_disk: usize,
    pub applied: Vec<String>,
    pub pending: Vec<String>,
    pub unfinished: Vec<String>,
    pub checksum_mismatches: Vec<String>,
    /// Applied here but absent from this release.
    pub unexpected: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationApplyReport {
    pub migrations_dir: String,
    pub total_on_disk: usize,
    pub already_applied: usize,
    pub applied_now: Vec<String>,
}

pub fn compute_checksum(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// The first bytes of this migration had mixed line endings; the SQL is the same.
const FIRST_SOURCE_COMMISSION: (&str, &str) = (
    "20260516090000_source_commission",
    "578975509b6eede77797d42ece4d3f93ee5635c8b218abb4894b7191537efae7",
);
const CURRENT_SOURCE_COMMISSION: &str =
    "d31229374b52e7a29228b90fe34afbb9d664a9acdee31c530a3a3288f068ba9b";

fn checksum_matches(migration: &MigrationFile, applied: &str) -> bool {
    applied == migration.checksum
        || ((migration.name.as_str(), applied) == FIRST_SOURCE_COMMISSION
            && migration.checksum == CURRENT_SOURCE_COMMISSION)
}

/// What differs between the applied migrations (name and checksum) and this release.
fn compare_history(
    migrations: &[MigrationFile],
    mut applied: HashMap<String, String>,
) -> HistoryDifference {
    let mut difference = HistoryDifference::default();
    for migration in migrations {
        match applied.remove(&migration.name) {
            Some(checksum) if checksum_matches(migration, &checksum) => {}
            Some(_) => difference.changed.push(migration.name.clone()),
            None => difference.missing.push(migration.name.clone()),
        }
    }
    difference.unexpected = applied.into_keys().collect();
    difference.unexpected.sort();
    difference
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct HistoryDifference {
    pub missing: Vec<String>,
    pub changed: Vec<String>,
    pub unexpected: Vec<String>,
}

/// Compares applied migrations with the ones shipped beside this program, which do
/// not change while it runs.
pub fn shipped_history_difference(
    applied: HashMap<String, String>,
) -> Result<HistoryDifference, String> {
    static SHIPPED: OnceLock<Result<Vec<MigrationFile>, String>> = OnceLock::new();
    let shipped = SHIPPED
        .get_or_init(|| resolve_migrations_dir(None).and_then(|dir| discover_migrations(&dir)));
    shipped
        .as_deref()
        .map(|migrations| compare_history(migrations, applied))
        .map_err(Clone::clone)
}

pub fn resolve_migrations_dir(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(dir) = explicit {
        if dir.is_dir() {
            return Ok(dir.to_path_buf());
        }
        return Err(format!(
            "Specified migrations directory does not exist: {}",
            dir.display()
        ));
    }

    if let Ok(env_dir) = env::var("MIGRATIONS_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_dir() {
                return Ok(path);
            }
            return Err(format!(
                "MIGRATIONS_DIR does not exist or is not a directory: {}",
                path.display()
            ));
        }
    }

    let prisma_default = PathBuf::from("prisma/migrations");
    if prisma_default.is_dir() {
        return Ok(prisma_default);
    }

    let local_default = PathBuf::from("migrations");
    if local_default.is_dir() {
        return Ok(local_default);
    }

    Err(
        "Unable to locate migrations directory. Pass --migrations-dir <path> or set MIGRATIONS_DIR."
            .to_owned(),
    )
}

pub fn discover_migrations(dir: &Path) -> Result<Vec<MigrationFile>, String> {
    if !dir.is_dir() {
        return Err(format!(
            "Migrations directory does not exist: {}",
            dir.display()
        ));
    }

    let entries = fs::read_dir(dir).map_err(|err| {
        format!(
            "Failed to read migrations directory {}: {err}",
            dir.display()
        )
    })?;

    let mut migrations = Vec::new();
    for entry_res in entries {
        let entry =
            entry_res.map_err(|err| format!("Failed to read entry in {}: {err}", dir.display()))?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name_os) = path.file_name() else {
            continue;
        };
        let Some(name) = name_os.to_str() else {
            return Err(format!(
                "Migration folder name is not valid UTF-8: {}",
                path.display()
            ));
        };
        if name.starts_with('.') {
            continue;
        }

        let sql_path = path.join("migration.sql");
        if !sql_path.is_file() {
            continue;
        }

        let raw_bytes = fs::read(&sql_path)
            .map_err(|err| format!("Failed to read {}: {err}", sql_path.display()))?;
        let checksum = compute_checksum(&raw_bytes);
        let sql = String::from_utf8(raw_bytes)
            .map_err(|err| format!("Migration {} is not valid UTF-8: {err}", sql_path.display()))?;

        let statements = split_sql_statements(&sql)
            .map_err(|err| format!("Invalid SQL in migration {name}: {err}"))?;
        let statement_count = i32::try_from(statements.len()).unwrap_or(i32::MAX);

        migrations.push(MigrationFile {
            name: name.to_owned(),
            sql,
            checksum,
            statement_count,
        });
    }

    migrations.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(migrations)
}

/// Splits a PostgreSQL migration script into individual executable statements
/// while respecting single-quoted strings, double-quoted identifiers,
/// dollar-quoted blocks (`$$...$$`, `$tag$...$tag$`), line comments (`--`),
/// and nested block comments (`/* ... */`).
pub fn split_sql_statements(sql: &str) -> Result<Vec<String>, String> {
    let bytes = sql.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut start = 0;
    let mut statements = Vec::new();

    while i < len {
        match bytes[i] {
            b'-' if i + 1 < len && bytes[i + 1] == b'-' => {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < len && bytes[i + 1] == b'*' => {
                i += 2;
                let mut depth = 1usize;
                while i < len && depth > 0 {
                    if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                        depth += 1;
                        i += 2;
                    } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                        depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                if depth != 0 {
                    return Err("Unterminated block comment /* ... */".to_owned());
                }
            }
            b'\'' => {
                i += 1;
                let mut closed = false;
                while i < len {
                    if bytes[i] == b'\'' {
                        if i + 1 < len && bytes[i + 1] == b'\'' {
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                if !closed {
                    return Err("Unterminated single-quoted string literal".to_owned());
                }
            }
            b'"' => {
                i += 1;
                let mut closed = false;
                while i < len {
                    if bytes[i] == b'"' {
                        if i + 1 < len && bytes[i + 1] == b'"' {
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                if !closed {
                    return Err("Unterminated double-quoted identifier".to_owned());
                }
            }
            b'$' => {
                if let Some((tag_end, tag)) = parse_dollar_tag(bytes, i) {
                    i = tag_end;
                    let mut closed = false;
                    while i < len {
                        if bytes[i] == b'$'
                            && i + tag.len() <= len
                            && &bytes[i..i + tag.len()] == tag
                        {
                            i += tag.len();
                            closed = true;
                            break;
                        }
                        i += 1;
                    }
                    if !closed {
                        return Err("Unterminated dollar-quoted string block".to_owned());
                    }
                } else {
                    i += 1;
                }
            }
            b';' => {
                let candidate = &sql[start..i];
                if let Some(cleaned) = extract_non_empty_statement(candidate) {
                    statements.push(cleaned);
                }
                i += 1;
                start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    if start < len
        && let Some(cleaned) = extract_non_empty_statement(&sql[start..])
    {
        statements.push(cleaned);
    }

    Ok(statements)
}

fn parse_dollar_tag(bytes: &[u8], start: usize) -> Option<(usize, &[u8])> {
    let len = bytes.len();
    if start >= len || bytes[start] != b'$' {
        return None;
    }
    let mut j = start + 1;
    if j < len && bytes[j] == b'$' {
        return Some((j + 1, &bytes[start..=j]));
    }
    if j >= len || !(bytes[j].is_ascii_alphabetic() || bytes[j] == b'_') {
        return None;
    }
    j += 1;
    while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    if j < len && bytes[j] == b'$' {
        Some((j + 1, &bytes[start..=j]))
    } else {
        None
    }
}

fn extract_non_empty_statement(segment: &str) -> Option<String> {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Check whether the segment contains any non-comment, non-whitespace token.
    let bytes = trimmed.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
        } else if i + 1 < len && bytes[i] == b'-' && bytes[i + 1] == b'-' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if i + 1 < len && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < len && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else {
            return Some(trimmed.to_owned());
        }
    }

    None
}

fn generate_uuid_v4() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|err| format!("Failed to generate migration UUID: {err}"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let encoded = hex::encode(bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &encoded[0..8],
        &encoded[8..12],
        &encoded[12..16],
        &encoded[16..20],
        &encoded[20..32]
    ))
}

fn format_pg_error(err: &tokio_postgres::Error) -> String {
    if let Some(db_err) = err.as_db_error() {
        format!("{} ({})", db_err.message(), db_err.code().code())
    } else {
        err.to_string()
    }
}

async fn ensure_migrations_table(client: &tokio_postgres::Client) -> Result<(), String> {
    client
        .batch_execute("SET search_path = public, pg_catalog;")
        .await
        .map_err(|err| format!("Failed to set search_path: {}", format_pg_error(&err)))?;
    client
        .batch_execute(CREATE_PRISMA_MIGRATIONS_TABLE_SQL)
        .await
        .map_err(|err| {
            format!(
                "Failed to ensure _prisma_migrations table: {}",
                format_pg_error(&err)
            )
        })
}

pub async fn get_migration_status(pool: &Pool, dir: &Path) -> Result<MigrationStatus, String> {
    let migrations = discover_migrations(dir)?;
    let client = pool
        .get()
        .await
        .map_err(|err| format!("Failed to acquire database connection: {err}"))?;
    ensure_migrations_table(&client).await?;

    let applied_rows = client
        .query(
            r#"SELECT "migration_name", "checksum"
               FROM "_prisma_migrations"
               WHERE "finished_at" IS NOT NULL AND "rolled_back_at" IS NULL"#,
            &[],
        )
        .await
        .map_err(|err| format!("Failed to query applied migrations: {err}"))?;

    let mut applied_map: HashMap<String, String> = HashMap::with_capacity(applied_rows.len());
    for row in applied_rows {
        let name: String = row.get(0);
        let checksum: String = row.get(1);
        applied_map.insert(name, checksum);
    }

    let unfinished_rows = client
        .query(
            r#"SELECT "migration_name"
               FROM "_prisma_migrations"
               WHERE "finished_at" IS NULL AND "rolled_back_at" IS NULL
               ORDER BY "started_at" ASC, "migration_name" ASC"#,
            &[],
        )
        .await
        .map_err(|err| format!("Failed to query unfinished migrations: {err}"))?;

    let unfinished: Vec<String> = unfinished_rows.into_iter().map(|row| row.get(0)).collect();

    let applied = migrations
        .iter()
        .map(|migration| migration.name.clone())
        .filter(|name| applied_map.contains_key(name))
        .collect();
    let difference = compare_history(&migrations, applied_map);

    Ok(MigrationStatus {
        migrations_dir: dir.display().to_string(),
        total_on_disk: migrations.len(),
        applied,
        pending: difference.missing,
        unfinished,
        checksum_mismatches: difference.changed,
        unexpected: difference.unexpected,
    })
}

pub async fn apply_pending_migrations(
    pool: &Pool,
    dir: &Path,
) -> Result<MigrationApplyReport, String> {
    let migrations = discover_migrations(dir)?;
    let mut client = pool
        .get()
        .await
        .map_err(|err| format!("Failed to acquire database connection: {err}"))?;
    ensure_migrations_table(&client).await?;

    let unfinished_rows = client
        .query(
            r#"SELECT "migration_name"
               FROM "_prisma_migrations"
               WHERE "finished_at" IS NULL AND "rolled_back_at" IS NULL
               ORDER BY "started_at" ASC, "migration_name" ASC"#,
            &[],
        )
        .await
        .map_err(|err| format!("Failed to query unfinished migrations: {err}"))?;

    if !unfinished_rows.is_empty() {
        let names: Vec<String> = unfinished_rows.into_iter().map(|row| row.get(0)).collect();
        return Err(format!(
            "Refusing to apply migrations while unfinished migrations exist: {}",
            names.join(", ")
        ));
    }

    let applied_rows = client
        .query(
            r#"SELECT "migration_name"
               FROM "_prisma_migrations"
               WHERE "finished_at" IS NOT NULL AND "rolled_back_at" IS NULL"#,
            &[],
        )
        .await
        .map_err(|err| format!("Failed to query applied migrations: {err}"))?;

    let applied_names: HashSet<String> = applied_rows.into_iter().map(|row| row.get(0)).collect();
    let mut already_applied = 0usize;
    let mut applied_now = Vec::new();

    for migration in &migrations {
        if applied_names.contains(&migration.name) {
            already_applied += 1;
            continue;
        }

        let started_at = OffsetDateTime::now_utc();
        let tx = client
            .transaction()
            .await
            .map_err(|err| format!("Failed to begin transaction for {}: {err}", migration.name))?;

        tx.batch_execute(
            "SET LOCAL search_path = public, pg_catalog; SET LOCAL statement_timeout = 0; SET LOCAL lock_timeout = 0;",
        )
        .await
        .map_err(|err| {
            format!(
                "Failed to configure transaction timeouts for {}: {}",
                migration.name,
                format_pg_error(&err)
            )
        })?;

        tx.batch_execute(&migration.sql).await.map_err(|err| {
            format!(
                "Migration {} failed: {}",
                migration.name,
                format_pg_error(&err)
            )
        })?;

        let finished_at = OffsetDateTime::now_utc();
        let id = generate_uuid_v4()?;

        tx.execute(
            r#"INSERT INTO "_prisma_migrations"
                ("id", "checksum", "finished_at", "migration_name", "logs", "rolled_back_at", "started_at", "applied_steps_count")
               VALUES ($1, $2, $3, $4, NULL, NULL, $5, $6)"#,
            &[
                &id,
                &migration.checksum,
                &finished_at,
                &migration.name,
                &started_at,
                &migration.statement_count,
            ],
        )
        .await
        .map_err(|err| {
            format!(
                "Failed to record migration {} in _prisma_migrations: {err}",
                migration.name
            )
        })?;

        tx.commit()
            .await
            .map_err(|err| format!("Failed to commit migration {}: {err}", migration.name))?;

        eprintln!("migration_applied name={}", migration.name);
        applied_now.push(migration.name.clone());
    }

    Ok(MigrationApplyReport {
        migrations_dir: dir.display().to_string(),
        total_on_disk: migrations.len(),
        already_applied,
        applied_now,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn history_must_be_the_shipped_one() {
        let file = |name: &str, checksum: &str| MigrationFile {
            name: name.to_owned(),
            sql: String::new(),
            checksum: checksum.to_owned(),
            statement_count: 1,
        };
        let applied = |entries: &[(&str, &str)]| {
            entries
                .iter()
                .map(|(name, checksum)| ((*name).to_owned(), (*checksum).to_owned()))
                .collect::<HashMap<_, _>>()
        };
        let shipped = [file("1_a", "aa"), file("2_b", "bb")];
        assert_eq!(
            compare_history(&shipped, applied(&[("1_a", "aa"), ("2_b", "bb")])),
            HistoryDifference::default()
        );
        assert_eq!(
            compare_history(&shipped, applied(&[("1_a", "other"), ("3_c", "cc")])),
            HistoryDifference {
                missing: vec!["2_b".to_owned()],
                changed: vec!["1_a".to_owned()],
                unexpected: vec!["3_c".to_owned()],
            }
        );
        // Only the recorded first version of that one migration is accepted.
        let (name, first) = FIRST_SOURCE_COMMISSION;
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../prisma/migrations");
        let on_disk = discover_migrations(&folder).unwrap();
        let current = on_disk.iter().find(|item| item.name == name).unwrap();
        assert!(checksum_matches(current, first));
        assert!(checksum_matches(current, CURRENT_SOURCE_COMMISSION));
        assert!(!checksum_matches(current, "00"));
        assert!(!checksum_matches(&file("1_a", "aa"), first));
        assert!(!checksum_matches(&file(name, "edited"), first));
    }

    #[test]
    fn checksum_matches_known_sha256_hex() {
        // SHA-256("SELECT 1;\n")
        let digest = compute_checksum(b"SELECT 1;\n");
        assert_eq!(digest.len(), 64);
        assert_eq!(
            digest,
            "b4e0497804e46e0a0b0b8c31975b062152d551bac49c3c2e80932567b4085dcd"
        );
        assert_eq!(
            compute_checksum(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn uuid_v4_has_standard_36_char_format() {
        let id = generate_uuid_v4().unwrap();
        assert_eq!(id.len(), 36);
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0].len(), 8);
        assert_eq!(parts[1].len(), 4);
        assert_eq!(parts[2].len(), 4);
        assert_eq!(parts[3].len(), 4);
        assert_eq!(parts[4].len(), 12);
        assert!(parts[2].starts_with('4'));
    }

    #[test]
    fn discovers_and_sorts_migration_folders_ignoring_lock_files() {
        let unique = format!("codexdentist_migrate_test_{}", std::process::id());
        let temp_dir = env::temp_dir().join(unique);
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(temp_dir.join("20260502_second")).unwrap();
        fs::create_dir_all(temp_dir.join("20260501_first")).unwrap();
        fs::create_dir_all(temp_dir.join(".hidden_dir")).unwrap();
        fs::create_dir_all(temp_dir.join("empty_folder")).unwrap();

        fs::write(
            temp_dir.join("migration_lock.toml"),
            "provider = \"postgresql\"\n",
        )
        .unwrap();
        fs::write(
            temp_dir.join("20260502_second/migration.sql"),
            "ALTER TABLE \"Patient\" ADD COLUMN \"nick\" TEXT;\n",
        )
        .unwrap();
        fs::write(
            temp_dir.join("20260501_first/migration.sql"),
            "-- initial\nCREATE TABLE \"Test\" (\"id\" TEXT PRIMARY KEY);\nCREATE INDEX \"idx_test\" ON \"Test\" (\"id\");\n",
        )
        .unwrap();
        fs::write(temp_dir.join(".hidden_dir/migration.sql"), "SELECT 1;").unwrap();

        let discovered = discover_migrations(&temp_dir).unwrap();
        assert_eq!(discovered.len(), 2);
        assert_eq!(discovered[0].name, "20260501_first");
        assert_eq!(discovered[0].statement_count, 2);
        assert_eq!(discovered[1].name, "20260502_second");
        assert_eq!(discovered[1].statement_count, 1);
        assert_eq!(discovered[0].checksum.len(), 64);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn splits_sql_statements_with_dollar_quotes_strings_and_comments() {
        let sql = r#"
            -- leading comment with ; semicolon
            CREATE TABLE "A" ("id" TEXT PRIMARY KEY, "note" TEXT DEFAULT 'a;b''c');
            /* nested /* block ; comment */ still comment */
            DO $$
            BEGIN
                IF NOT EXISTS (SELECT 1 FROM "A" WHERE "id" = 'x;y') THEN
                    INSERT INTO "A" ("id") VALUES ('1');
                END IF;
            END
            $$;
            DO $fn$
            BEGIN
                PERFORM 1;
            END
            $fn$;
            -- trailing comment only
        "#;

        let stmts = split_sql_statements(sql).unwrap();
        assert_eq!(stmts.len(), 3);
        assert!(stmts[0].contains("CREATE TABLE"));
        assert!(stmts[1].starts_with("/* nested") || stmts[1].contains("DO $$"));
        assert!(stmts[2].starts_with("DO $fn$"));
    }

    #[test]
    fn rejects_unterminated_sql_constructs() {
        assert!(split_sql_statements("SELECT 'unterminated").is_err());
        assert!(split_sql_statements("SELECT \"unterminated").is_err());
        assert!(split_sql_statements("/* unterminated comment").is_err());
        assert!(split_sql_statements("DO $$ BEGIN PERFORM 1;").is_err());
    }

    #[test]
    fn validates_all_workspace_prisma_migrations_on_disk() {
        let workspace_migrations = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("prisma")
            .join("migrations");
        if !workspace_migrations.is_dir() {
            return;
        }
        let discovered = discover_migrations(&workspace_migrations).unwrap();
        assert!(
            !discovered.is_empty(),
            "expected workspace prisma/migrations to contain migrations"
        );
        for m in &discovered {
            assert_eq!(m.checksum.len(), 64);
            assert!(
                m.statement_count >= 1,
                "migration {} had 0 statements",
                m.name
            );
        }
    }
}
