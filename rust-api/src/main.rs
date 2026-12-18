use codexdentist_api::config::AppConfig;
use codexdentist_api::db::create_pool;
use codexdentist_api::migrate::{
    apply_pending_migrations, get_migration_status, resolve_migrations_dir,
};
use codexdentist_api::{AppState, build_router};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use tokio::net::TcpListener;

const DEFAULT_DEV_DATABASE_URL: &str =
    "postgresql://postgres:postgres@localhost:5432/vietnam_dental_suite?schema=public";

enum CliCommand {
    Serve,
    Migrate { migrations_dir: Option<PathBuf> },
    MigrateStatus { migrations_dir: Option<PathBuf> },
    Help,
}

fn parse_cli_args<I>(args: I) -> Result<CliCommand, String>
where
    I: IntoIterator<Item = String>,
{
    let mut iter = args.into_iter();
    let Some(first) = iter.next() else {
        return Ok(CliCommand::Serve);
    };

    let mut mode = match first.as_str() {
        "--migrate" => "migrate",
        "--migrate-status" => "migrate-status",
        "--help" | "-h" => return Ok(CliCommand::Help),
        other => {
            return Err(format!(
                "Unknown argument '{other}'. Use --migrate, --migrate-status, or --help."
            ));
        }
    };

    let mut migrations_dir: Option<PathBuf> = None;
    while let Some(arg) = iter.next() {
        if arg == "--migrations-dir" {
            let Some(val) = iter.next() else {
                return Err("--migrations-dir requires a path argument.".to_owned());
            };
            migrations_dir = Some(PathBuf::from(val));
        } else if let Some(val) = arg.strip_prefix("--migrations-dir=") {
            if val.is_empty() {
                return Err("--migrations-dir requires a non-empty path.".to_owned());
            }
            migrations_dir = Some(PathBuf::from(val));
        } else if arg == "--help" || arg == "-h" {
            mode = "help";
            break;
        } else {
            return Err(format!("Unexpected argument '{arg}'."));
        }
    }

    match mode {
        "migrate" => Ok(CliCommand::Migrate { migrations_dir }),
        "migrate-status" => Ok(CliCommand::MigrateStatus { migrations_dir }),
        _ => Ok(CliCommand::Help),
    }
}

fn resolve_database_url_for_cli() -> Result<String, String> {
    let is_production = matches!(env::var("NODE_ENV").as_deref(), Ok("production"))
        || matches!(env::var("RUST_ENV").as_deref(), Ok("production"));

    if let Ok(url) = env::var("DATABASE_URL") {
        let trimmed = url.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }

    if is_production {
        return Err("DATABASE_URL is required in production.".to_owned());
    }

    Ok(DEFAULT_DEV_DATABASE_URL.to_owned())
}

fn print_usage() {
    eprintln!(
        "Usage:\n  codexdentist-api                                        Start HTTP API server\n  codexdentist-api --migrate [--migrations-dir <path>]    Apply pending SQL migrations\n  codexdentist-api --migrate-status [--migrations-dir <path>]  Show migration status"
    );
}

#[tokio::main]
async fn main() -> ExitCode {
    let command = match parse_cli_args(env::args().skip(1)) {
        Ok(cmd) => cmd,
        Err(msg) => {
            eprintln!("cli_error: {msg}");
            print_usage();
            return ExitCode::FAILURE;
        }
    };

    match command {
        CliCommand::Help => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        CliCommand::Migrate { migrations_dir } => {
            return run_migrate(migrations_dir).await;
        }
        CliCommand::MigrateStatus { migrations_dir } => {
            return run_migrate_status(migrations_dir).await;
        }
        CliCommand::Serve => {}
    }

    let config = match AppConfig::from_env() {
        Ok(cfg) => cfg,
        Err(msg) => {
            eprintln!("configuration_error: {msg}");
            return ExitCode::FAILURE;
        }
    };

    let pool = match create_pool(config.database_url.as_str()) {
        Ok(pool) => pool,
        Err(msg) => {
            eprintln!("database_pool_error: {msg}");
            return ExitCode::FAILURE;
        }
    };

    let bind_addr = config.bind_addr;
    let state = AppState::new(config, pool);
    let app = build_router(state);

    let listener = match TcpListener::bind(bind_addr).await {
        Ok(listener) => listener,
        Err(_) => {
            eprintln!("bind_error addr={bind_addr}");
            return ExitCode::FAILURE;
        }
    };

    eprintln!("codexdentist_api_listening addr={bind_addr}");

    if axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .is_err()
    {
        eprintln!("server_error");
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

async fn run_migrate(migrations_dir: Option<PathBuf>) -> ExitCode {
    let dir = match resolve_migrations_dir(migrations_dir.as_deref()) {
        Ok(dir) => dir,
        Err(msg) => {
            eprintln!("migration_error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    let database_url = match resolve_database_url_for_cli() {
        Ok(url) => url,
        Err(msg) => {
            eprintln!("configuration_error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    let pool = match create_pool(&database_url) {
        Ok(pool) => pool,
        Err(msg) => {
            eprintln!("database_pool_error: {msg}");
            return ExitCode::FAILURE;
        }
    };

    match apply_pending_migrations(&pool, &dir).await {
        Ok(report) => {
            if let Ok(json) = serde_json::to_string_pretty(&report) {
                println!("{json}");
            }
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("migration_error: {msg}");
            ExitCode::FAILURE
        }
    }
}

async fn run_migrate_status(migrations_dir: Option<PathBuf>) -> ExitCode {
    let dir = match resolve_migrations_dir(migrations_dir.as_deref()) {
        Ok(dir) => dir,
        Err(msg) => {
            eprintln!("migration_error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    let database_url = match resolve_database_url_for_cli() {
        Ok(url) => url,
        Err(msg) => {
            eprintln!("configuration_error: {msg}");
            return ExitCode::FAILURE;
        }
    };
    let pool = match create_pool(&database_url) {
        Ok(pool) => pool,
        Err(msg) => {
            eprintln!("database_pool_error: {msg}");
            return ExitCode::FAILURE;
        }
    };

    match get_migration_status(&pool, &dir).await {
        Ok(status) => {
            let has_unfinished = !status.unfinished.is_empty();
            if let Ok(json) = serde_json::to_string_pretty(&status) {
                println!("{json}");
            }
            if has_unfinished {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(msg) => {
            eprintln!("migration_error: {msg}");
            ExitCode::FAILURE
        }
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            let _ = signal.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
