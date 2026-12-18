use codexdentist_api::config::AppConfig;
use codexdentist_api::db::create_pool;
use codexdentist_api::{AppState, build_router};
use std::process::ExitCode;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> ExitCode {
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
