mod desktop;
mod input;
mod service;
pub use desktop::*;
pub use input::InputDevice;
pub use service::*;

use crate::config::{Backend, Config, Power};
use anyhow::{Result, bail, ensure};
use std::path::PathBuf;
use tokio::process::Command;

pub fn validate_config(cfg: &Config) -> Result<()> {
    ensure!(
        matches!(cfg.input, None | Some(Backend::SendInput)),
        "Windows remote input requires input = \"sendinput\""
    );
    ensure!(
        cfg.power.is_empty(),
        "Windows power operations are not supported"
    );
    ensure!(
        cfg.boots.is_empty(),
        "Windows boot switching is not supported"
    );
    Ok(())
}

pub fn power(_: Power) -> Result<Command> {
    bail!("Windows power operations are not supported")
}

pub fn boot(_: &str) -> Result<Command> {
    bail!("Windows boot switching is not supported")
}

pub fn system_drive() -> PathBuf {
    let mut drive = std::env::var_os("SystemDrive").unwrap_or_else(|| "C:".into());
    drive.push("\\");
    drive.into()
}

pub fn default_kind() -> &'static str {
    "desktop"
}

pub fn defaults() -> String {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| system_drive().join("Windows"));
    let shell = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    format!(
        r#"# input = "sendinput"

[[actions]]
id = "uptime"
name = "Show uptime"
program = {shell:?}
args = ["-NoProfile", "-NonInteractive", "-Command", "(Get-Date) - (Get-CimInstance Win32_OperatingSystem).LastBootUpTime"]

[[actions]]
id = "disk"
name = "Disk usage"
program = {shell:?}
args = ["-NoProfile", "-NonInteractive", "-Command", "Get-PSDrive -PSProvider FileSystem | Format-Table Name, Used, Free"]
"#
    )
}
