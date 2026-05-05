mod cli;
mod clipboard;
mod config;
mod crypto;
mod daemon;
mod discovery;
mod protocol;
mod service;
mod state;
mod sync;
mod transport;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Commands};
use tracing_appender::non_blocking::WorkerGuard;

#[tokio::main]
async fn main() -> Result<()> {
    let _log_guard = init_tracing()?;

    let cli = Cli::parse();

    match cli.command {
        Commands::Daemon { command } => match command {
            cli::DaemonCommands::Run => daemon::run().await,
            cli::DaemonCommands::Install => cli::service_install().await,
            cli::DaemonCommands::Uninstall => cli::service_uninstall().await,
            cli::DaemonCommands::Status => cli::service_status().await,
        },
        Commands::Discover => cli::discover().await,
        Commands::Peer { command } => match command {
            cli::PeerCommands::List => cli::list_peers().await,
            cli::PeerCommands::Connect { target } => cli::connect(target).await,
        },
        Commands::Status => cli::status().await,
        Commands::Encrypt { command } => cli::encrypt(command).await,
        Commands::Config { command } => match command {
            cli::ConfigCommands::Show => cli::show_config().await,
        },
    }
}

fn init_tracing() -> Result<Option<WorkerGuard>> {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "clipbridge=info".into());

    match config::log_dir() {
        Ok(log_dir) => {
            let file_appender = tracing_appender::rolling::daily(log_dir, "clipbridge.log");
            let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

            let file_layer = tracing_subscriber::fmt::layer()
                .with_writer(non_blocking)
                .with_ansi(false)
                .compact()
                .with_target(false);

            let stdout_layer = tracing_subscriber::fmt::layer()
                .with_writer(std::io::stdout)
                .compact()
                .with_target(false);

            use tracing_subscriber::layer::SubscriberExt;
            use tracing_subscriber::util::SubscriberInitExt;
            tracing_subscriber::registry()
                .with(env_filter)
                .with(file_layer)
                .with(stdout_layer)
                .init();

            Ok(Some(guard))
        }
        Err(_) => {
            tracing_subscriber::fmt()
                .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| "clipbridge=info".into()))
                .with_target(false)
                .compact()
                .init();
            Ok(None)
        }
    }
}
