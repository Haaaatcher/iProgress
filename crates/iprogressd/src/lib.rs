//! `iprogressd` library entry points, kept separate from `main` so integration
//! tests can build the router without spawning the full daemon.

pub mod api;
pub mod store;
pub mod viewer;

use anyhow::{Context, Result};
use chrono::Utc;
use iprogress_core::{create_private_dir, data_dir, load_or_create_token, port};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tracing::{error, info, warn};

pub struct DaemonConfig {
    pub data_dir: PathBuf,
    pub port: u16,
    pub token: String,
    pub viewer_enabled: bool,
}

impl DaemonConfig {
    pub fn resolve(data_dir: PathBuf, port: u16, viewer_enabled: bool) -> Result<Self> {
        create_private_dir(&data_dir).context("create data directory")?;
        let token = match std::env::var("IPROGRESS_TOKEN") {
            Ok(token) if !token.trim().is_empty() => token.trim().to_string(),
            _ => load_or_create_token(&data_dir).context("load or create bearer token")?,
        };
        Ok(Self {
            data_dir,
            port,
            token,
            viewer_enabled,
        })
    }
}

/// Runs the HTTP daemon until Ctrl-C.
pub async fn run(config: DaemonConfig) -> Result<()> {
    let store = Arc::new(store::Store::new());
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", config.port)).await {
        Ok(listener) => listener,
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            println!(
                "iprogressd is already listening on 127.0.0.1:{}; nothing to do",
                config.port
            );
            return Ok(());
        }
        Err(err) => return Err(err).context("bind 127.0.0.1"),
    };

    let service_file = config.data_dir.join("service.json");
    let info = json!({
        "service": "iprogressd",
        "version": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
        "port": config.port,
        "url": format!("http://127.0.0.1:{}", config.port),
        "started_at": Utc::now(),
    });
    if let Err(err) = std::fs::write(&service_file, serde_json::to_vec_pretty(&info)?) {
        warn!(%err, "could not write service metadata file");
    }

    info!(
        port = config.port,
        data_dir = %config.data_dir.display(),
        viewer = config.viewer_enabled,
        "iprogressd listening on loopback"
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let app = api::create_app(
        api::AppState::new(store.clone(), config.token.clone()).with_shutdown(shutdown_rx.clone()),
    );

    let mut supervisor = viewer::ViewerSupervisor::new(
        config.viewer_enabled,
        config.data_dir.clone(),
        config.token.clone(),
        config.port,
    );
    let maintenance_store = store.clone();
    let mut maintenance_stop = shutdown_rx;
    let maintenance = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    maintenance_store.prune();
                    let active = maintenance_store.active_count();
                    let leased = maintenance_store.valid_lease().is_some();
                    supervisor.tick(active, leased);
                }
                _ = async {
                    let _ = maintenance_stop.wait_for(|stopped| *stopped).await;
                } => {
                    supervisor.stop();
                    break;
                }
            }
        }
    });

    let serve_shutdown = {
        let shutdown_tx = shutdown_tx.clone();
        async move {
            shutdown_signal().await;
            let _ = shutdown_tx.send(true);
        }
    };
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(serve_shutdown)
        .await;

    let _ = shutdown_tx.send(true);
    let _ = maintenance.await;
    let _ = std::fs::remove_file(&service_file);

    match result {
        Ok(()) => {
            info!("iprogressd stopped");
            Ok(())
        }
        Err(err) => {
            error!(%err, "iprogressd server error");
            Err(err).context("serve HTTP API")
        }
    }
}

async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        warn!(%err, "failed to install Ctrl-C handler");
        std::future::pending::<()>().await;
    }
}

/// Parses the small CLI surface without pulling in a CLI framework.
pub struct Args {
    pub data_dir: PathBuf,
    pub port: u16,
    pub viewer_enabled: bool,
    pub print_token: bool,
    pub help: bool,
    pub version: bool,
}

impl Args {
    pub fn parse() -> Result<Self> {
        let mut data_dir = data_dir();
        let mut port = port();
        let mut viewer_enabled = !viewer::viewer_disabled_by_env();
        let mut print_token = false;
        let mut help = false;
        let mut version = false;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--data-dir" => {
                    let value = args.next().context("--data-dir requires a path")?;
                    data_dir = PathBuf::from(value);
                }
                "--port" => {
                    let value = args.next().context("--port requires a number")?;
                    port = value.parse().context("--port must be a valid TCP port")?;
                    if port == 0 {
                        anyhow::bail!("--port must be between 1 and 65535");
                    }
                }
                "--no-viewer" => viewer_enabled = false,
                "--print-token" => print_token = true,
                "--help" | "-h" => help = true,
                "--version" | "-V" => version = true,
                other => anyhow::bail!("unknown argument: {other}"),
            }
        }
        Ok(Self {
            data_dir,
            port,
            viewer_enabled,
            print_token,
            help,
            version,
        })
    }

    pub fn help_text() -> &'static str {
        "iprogressd - local progress service\n\
         \n\
         Usage: iprogressd [OPTIONS]\n\
         \n\
         Options:\n\
           --data-dir <PATH>  Override the data directory (token lives here)\n\
           --port <PORT>      Override the loopback port (default 43127)\n\
           --no-viewer        Do not start the standalone viewer\n\
           --print-token      Print the bearer token and exit\n\
           -h, --help         Print help\n\
           -V, --version      Print version\n\
         \n\
         Environment: IPROGRESS_DATA_DIR, IPROGRESS_PORT, IPROGRESS_TOKEN,\n\
                      IPROGRESS_DISABLE_VIEWER, IPROGRESS_VIEWER_BIN\n"
    }
}
