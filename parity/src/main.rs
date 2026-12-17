#![forbid(unsafe_code)]

#[cfg(unix)]
mod files;

use postgres::{Client, Config, IsolationLevel, NoTls, Transaction};
use std::{env, io::BufRead, process::ExitCode, time::Duration};

type Check<T> = Result<T, &'static str>;

const USAGE: &str = "Compare two quiescent restores on one isolated 127.0.0.1 server.
Set CD_PARITY_PORT, CD_PARITY_USER, CD_PARITY_PASSWORD, CD_PARITY_SOURCE, CD_PARITY_TARGET.
Use a dedicated SELECT-only role and distinct lowercase database names ending in _copy.";

fn valid_name(s: &str) -> bool {
    (6..=63).contains(&s.len())
        && s.ends_with("_copy")
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn snapshot<'a>(db: &'a mut Client, expected_db: &str) -> Check<Transaction<'a>> {
    let mut tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(IsolationLevel::RepeatableRead)
        .start()
        .map_err(|_| "Cannot open read-only snapshot")?;
    // Fail on row-level filtering instead of silently comparing partial copies.
    tx.batch_execute(
        "SET LOCAL search_path = pg_catalog; SET LOCAL row_security = off;
        SET LOCAL TimeZone = 'UTC'; SET LOCAL DateStyle = 'ISO, YMD';
        SET LOCAL bytea_output = 'hex'; SET LOCAL lock_timeout = '5s';
        SET LOCAL statement_timeout = '10min'",
    )
    .map_err(|_| "Cannot initialize snapshot")?;
    let covered: bool = tx
        .query_one(
            concat!(
                "SELECT (",
                include_str!("../../shape.sql"),
                ") ",
                include_str!("coverage.sql")
            ),
            &[&expected_db],
        )
        .and_then(|r| r.try_get(0))
        .map_err(|_| "Cannot check coverage")?;
    if !covered {
        return Err("Unsupported schema, missing coverage or excessive privileges");
    }
    Ok(tx)
}

fn strings(tx: &mut Transaction, sql: &str) -> Check<Vec<String>> {
    tx.query(sql, &[])
        .map_err(|_| "Cannot read schema")?
        .into_iter()
        .map(|r| r.try_get(0).map_err(|_| "Invalid metadata"))
        .collect()
}

fn compare(left: impl BufRead, right: impl BufRead) -> Check<()> {
    let mut source = left.split(b'\n');
    let mut target = right.split(b'\n');
    loop {
        match (source.next(), target.next()) {
            (None, None) => return Ok(()),
            (Some(Err(_)), _) | (_, Some(Err(_))) => return Err("Row stream failed"),
            (Some(Ok(a)), Some(Ok(b))) if a == b => (),
            _ => return Err("Row contents or multiplicity differ"),
        }
    }
}

fn run() -> Check<()> {
    let setting = |name| env::var(name).ok().filter(|s| !s.is_empty()).ok_or(USAGE);
    let source = setting("CD_PARITY_SOURCE")?;
    let target = setting("CD_PARITY_TARGET")?;
    if env::args_os().len() != 1 || source == target || !valid_name(&source) || !valid_name(&target)
    {
        return Err(USAGE);
    }
    let mut config = Config::new();
    config
        .host("127.0.0.1")
        .port(setting("CD_PARITY_PORT")?.parse().map_err(|_| USAGE)?)
        .user(&setting("CD_PARITY_USER")?)
        .password(setting("CD_PARITY_PASSWORD")?)
        .connect_timeout(Duration::from_secs(5));
    let mut connect = |name: &str| {
        config
            .dbname(name)
            .connect(NoTls)
            .map_err(|_| "Cannot connect to isolated copies")
    };
    let mut a = connect(&source)?;
    let mut b = connect(&target)?;
    let mut left = snapshot(&mut a, &source)?;
    let mut right = snapshot(&mut b, &target)?;
    let catalog = include_str!("catalog.sql");
    if strings(&mut left, catalog)? != strings(&mut right, catalog)? {
        return Err("Schema definitions differ");
    }
    let tables = strings(
        &mut left,
        "SELECT quote_ident(relname) FROM pg_class
        WHERE relnamespace = 'public'::regnamespace AND relkind = 'r' ORDER BY relname",
    )?;
    for table in tables {
        // Hash the complete composite on the server. Sorting the multiset preserves duplicate
        // counts while keeping plaintext rows out of the client, network and diagnostics.
        let sql = format!(
            "COPY (SELECT sha256(convert_to(ROW(t.*)::text, 'UTF8'))
            FROM ONLY public.{table} AS t ORDER BY 1) TO STDOUT"
        );
        compare(
            left.copy_out(&sql).map_err(|_| "Cannot stream source")?,
            right.copy_out(&sql).map_err(|_| "Cannot stream target")?,
        )?;
    }
    if env::var_os("CD_FILES_SOURCE").is_some()||env::var_os("CD_FILES_TARGET").is_some()||
        left.query_one(r#"SELECT EXISTS(SELECT FROM public."PatientFile" WHERE "storageProvider"='local' OR "sourceType"='LOCAL_UPLOAD') OR EXISTS(SELECT FROM public."StaffProfile" WHERE "avatarStorageProvider"='local')"#,&[]).map_err(|_|"Cannot verify private storage coverage")?.get::<_,bool>(0){
        #[cfg(unix)]
        {
            files::verify(&mut left)?;
            println!("Private local snapshots and referenced file checks passed.");
        }
        #[cfg(not(unix))]
        return Err("Use Unix for local patient file verification with CD_FILES_SOURCE and CD_FILES_TARGET");
    }
    left.rollback()
        .map_err(|_| "Cannot close source snapshot")?;
    right.rollback().map_err(|_| "Cannot close target snapshot")
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("Public schema checks and complete row digest comparison passed.");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_copy_names_only() {
        assert!(valid_name("clinic_1_copy"));
        for name in [
            "clinic",
            "_copy",
            "db\n_copy",
            "a:5432_copy",
            &"x".repeat(64),
        ] {
            assert!(!valid_name(name));
        }
    }

    #[test]
    fn reject_content_or_multiplicity_changes() {
        let rows = &b"a\nb\n"[..];
        assert!(compare(rows, rows).is_ok());
        assert!(compare(rows, &b"a\nc\n"[..]).is_err());
        assert!(compare(rows, &b"a\nb\nb\n"[..]).is_err());
        assert!(compare(rows, &b"a\n"[..]).is_err());
    }
}
