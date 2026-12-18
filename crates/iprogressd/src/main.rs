use anyhow::Result;
use iprogressd::{Args, DaemonConfig};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse()?;
    if args.help {
        print!("{}", Args::help_text());
        return Ok(());
    }
    if args.version {
        println!("iprogressd {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.print_token {
        let config = DaemonConfig::resolve(args.data_dir, args.port, false)?;
        println!("{}", config.token);
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let config = DaemonConfig::resolve(args.data_dir, args.port, args.viewer_enabled)?;
    iprogressd::run(config).await
}
