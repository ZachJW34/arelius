use crate::{
    config::{Config, Power, mac_bytes},
    desktop::InputDevice,
    platform,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use tokio::{net::UdpSocket, process::Command};

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Run { id: String },
    Wake,
    Relay { mac: String, broadcast: Ipv4Addr },
    Power { operation: Power },
    Boot { environment: String },
    Input { event: Input },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Input {
    Move { x: i16, y: i16 },
    Click { right: bool },
    Scroll { up: bool },
    Text { text: String },
    Key { key: Key },
}

// The wire format is also the allowlist. Each platform maps these keys exhaustively.
#[derive(Clone, Copy, Deserialize, Serialize)]
pub enum Key {
    Enter,
    Backspace,
    Tab,
    Escape,
    Left,
    Right,
    Up,
    Down,
    Space,
    Play,
    Mute,
    VolumeUp,
    VolumeDown,
}

impl Input {
    pub fn validate(&self) -> Result<()> {
        if let Self::Text { text } = self {
            ensure!(
                !text.is_empty() && text.len() <= 256 && !text.contains(char::is_control),
                "send up to 256 bytes of printable text"
            );
        }
        Ok(())
    }
}

pub async fn run(cfg: &Config, input: Option<&InputDevice>, req: Request) -> Result<String> {
    let cmd = match req {
        Request::Run { id } => {
            let action = cfg
                .actions
                .iter()
                .find(|a| a.id == id)
                .context("action is not configured")?;
            let mut cmd = Command::new(&action.program);
            cmd.args(&action.args);
            cmd
        }
        Request::Power { operation } => {
            ensure!(
                cfg.power.contains(&operation),
                "power operation is not enabled"
            );
            platform::power(operation)?
        }
        Request::Boot { environment } => {
            let target = cfg
                .boots
                .iter()
                .find(|b| b.environment == environment)
                .context("boot target is not configured")?;
            platform::boot(&target.entry)?
        }
        Request::Input { event } => {
            ensure!(cfg.input.is_some(), "remote input is disabled");
            let input = input.context("remote input is disabled")?;
            event.validate()?;
            return input.send(event).await;
        }
        Request::Wake => bail!("wake requires a peer with a MAC address"),
        Request::Relay { mac, broadcast } => {
            ensure!(
                cfg.wake_broadcasts.contains(&broadcast),
                "wake broadcast not enabled on this relay"
            );
            return wake(&mac, broadcast).await;
        }
    };
    platform::execute(cmd, None).await
}

fn packet(mac: [u8; 6]) -> [u8; 102] {
    let mut bytes = [0xff; 102];
    for chunk in bytes[6..].chunks_mut(6) {
        chunk.copy_from_slice(&mac);
    }
    bytes
}

async fn wake(address: &str, broadcast: Ipv4Addr) -> Result<String> {
    let mac = mac_bytes(address)?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_broadcast(true)?;
    socket.send_to(&packet(mac), (broadcast, 9)).await?;
    Ok("Wake packet sent".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magic_packet() {
        let bytes = packet(mac_bytes("00:11:22:33:44:55").unwrap());
        assert_eq!(&bytes[..6], &[255; 6]);
        assert_eq!(&bytes[6..], &[0, 17, 34, 51, 68, 85].repeat(16));
        assert!(mac_bytes("abc").is_err());
    }

    #[test]
    fn input_is_structured() {
        assert!(serde_json::from_str::<Input>(r#"{"kind":"key","key":"arbitrary"}"#).is_err());
        for text in ["".into(), "abc\n".into(), "\0".into(), "é".repeat(129)] {
            assert!(Input::Text { text }.validate().is_err());
        }
        assert!(
            Input::Text {
                text: "é".repeat(128)
            }
            .validate()
            .is_ok()
        );
    }

    #[tokio::test]
    async fn denied_by_default() {
        let config: Config = toml::from_str("bind='127.0.0.1:7810'\ntoken='example'\nname='pc'\nkind='desktop'\nenvironment='Linux'").unwrap();
        for req in [
            Request::Power {
                operation: Power::Restart,
            },
            Request::Run {
                id: "uptime".into(),
            },
            Request::Boot {
                environment: "Other".into(),
            },
            Request::Input {
                event: Input::Click { right: true },
            },
        ] {
            assert!(run(&config, None, req).await.is_err());
        }
    }
}
