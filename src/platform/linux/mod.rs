mod input;
mod service;
mod uinput;
pub use input::InputDevice;
pub use service::*;

use crate::config::{Backend, Config, Power};
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub fn validate_config(cfg: &Config) -> Result<()> {
    ensure!(
        !matches!(cfg.input, Some(Backend::SendInput)),
        "Linux remote input requires uinput, xdotool or ydotool"
    );
    Ok(())
}

fn systemctl() -> Command {
    let mut cmd = Command::new("/usr/bin/systemctl");
    cmd.arg("--no-ask-password");
    cmd
}

pub fn power(operation: Power) -> Result<Command> {
    let mut cmd = systemctl();
    cmd.arg(match operation {
        Power::Shutdown => "poweroff",
        Power::Restart => "reboot",
        Power::Suspend => "suspend",
    });
    Ok(cmd)
}

pub fn boot(entry: &str) -> Result<Command> {
    let mut cmd = systemctl();
    cmd.arg(format!("--boot-loader-entry={entry}"))
        .arg("reboot");
    Ok(cmd)
}

pub fn system_drive() -> PathBuf {
    "/".into()
}

pub fn default_kind() -> &'static str {
    if Path::new("/sys/class/power_supply/BAT0").exists() {
        "laptop"
    } else {
        "desktop"
    }
}

pub fn defaults() -> String {
    r#"# input = "uinput"

[[actions]]
id = "uptime"
name = "Show uptime"
program = "/usr/bin/uptime"
args = ["-p"]

[[actions]]
id = "disk"
name = "Disk usage"
program = "/usr/bin/df"
args = ["-h", "/"]
"#
    .into()
}
