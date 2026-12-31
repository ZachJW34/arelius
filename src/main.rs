mod agent;
mod config;
mod desktop;
mod metrics;
mod peer;
mod platform;
mod registry;
mod server;

use anyhow::{Result, bail};
use clap::{Parser, Subcommand};
use config::Config;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Personal device controller")]
struct Cli {
    #[arg(
        long,
        global = true,
        default_value = "arelius.toml",
        env = "ARELIUS_CONFIG"
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Generate a private config and access token
    Init,
    /// Start the agent and web controller
    Serve {
        #[arg(long, default_value = "dist")]
        web: PathBuf,
    },
    /// Register and start the boot service and desktop helper
    Install {
        #[arg(long, default_value = "dist")]
        web: PathBuf,
    },
    /// Stop and remove startup registrations, preserving data
    Uninstall,
    /// Inspect the installed service and desktop helper
    ServiceStatus,
    /// Run under the operating system's service manager
    Service {
        #[arg(long, default_value = "dist")]
        web: PathBuf,
        #[cfg(windows)]
        #[arg(long)]
        desktop_user: String,
    },
    /// Run the local input helper in the graphical session
    Desktop,
    /// List devices, metrics and available commands as JSON
    Status,
    /// Refresh connection diagnostics for a registered device
    Check { device: String },
    /// Execute a configured action
    Run { device: String, action: String },
    /// Wake a configured peer
    Wake { device: String },
    /// Suspend, restart or shut down a machine
    Power {
        device: String,
        operation: config::Power,
        #[arg(long)]
        yes: bool,
    },
    /// Reboot once into a configured boot environment
    Boot {
        device: String,
        environment: String,
        #[arg(long)]
        yes: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Init => config::init(&cli.config),
        Command::Install { web } => {
            Config::load(&cli.config)?;
            platform::install(std::path::absolute(cli.config)?, std::path::absolute(web)?)
        }
        Command::Uninstall => platform::uninstall(),
        Command::ServiceStatus => platform::service_status(),
        #[cfg(windows)]
        Command::Service { .. } => platform::service(),
        _ => run(cli),
    }
}

#[tokio::main]
async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::Desktop => return desktop::run().await,
        Command::Serve { web } => {
            return server::serve(
                Config::load(&cli.config)?,
                web,
                &cli.config,
                None,
                || Ok(()),
            )
            .await;
        }
        #[cfg(target_os = "linux")]
        Command::Service { web } => return platform::service(cli.config, web).await,
        _ => (),
    }
    let config = Config::load(&cli.config)?;
    let base = format!("http://{}/api/devices", config.bind);
    let client = server::client()?;
    use agent::Request;
    let (device, command) = match cli.command {
        Command::Check { device } => {
            config::validate_id(&device)?;
            let url = format!("http://{}/api/registry/{device}/check", config.bind);
            let res = client.post(url).bearer_auth(&config.token).send().await?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &res.error_for_status()?.json::<serde_json::Value>().await?
                )?
            );
            return Ok(());
        }
        Command::Status => {
            let res = client.get(base).bearer_auth(&config.token).send().await?;
            println!(
                "{}",
                serde_json::to_string_pretty(
                    &res.error_for_status()?.json::<serde_json::Value>().await?
                )?
            );
            return Ok(());
        }
        Command::Wake { device } => (device, Request::Wake),
        Command::Run { device, action } => (device, Request::Run { id: action }),
        Command::Power {
            device,
            operation,
            yes: true,
        } => (device, Request::Power { operation }),
        Command::Boot {
            device,
            environment,
            yes: true,
        } => (device, Request::Boot { environment }),
        _ => bail!("pass --yes to confirm the power or boot operation"),
    };
    config::validate_id(&device)?;
    let res = client
        .post(format!("{base}/{device}"))
        .bearer_auth(&config.token)
        .json(&command)
        .send()
        .await?;
    let status = res.status();
    let body = res.text().await?;
    if !status.is_success() {
        bail!("{status}: {body}");
    }
    println!("{body}");
    Ok(())
}
