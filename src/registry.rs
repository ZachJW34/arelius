//! SQLite is private to this installation. Only Device and Environment are
//! returned to clients; connection credentials never enter either view.
use crate::{
    config::{Kind, mac_bytes},
    peer::{Connection, Failure, Host, Runtime, Sample, Status},
};
use anyhow::{Context, Result, bail, ensure};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use rusqlite::{Connection as Sqlite, params};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    net::Ipv4Addr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    pub mac: String,
    pub broadcast: Ipv4Addr,
    pub relay: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub name: String,
    pub kind: Kind,
    pub wake: Option<Wake>,
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 128
                && !self.name.contains(char::is_control),
            "Enter a device name (up to 128 bytes)."
        );
        if let Some(w) = &self.wake {
            mac_bytes(&w.mac)?;
        }
        Ok(())
    }
}

#[derive(Clone, Serialize)]
pub struct Environment {
    pub agent_id: Uuid,
    pub url: String,
    pub environment: String,
    pub status: Status,
    pub detail: Option<&'static str>,
    pub http_status: Option<u16>,
    pub checked_at: Option<i64>,
    pub failures: u32,
    pub last_runtime: Option<Runtime>,
    pub platform: Option<String>,
    pub last_seen: Option<i64>,
    pub latency_ms: Option<u64>,
}

#[derive(Serialize)]
pub struct Device {
    pub id: String,
    #[serde(flatten)]
    pub settings: Settings,
    pub address: String,
    pub host: Option<Host>,
    pub environments: Vec<Environment>,
    pub status: Status,
    pub detail: Option<&'static str>,
    pub can_wake: bool,
    pub last_seen: Option<i64>,
    pub latency_ms: Option<u64>,
}

impl Device {
    pub fn local(host: Host, address: String) -> Self {
        Self {
            id: "local".into(),
            settings: Settings {
                name: host.name.clone(),
                kind: host.kind,
                wake: None,
            },
            address,
            host: Some(host),
            environments: vec![],
            status: Status::Online,
            detail: None,
            can_wake: false,
            last_seen: Some(now()),
            latency_ms: None,
        }
    }
}

struct Link {
    connection: Arc<Connection>,
    info: Environment,
    host: Option<Host>,
    checked: Option<Instant>,
    saved_at: i64,
}

impl Link {
    fn new(
        connection: Arc<Connection>,
        agent_id: Uuid,
        environment: String,
        last_seen: Option<i64>,
    ) -> Self {
        let info = Environment {
            agent_id,
            environment,
            url: connection.url.clone(),
            last_seen,
            status: Status::Unknown,
            detail: None,
            http_status: None,
            checked_at: None,
            failures: 0,
            last_runtime: None,
            platform: None,
            latency_ms: None,
        };
        Self {
            connection,
            info,
            host: None,
            checked: None,
            saved_at: last_seen.unwrap_or(0),
        }
    }

    fn snapshot(&self) -> Environment {
        let mut info = self.info.clone();
        if self.host.is_some()
            && self
                .checked
                .is_none_or(|at| at.elapsed() > Duration::from_secs(8))
        {
            info.status = Status::Offline;
            info.detail = Some("Health check expired.");
            info.latency_ms = None;
        }
        info
    }

    fn update(&mut self, result: Result<Sample, Failure>, started: Instant) {
        self.checked = Some(started);
        self.info.checked_at = Some(now());
        match result {
            Ok(sample) => {
                self.info.failures = 0;
                self.info.http_status = None;
                self.info.last_runtime = sample.host.runtime;
                self.info.platform = Some(sample.host.platform.clone());
                self.info.environment = sample.host.environment.clone();
                self.info.latency_ms = Some(sample.latency_ms);
                self.info.last_seen = Some(now());
                self.info.status = if sample.latency_ms >= 1000 {
                    Status::Degraded
                } else {
                    Status::Online
                };
                self.info.detail = (sample.latency_ms >= 1000).then_some("Slow agent response.");
                self.host = Some(sample.host);
            }
            Err(failure) => {
                self.info.failures = self.info.failures.saturating_add(1);
                let status = failure.status();
                self.info.status = if status == Status::Offline
                    && self.info.failures == 1
                    && self.host.is_some()
                {
                    Status::Degraded
                } else {
                    status
                };
                self.info.latency_ms = None;
                self.info.detail = Some(failure.detail());
                self.info.http_status = failure.http_status();
                self.host = None;
            }
        }
    }
}

struct Peer {
    id: String,
    settings: Settings,
    links: Vec<Link>,
}

impl Peer {
    // Never choose the fastest responder if two OS installations answer.
    fn active(&self) -> Result<Option<&Link>> {
        let mut active = None;
        for link in &self.links {
            let state = link.snapshot();
            ensure!(state.status != Status::Conflict, "Agent identity mismatch.");
            if link.host.is_some() && state.status != Status::Offline {
                ensure!(active.is_none(), "Multiple environments are online.");
                active = Some(link);
            }
        }
        Ok(active)
    }

    fn device(&self) -> Device {
        let environments: Vec<_> = self.links.iter().map(Link::snapshot).collect();
        let best = environments
            .iter()
            .max_by_key(|e| e.status)
            .expect("device must have an environment");
        let (host, status, detail, url, latency_ms) = match self.active() {
            Err(_) => (
                None,
                Status::Conflict,
                Some("Multiple active environments or an unexpected agent identity."),
                &best.url,
                None,
            ),
            Ok(None) => (None, best.status, best.detail, &best.url, None),
            Ok(Some(l)) => (
                l.host.clone(),
                l.info.status,
                l.info.detail,
                &l.info.url,
                l.info.latency_ms,
            ),
        };
        let address = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default();
        Device {
            id: self.id.clone(),
            settings: self.settings.clone(),
            address,
            host,
            status,
            detail,
            latency_ms,
            can_wake: self.settings.wake.is_some() && status == Status::Offline,
            last_seen: environments.iter().filter_map(|e| e.last_seen).max(),
            environments,
        }
    }
}

#[derive(Clone)]
pub struct Registry {
    pub agent_id: Uuid,
    inner: Arc<Mutex<Store>>,
}

pub struct Store {
    db: Sqlite,
    cipher: XChaCha20Poly1305,
    peers: Vec<Peer>,
}

fn private_file(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    Ok(options.write(true).create_new(true).open(path)?)
}

impl Registry {
    pub fn open(config: &Path) -> Result<Self> {
        let path = config.with_extension("sqlite3");
        let key_path = config.with_extension("sqlite3.key");
        ensure!(
            config != path && config != key_path,
            "use a TOML config path"
        );
        if !path.exists() {
            if !key_path.exists() {
                let mut key = private_file(&key_path)?;
                key.write_all(&rand::random::<[u8; 32]>())?;
                key.sync_all()?;
            }
            private_file(&path)?;
        }
        #[cfg(unix)]
        for file in [&path, &key_path] {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                fs::metadata(file)?.permissions().mode() & 0o077 == 0,
                "restrict {} to its owner (chmod 600)",
                file.display()
            );
        }
        let key = fs::read(key_path)
            .context("cannot read registry key; restore the matching .sqlite3.key file")?;
        let cipher = XChaCha20Poly1305::new_from_slice(&key)
            .map_err(|_| anyhow::anyhow!("invalid registry key"))?;
        let mut db = Sqlite::open(path)?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA secure_delete=ON;")?;
        match db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? {
            0 => {
                let tx = db.transaction()?;
                tx.execute_batch(include_str!("schema.sql"))?;
                tx.execute(
                    "INSERT INTO identity VALUES (?)",
                    [Uuid::new_v4().to_string()],
                )?;
                tx.commit()?;
            }
            1 => {}
            _ => bail!("unsupported registry schema; update Arelius"),
        }
        let agent_id = db
            .query_row("SELECT agent_id FROM identity", [], |r| {
                r.get::<_, String>(0)
            })?
            .parse()?;
        let mut store = Store {
            db,
            cipher,
            peers: vec![],
        };
        store.load()?;
        Ok(Self {
            agent_id,
            inner: Arc::new(Mutex::new(store)),
        })
    }

    // The mutex serializes the committed registry and its in-memory snapshots.
    // Never hold it across a network request or run SQLite on a Tokio worker.
    pub async fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            let mut store = inner
                .lock()
                .map_err(|_| anyhow::anyhow!("registry unavailable"))?;
            f(&mut store)
        })
        .await?
    }
}

pub type Probe = (Uuid, Arc<Connection>);

impl Store {
    fn load(&mut self) -> Result<()> {
        let mut devices = self
            .db
            .prepare("SELECT id,settings FROM devices ORDER BY rowid")?;
        let mut links = self.db.prepare(
            "SELECT agent_id, url, credential, environment, last_seen
             FROM environments WHERE device_id=? ORDER BY rowid",
        )?;
        let mut rows = devices.query([])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let settings = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let mut peer = Peer {
                id,
                settings,
                links: vec![],
            };
            let mut envs = links.query([&peer.id])?;
            while let Some(env) = envs.next()? {
                let agent_id: Uuid = env.get::<_, String>(0)?.parse()?;
                let url: String = env.get(1)?;
                let data: Vec<u8> = env.get(2)?;
                ensure!(data.len() > 24, "invalid credential");
                let (nonce, encrypted) = data.split_at(24);
                let bytes = self
                    .cipher
                    .decrypt(
                        XNonce::from_slice(nonce),
                        Payload {
                            msg: encrypted,
                            aad: format!("{agent_id}:{url}").as_bytes(),
                        },
                    )
                    .map_err(|_| {
                        anyhow::anyhow!(
                            "cannot unlock registry credentials; check the matching key file"
                        )
                    })?;
                let connection = Connection {
                    url,
                    token: String::from_utf8(bytes)?,
                };
                peer.links.push(Link::new(
                    Arc::new(connection),
                    agent_id,
                    env.get(3)?,
                    env.get(4)?,
                ));
            }
            ensure!(
                !peer.links.is_empty(),
                "registry device missing environments"
            );
            self.peers.push(peer);
        }
        Ok(())
    }

    pub fn devices(&self) -> Vec<Device> {
        self.peers.iter().map(Peer::device).collect()
    }

    fn index(&self, id: &str) -> Result<usize> {
        self.peers
            .iter()
            .position(|p| p.id == id)
            .context("Device is not registered.")
    }

    pub fn register(
        &mut self,
        target: Option<String>,
        settings: Settings,
        connection: Arc<Connection>,
        sample: Sample,
        replace: Option<Uuid>,
    ) -> Result<Device> {
        let agent = sample.host.agent_id;
        let index = target.as_deref().map(|id| self.index(id)).transpose()?;
        let existing = replace
            .map(|old| {
                index
                    .and_then(|i| {
                        self.peers[i]
                            .links
                            .iter()
                            .position(|l| l.info.agent_id == old)
                    })
                    .context("The selected installation is no longer registered.")
            })
            .transpose()?;
        for link in self.peers.iter().flat_map(|p| &p.links) {
            if Some(link.info.agent_id) == replace {
                continue;
            }
            ensure!(
                link.info.agent_id != agent,
                "This agent is already registered."
            );
            ensure!(
                link.connection.token != connection.token,
                "Use a different token for each installation."
            );
        }
        let id = target.unwrap_or_else(|| Uuid::new_v4().to_string());
        let nonce = rand::random::<[u8; 24]>();
        let mut credential = nonce.to_vec();
        credential.extend(
            self.cipher
                .encrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: connection.token.as_bytes(),
                        aad: format!("{agent}:{}", connection.url).as_bytes(),
                    },
                )
                .map_err(|_| anyhow::anyhow!("credential storage error"))?,
        );
        let mut link = Link::new(connection, agent, sample.host.environment.clone(), None);
        link.update(Ok(sample), Instant::now());
        link.saved_at = link.info.last_seen.unwrap();
        let tx = self.db.transaction()?;
        if index.is_none() {
            settings.validate()?;
            ensure!(
                settings.wake.is_none(),
                "Configure wake after registration."
            );
            tx.execute(
                "INSERT INTO devices VALUES (?,?)",
                params![id, serde_json::to_string(&settings)?],
            )?;
        }
        let values = params![
            agent.to_string(),
            id,
            link.info.url,
            credential,
            link.info.environment,
            link.info.last_seen,
            replace.map(|old| old.to_string())
        ];
        if replace.is_some() {
            let changed = tx.execute(
                "UPDATE environments SET agent_id=?1,url=?3,credential=?4,environment=?5,last_seen=?6
                 WHERE device_id=?2 AND agent_id=?7",
                values,
            )?;
            ensure!(
                changed == 1,
                "The selected installation is no longer registered."
            );
        } else {
            tx.execute(
                "INSERT INTO environments(agent_id,device_id,url,credential,environment,last_seen)
                 VALUES (?,?,?,?,?,?)",
                &values[..6],
            )?;
        }
        tx.commit()?;
        let i = index.unwrap_or_else(|| {
            self.peers.push(Peer {
                id,
                settings,
                links: vec![],
            });
            self.peers.len() - 1
        });
        if let Some(j) = existing {
            self.peers[i].links[j] = link
        } else {
            self.peers[i].links.push(link)
        }
        Ok(self.peers[i].device())
    }

    pub fn edit(&mut self, id: &str, settings: Settings, local: &Host) -> Result<Device> {
        settings.validate()?;
        let i = self.index(id)?;
        if let Some(w) = &settings.wake {
            ensure!(w.relay != id, "A device cannot wake itself.");
            if self.peers[i].settings.wake.as_ref() != Some(w) {
                let relay = if w.relay == "local" {
                    local
                } else {
                    self.route(&w.relay)?.1
                };
                ensure!(
                    relay.capabilities.wake_broadcasts.contains(&w.broadcast),
                    "Relay does not allow this broadcast."
                );
            }
        }
        self.db.execute(
            "UPDATE devices SET settings=? WHERE id=?",
            params![serde_json::to_string(&settings)?, id],
        )?;
        self.peers[i].settings = settings;
        Ok(self.peers[i].device())
    }

    pub fn remove(&mut self, id: &str, agent: Option<Uuid>) -> Result<()> {
        let i = self.index(id)?;
        if let Some(agent) = agent {
            let links = &mut self.peers[i].links;
            ensure!(
                links.len() > 1,
                "Remove the device to delete its last environment."
            );
            let j = links
                .iter()
                .position(|l| l.info.agent_id == agent)
                .context("Unknown installation.")?;
            self.db.execute(
                "DELETE FROM environments WHERE agent_id=?",
                [agent.to_string()],
            )?;
            links.remove(j);
        } else {
            ensure!(
                !self
                    .peers
                    .iter()
                    .any(|p| p.settings.wake.as_ref().is_some_and(|w| w.relay == id)),
                "Remove this relay from other devices first."
            );
            self.db.execute("DELETE FROM devices WHERE id=?", [id])?;
            self.peers.remove(i);
        }
        Ok(())
    }

    pub fn route(&self, id: &str) -> Result<(Arc<Connection>, &Host)> {
        let link = self.peers[self.index(id)?]
            .active()?
            .context("No fresh connection to this device.")?;
        Ok((link.connection.clone(), link.host.as_ref().unwrap()))
    }

    pub fn wake(&self, id: &str) -> Result<Wake> {
        let peer = &self.peers[self.index(id)?];
        ensure!(
            peer.device().status == Status::Offline,
            "Only offline devices can be woken."
        );
        peer.settings
            .wake
            .clone()
            .context("Wake is not configured.")
    }

    pub fn probes(&self, id: Option<&str>) -> Result<Vec<Probe>> {
        if let Some(id) = id {
            self.index(id)?;
        }
        Ok(self
            .peers
            .iter()
            .filter(|p| id.is_none_or(|id| p.id == id))
            .flat_map(|p| &p.links)
            .map(|l| (l.info.agent_id, l.connection.clone()))
            .collect())
    }

    pub fn observe(
        &mut self,
        probe: Probe,
        start: Instant,
        result: Result<Sample, Failure>,
    ) -> Result<Option<Duration>> {
        // Arc identity distinguishes an old in-flight check from a replaced credential.
        let Some(l) = self
            .peers
            .iter_mut()
            .flat_map(|p| &mut p.links)
            .find(|l| Arc::ptr_eq(&l.connection, &probe.1))
        else {
            return Ok(None);
        };
        if l.checked.is_none_or(|previous| previous <= start) {
            let was_online = l.host.is_some();
            let renamed = result
                .as_ref()
                .is_ok_and(|s| s.host.environment != l.info.environment);
            l.update(result, start);
            // Persist transitions immediately and checkpoint healthy peers every 30s.
            if renamed
                || was_online != l.host.is_some()
                || l.info
                    .last_seen
                    .is_some_and(|t| t.saturating_sub(l.saved_at) >= 30)
            {
                self.db.execute(
                    "UPDATE environments SET environment=?,last_seen=? WHERE agent_id=?",
                    params![l.info.environment, l.info.last_seen, probe.0.to_string()],
                )?;
                l.saved_at = l.info.last_seen.unwrap_or(0);
            }
        }
        Ok(Some(Duration::from_secs(
            (2u64 << l.info.failures.saturating_sub(1).min(4)).min(30),
        )))
    }
}
