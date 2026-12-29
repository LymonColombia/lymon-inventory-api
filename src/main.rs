use std::{net::SocketAddr, sync::Arc, time::Duration};

use lymon_inventory_api::{
    app::{self, AppState},
    config::Config,
    outbox::services::dispatcher,
};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        tracing::error!(%error, "server stopped");
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    init_tracing();

    let config = Config::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await?;
    sqlx::migrate!().run(&pool).await?;

    let address = SocketAddr::from(([0, 0, 0, 0], config.port));
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, "listening");

    let dispatcher = match config.webhook.clone() {
        Some(webhook) => {
            let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
            let dispatch_pool = pool.clone();
            let handle = tokio::spawn(async move {
                dispatcher::run(&dispatch_pool, &webhook, shutdown_rx).await;
            });
            Some((shutdown_tx, handle))
        }
        None => None,
    };

    let state = AppState {
        pool,
        config: Arc::new(config),
    };
    let served = axum::serve(listener, app::router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await;
    tracing::info!("shut down");
    if let Some((shutdown_tx, handle)) = dispatcher {
        let _ = shutdown_tx.send(true);
        handle.await?;
    }
    served?;
    Ok(())
}

/// `LOG_FORMAT=json` for production log collectors; readable lines otherwise.
fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if std::env::var("LOG_FORMAT").as_deref() == Ok("json") {
        builder.json().init();
    } else {
        builder.init();
    }
}

/// Ctrl-C locally, SIGTERM from the container runtime. In-flight requests finish.
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
