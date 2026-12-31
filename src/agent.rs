use crate::config::{Backend, Config, Peer, Power, mac_bytes};
use anyhow::{Context, Result, bail, ensure};
use evdev::KeyCode;
use serde::{Deserialize, Serialize};
use std::{net::Ipv4Addr, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::UdpSocket,
    process::Command,
    time::timeout,
};

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Run { id: String },
    Wake,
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
    Key { key: String },
}

// The same allowlist drives all three backends and the virtual keyboard capabilities.
pub(crate) const KEYS: &[(&str, &str, KeyCode)] = &[
    ("Enter", "Return", KeyCode::KEY_ENTER),
    ("Backspace", "BackSpace", KeyCode::KEY_BACKSPACE),
    ("Tab", "Tab", KeyCode::KEY_TAB),
    ("Escape", "Escape", KeyCode::KEY_ESC),
    ("Left", "Left", KeyCode::KEY_LEFT),
    ("Right", "Right", KeyCode::KEY_RIGHT),
    ("Up", "Up", KeyCode::KEY_UP),
    ("Down", "Down", KeyCode::KEY_DOWN),
    ("Space", "space", KeyCode::KEY_SPACE),
    ("Play", "XF86AudioPlay", KeyCode::KEY_PLAYPAUSE),
    ("Mute", "XF86AudioMute", KeyCode::KEY_MUTE),
    ("VolumeUp", "XF86AudioRaiseVolume", KeyCode::KEY_VOLUMEUP),
    (
        "VolumeDown",
        "XF86AudioLowerVolume",
        KeyCode::KEY_VOLUMEDOWN,
    ),
];

pub(crate) fn lookup_key(key: &str) -> Result<(&'static str, KeyCode)> {
    KEYS.iter()
        .find(|(name, _, _)| *name == key)
        .map(|&(_, symbol, code)| (symbol, code))
        .context("unsupported key")
}

pub(crate) fn validate_text(text: &str) -> Result<()> {
    ensure!(
        !text.is_empty() && text.len() <= 256 && !text.contains(char::is_control),
        "send up to 256 bytes of printable text"
    );
    Ok(())
}

fn input_args(backend: Backend, event: Input) -> Result<Vec<String>> {
    let x11 = matches!(backend, Backend::Xdotool);
    let args = match event {
        Input::Move { x, y } => {
            return Ok(vec![
                if x11 {
                    "mousemove_relative"
                } else {
                    "mousemove"
                }
                .into(),
                "--".into(),
                x.to_string(),
                y.to_string(),
            ]);
        }
        Input::Click { right } => vec![
            "click",
            match (x11, right) {
                (true, false) => "1",
                (true, true) => "3",
                (false, false) => "0xC0",
                (false, true) => "0xC1",
            },
        ],
        Input::Scroll { up } if x11 => vec!["click", if up { "4" } else { "5" }],
        Input::Scroll { up } => vec!["mousemove", "-w", "--", "0", if up { "1" } else { "-1" }],
        Input::Text { text } => {
            validate_text(&text)?;
            // Keep typed text out of process listings and disable escape expansion.
            vec!["type", "--file", "-"]
        }
        Input::Key { key } => {
            let (symbol, code) = lookup_key(&key)?;
            if !x11 {
                let code = code.code();
                return Ok(vec!["key".into(), format!("{code}:1"), format!("{code}:0")]);
            }
            vec!["key", symbol]
        }
    };
    Ok(args.into_iter().map(String::from).collect())
}

fn command(cfg: &Config, req: Request) -> Result<Command> {
    let mut cmd = Command::new("/usr/bin/systemctl");
    cmd.arg("--no-ask-password");
    match req {
        Request::Run { id } => {
            let action = cfg
                .actions
                .iter()
                .find(|a| a.id == id)
                .context("action is not configured")?;
            cmd = Command::new(&action.program);
            cmd.args(&action.args);
        }
        Request::Power { operation } => {
            ensure!(
                cfg.power.contains(&operation),
                "power operation is not enabled"
            );
            cmd.arg(match operation {
                Power::Shutdown => "poweroff",
                Power::Restart => "reboot",
                Power::Suspend => "suspend",
            });
        }
        Request::Boot { environment } => {
            let target = cfg
                .boots
                .iter()
                .find(|b| b.environment == environment)
                .context("boot target is not configured")?;
            cmd.arg(format!("--boot-loader-entry={}", target.entry))
                .arg("reboot");
        }
        Request::Input { event } => {
            let backend = cfg.input.context("remote input is disabled")?;
            cmd = Command::new(match backend {
                Backend::Uinput => bail!("native input unavailable"),
                Backend::Xdotool => "/usr/bin/xdotool",
                Backend::Ydotool => "/usr/bin/ydotool",
            });
            cmd.args(input_args(backend, event)?);
        }
        Request::Wake => bail!("wake requires a peer with a MAC address"),
    }
    Ok(cmd)
}

// Drain both pipes even after hitting the display limit so writers cannot block.
async fn read_output(mut pipe: impl AsyncRead + Unpin) -> std::io::Result<String> {
    let mut buf = vec![];
    (&mut pipe).take(16384).read_to_end(&mut buf).await?;
    let rest = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if rest > 0 {
        text.push_str("\n[output truncated]");
    }
    Ok(text)
}

pub async fn run(cfg: &Config, req: Request) -> Result<String> {
    let input = match &req {
        Request::Input {
            event: Input::Text { text },
        } => Some(text.clone()),
        _ => None,
    };
    let mut cmd = command(cfg, req)?;
    let mut child = cmd
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .context("could not start executable")?;
    if let Some(text) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .await?;
    }
    let pid = child.id().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let result = timeout(Duration::from_secs(30), async {
        tokio::try_join!(child.wait(), read_output(stdout), read_output(stderr))
    })
    .await;
    let Ok(result) = result else {
        // SAFETY: the child starts its own process group; negative pid addresses that group.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
        bail!("command timed out after 30 seconds");
    };
    let (status, out, err) = result?;
    let text = format!("{out}{err}");
    ensure!(status.success(), "{status}: {text}");
    Ok(text)
}

fn packet(mac: [u8; 6]) -> [u8; 102] {
    let mut bytes = [0xff; 102];
    for chunk in bytes[6..].chunks_mut(6) {
        chunk.copy_from_slice(&mac);
    }
    bytes
}

pub async fn wake(peer: &Peer) -> Result<String> {
    let mac = mac_bytes(peer.mac.as_deref().context("missing Wake-on-LAN address")?)?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_broadcast(true)?;
    socket
        .send_to(
            &packet(mac),
            (peer.broadcast.unwrap_or(Ipv4Addr::BROADCAST), 9),
        )
        .await?;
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
        assert!(
            input_args(
                Backend::Xdotool,
                Input::Key {
                    key: "arbitrary".into()
                }
            )
            .is_err()
        );
        let args = input_args(
            Backend::Ydotool,
            Input::Text {
                text: "--help".into(),
            },
        )
        .unwrap();
        assert_eq!(args, ["type", "--file", "-"]);
    }
    #[test]
    fn denied_by_default() {
        let config: Config = toml::from_str("bind='127.0.0.1:7810'\ntoken='example'\nname='pc'\nkind='desktop'\nenvironment='Linux'").unwrap();
        assert!(
            command(
                &config,
                Request::Power {
                    operation: Power::Restart
                }
            )
            .is_err()
        );
        assert!(
            command(
                &config,
                Request::Run {
                    id: "uptime".into()
                }
            )
            .is_err()
        );
        assert!(
            command(
                &config,
                Request::Boot {
                    environment: "Other".into()
                }
            )
            .is_err()
        );
        assert!(
            command(
                &config,
                Request::Input {
                    event: Input::Click { right: true }
                }
            )
            .is_err()
        );
    }
}
