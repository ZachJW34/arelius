use crate::platform;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub bind: SocketAddr,
    pub token: String,
    pub name: String,
    pub kind: Kind,
    pub environment: String,
    pub input: Option<Backend>,
    #[serde(default)]
    pub power: Vec<Power>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub boots: Vec<Boot>,
    #[serde(default)]
    pub devices: Vec<Peer>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Laptop,
    Desktop,
    Server,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    SendInput,
    Uinput,
    Xdotool,
    Ydotool,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Power {
    Restart,
    Shutdown,
    Suspend,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub name: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Boot {
    pub environment: String,
    pub entry: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub urls: Vec<String>,
    pub token: String,
    pub mac: Option<String>,
    pub broadcast: Option<Ipv4Addr>,
}

pub fn validate_id(id: &str) -> Result<()> {
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
        "invalid id: {id}"
    );
    Ok(())
}

pub fn mac_bytes(mac: &str) -> Result<[u8; 6]> {
    let mut bytes = [0; 6];
    let parts: Vec<_> = mac.split(':').collect();
    ensure!(
        parts.len() == 6
            && parts
                .iter()
                .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit())),
        "invalid MAC address"
    );
    for (out, part) in bytes.iter_mut().zip(parts) {
        *out = u8::from_str_radix(part, 16)?;
    }
    Ok(bytes)
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            fs::read_to_string(path).context("cannot read config; run `arelius init` first")?;
        let cfg: Self =
            toml::from_str(&text).map_err(|e| anyhow::anyhow!("config error: {}", e.message()))?;
        platform::validate_config(&cfg)?;
        let mut ids = HashSet::from(["local"]);
        let valid_token = |s: &str| s.len() >= 32 && s.bytes().all(|b| b.is_ascii_graphic());
        ensure!(
            valid_token(&cfg.token),
            "use an access token of at least 32 ASCII characters"
        );
        let mut tokens = HashSet::from([&cfg.token]);
        for peer in &cfg.devices {
            validate_id(&peer.id)?;
            ensure!(ids.insert(&peer.id), "duplicate device id");
            ensure!(
                valid_token(&peer.token) && tokens.insert(&peer.token),
                "use a separate access token for each agent"
            );
            ensure!(!peer.urls.is_empty(), "missing peer URL");
            for url in &peer.urls {
                let u = reqwest::Url::parse(url)?;
                ensure!(
                    matches!(u.scheme(), "http" | "https")
                        && u.host().is_some()
                        && u.path() == "/"
                        && u.query().is_none()
                        && u.fragment().is_none()
                        && u.username().is_empty()
                        && u.password().is_none(),
                    "expected peer origin"
                );
            }
            if let Some(mac) = &peer.mac {
                mac_bytes(mac)?;
            }
        }
        ids.clear();
        for action in &cfg.actions {
            validate_id(&action.id)?;
            ensure!(ids.insert(&action.id), "duplicate action id");
            ensure!(
                Path::new(&action.program).is_absolute(),
                "actions require absolute executable paths"
            );
        }
        ids.clear();
        for boot in &cfg.boots {
            ensure!(
                ids.insert(&boot.environment) && boot.environment != cfg.environment,
                "duplicate boot environment"
            );
            ensure!(
                !boot.entry.is_empty()
                    && !boot.entry.starts_with('@')
                    && !boot.entry.contains(char::is_whitespace),
                "use a specific boot loader entry"
            );
        }
        Ok(cfg)
    }
}

pub fn init(path: &Path) -> Result<()> {
    let token = format!(
        "{:032x}{:032x}",
        rand::random::<u128>(),
        rand::random::<u128>()
    );
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.write(true).create_new(true).open(path)?;
    let name = sysinfo::System::host_name().unwrap_or_else(|| "My computer".into());
    let os = sysinfo::System::name().unwrap_or_else(|| std::env::consts::OS.into());
    let kind = platform::default_kind();
    let defaults = platform::defaults();
    write!(
        file,
        r#"bind = "127.0.0.1:7810"
token = "{token}"
name = {name:?}
kind = "{kind}"
environment = {os:?}
power = []
{defaults}"#
    )?;
    println!(
        "Created {}. Use the token in that file to connect to the agent.",
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_config_is_usable_and_opt_in() -> Result<()> {
        let path =
            std::env::temp_dir().join(format!("arelius-{:032x}.toml", rand::random::<u128>()));
        init(&path)?;
        assert!(init(&path).is_err());
        let loaded = Config::load(&path);
        fs::remove_file(path)?;
        let mut cfg = loaded?;
        assert!(cfg.input.is_none() && cfg.boots.is_empty() && cfg.power.is_empty());
        assert!(cfg.bind.ip().is_loopback());
        assert_eq!(cfg.actions.len(), 2);
        let (native, foreign) = if cfg!(windows) {
            (Backend::SendInput, Backend::Uinput)
        } else {
            (Backend::Uinput, Backend::SendInput)
        };
        cfg.input = Some(native);
        platform::validate_config(&cfg)?;
        cfg.input = Some(foreign);
        assert!(platform::validate_config(&cfg).is_err());
        Ok(())
    }
}
