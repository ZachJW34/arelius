//! Only typed input crosses the local service/desktop boundary. A connection
//! owns its request queue: losing the desktop must never replay a gesture.
use crate::{agent::Input, config::Backend, platform};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, oneshot, watch},
    time::{sleep, timeout},
};

const OFFLINE: &str = "Desktop helper disconnected. Sign in or check the desktop service.";
const DEADLINE: Duration = Duration::from_secs(3);
const FRAME_LIMIT: usize = 4096;

struct Pending {
    event: Input,
    reply: oneshot::Sender<Result<String>>,
}

type State = Result<mpsc::Sender<Pending>, String>;

pub enum InputDevice {
    Direct(platform::InputDevice),
    Service(Broker),
}

pub struct Broker(watch::Receiver<State>);

impl InputDevice {
    pub fn open(backend: Backend, service_user: Option<platform::ServiceUser>) -> Result<Self> {
        let Some(user) = service_user else {
            return Ok(Self::Direct(platform::InputDevice::open(backend)?));
        };
        Ok(Self::listen(backend, platform::Listener::bind(user)?))
    }

    pub(crate) fn listen(backend: Backend, mut listener: platform::Listener) -> Self {
        let (state, rx) = watch::channel(Err(OFFLINE.into()));
        tokio::spawn(async move {
            while !state.is_closed() {
                let result = async {
                    let stream = tokio::select! {
                        _ = state.closed() => return Ok(()),
                        stream = listener.accept() => stream?,
                    };
                    control(stream, backend, &state).await
                }
                .await;
                let _ = state.send_replace(Err(OFFLINE.into()));
                if let Err(e) = result {
                    eprintln!("Desktop disconnected: {e}");
                    sleep(Duration::from_millis(250)).await;
                }
            }
        });
        Self::Service(Broker(rx))
    }

    pub fn problem(&self) -> Option<String> {
        match self {
            Self::Direct(device) => device.problem().map(String::from),
            Self::Service(Broker(rx)) => rx.borrow().as_ref().err().cloned(),
        }
    }

    pub async fn send(&self, event: Input) -> Result<String> {
        match self {
            Self::Direct(device) => device.send(event).await,
            Self::Service(Broker(rx)) => {
                let sender = rx.borrow().clone().map_err(anyhow::Error::msg)?;
                let (reply, result) = oneshot::channel();
                sender
                    .try_send(Pending { event, reply })
                    .context("desktop busy or disconnected")?;
                timeout(DEADLINE, result)
                    .await
                    .context("desktop timed out")?
                    .context(OFFLINE)?
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Reply {
    unavailable: Option<String>,
    error: Option<String>,
}

async fn write(stream: &mut (impl AsyncWrite + Unpin), value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= FRAME_LIMIT, "oversized desktop message");
    stream.write_u32(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    Ok(())
}

async fn read<T: DeserializeOwned>(stream: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let len = stream.read_u32().await? as usize;
    ensure!(len <= FRAME_LIMIT, "oversized desktop message");
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

async fn control(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    backend: Backend,
    state: &watch::Sender<State>,
) -> Result<()> {
    timeout(DEADLINE, write(&mut stream, &backend)).await??;
    let (mut tx, mut requests) = mpsc::channel::<Pending>(4);
    let mut pending: Option<Pending> = None;
    loop {
        // A null event probes the session at connection time and while idle.
        let reply: Reply = timeout(DEADLINE, async {
            write(&mut stream, &pending.as_ref().map(|p| &p.event)).await?;
            read(&mut stream).await
        })
        .await??;
        let _ = state.send_replace(match &reply.unavailable {
            Some(reason) => {
                // Retire the entire queue on lock, including any sender
                // handles borrowed just before the session changed.
                if state.borrow().is_ok() {
                    (tx, requests) = mpsc::channel(4);
                }
                Err(reason.clone())
            }
            None => Ok(tx.clone()),
        });
        if let Some(p) = pending.take() {
            let _ = p.reply.send(match reply.unavailable.or(reply.error) {
                Some(reason) => Err(anyhow::Error::msg(reason)),
                None => Ok(String::new()),
            });
        }
        pending = tokio::select! {
            _ = state.closed() => return Ok(()),
            _ = sleep(Duration::from_secs(1)) => None,
            p = requests.recv() => p.filter(|p| !p.reply.is_closed()),
        };
    }
}

async fn helper(mut stream: impl AsyncRead + AsyncWrite + Unpin) -> Result<()> {
    let backend = timeout(DEADLINE, read(&mut stream)).await??;
    let mut device = None;
    loop {
        let event: Option<Input> = timeout(DEADLINE * 2, read(&mut stream)).await??;
        let mut reply = Reply::default();
        if let Some(reason) = timeout(Duration::from_secs(1), platform::session_problem()).await? {
            device = None;
            reply.unavailable = Some(reason.into());
        } else if device.is_none() {
            match platform::InputDevice::open(backend) {
                Ok(input) => device = Some(input),
                Err(e) => reply.unavailable = Some(e.to_string()),
            }
        }
        if let Some(input) = &device {
            if let Some(problem) = input.problem() {
                reply.unavailable = Some(problem.into());
            } else if let Some(event) = event {
                event.validate()?;
                if let Err(e) = timeout(Duration::from_secs(2), input.send(event)).await? {
                    reply.error = Some(e.to_string());
                }
            }
        }
        timeout(DEADLINE, write(&mut stream, &reply)).await??;
    }
}

pub async fn run() -> Result<()> {
    platform::prepare_desktop()?;
    loop {
        if let Ok(stream) = platform::connect().await
            && let Err(e) = helper(stream).await
        {
            eprintln!("Service disconnected: {e}");
        }
        sleep(Duration::from_secs(1)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bounded_protocol_accepts_only_input() -> Result<()> {
        let (mut a, mut b) = tokio::io::duplex(512);
        write(&mut a, &serde_json::json!({"type":"run","id":"uptime"})).await?;
        assert!(read::<Option<Input>>(&mut b).await.is_err());
        a.write_u32(u32::MAX).await?;
        assert!(read::<Reply>(&mut b).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn lock_retires_queued_input_until_new_probe() -> Result<()> {
        let (a, mut b) = tokio::io::duplex(512);
        let (state, mut rx) = watch::channel(Err(OFFLINE.into()));
        let input = InputDevice::Service(Broker(rx.clone()));
        let worker = tokio::spawn(async move { control(a, Backend::SendInput, &state).await });
        assert!(input.send(Input::Click { right: false }).await.is_err());
        assert!(matches!(read(&mut b).await?, Backend::SendInput));
        assert!(read::<Option<Input>>(&mut b).await?.is_none());
        write(&mut b, &Reply::default()).await?;
        rx.changed().await?;
        let previous = rx.borrow().as_ref().unwrap().clone();
        let send = input.send(Input::Move { x: 1, y: 2 });
        let respond = async {
            assert!(matches!(read(&mut b).await?, Input::Move { x: 1, y: 2 }));
            write(
                &mut b,
                &Reply {
                    unavailable: Some("locked".into()),
                    error: None,
                },
            )
            .await
        };
        let (sent, replied) = tokio::join!(send, respond);
        replied?;
        assert_eq!(sent.unwrap_err().to_string(), "locked");
        assert!(previous.is_closed());
        assert_eq!(input.problem().as_deref(), Some("locked"));
        assert!(input.send(Input::Click { right: true }).await.is_err());
        rx.borrow_and_update();
        assert!(read::<Option<Input>>(&mut b).await?.is_none());
        write(&mut b, &Reply::default()).await?;
        rx.changed().await?;
        assert!(input.problem().is_none());
        drop(input);
        drop(rx);
        worker.await??;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn private_socket_reconnects_without_replaying_input() -> Result<()> {
        use std::os::unix::fs::PermissionsExt;
        use tokio::net::UnixStream;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("desktop.sock");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755))?;
        assert!(platform::Listener::at(&path).is_err());
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
        let input = InputDevice::listen(Backend::Uinput, platform::Listener::at(&path)?);
        let InputDevice::Service(Broker(rx)) = &input else {
            unreachable!()
        };
        let mut rx = rx.clone();
        for _ in 0..2 {
            let mut peer = UnixStream::connect(&path).await?;
            assert!(matches!(read(&mut peer).await?, Backend::Uinput));
            assert!(read::<Option<Input>>(&mut peer).await?.is_none());
            write(&mut peer, &Reply::default()).await?;
            timeout(DEADLINE, rx.changed()).await??;
            assert!(input.problem().is_none());
            let (sent, _) = tokio::join!(input.send(Input::Scroll { up: true }), async move {
                assert!(matches!(
                    read(&mut peer).await.unwrap(),
                    Input::Scroll { up: true }
                ));
                drop(peer);
            });
            assert!(sent.is_err());
            timeout(DEADLINE, rx.changed()).await??;
            assert_eq!(input.problem().as_deref(), Some(OFFLINE));
        }
        Ok(())
    }
}
