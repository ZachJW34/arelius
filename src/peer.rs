//! The peer wire format is independent of the local platform and its permissions.
use crate::{
    config::{Backend, Config, Kind, Power, valid_token},
    metrics::Metrics,
};
use anyhow::{Result, ensure};
use reqwest::{Client, Url, dns};
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub const API_VERSION: u32 = 2;

#[derive(Clone, Serialize, Deserialize)]
pub struct Host {
    pub api_version: u32,
    pub version: String,
    pub agent_id: Uuid,
    pub name: String,
    pub kind: Kind,
    pub platform: String,
    pub environment: String,
    pub capabilities: Capabilities,
    pub metrics: Option<Metrics>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub input: Option<Backend>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_unavailable: Option<String>,
    pub power: Vec<Power>,
    pub actions: Vec<ActionInfo>,
    pub boots: Vec<String>,
    pub metrics: bool,
    pub gpu: bool,
    pub wake_broadcasts: Vec<Ipv4Addr>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ActionInfo {
    id: String,
    name: String,
}

impl Host {
    pub fn local(cfg: &Config, agent_id: Uuid, metrics: Option<Metrics>) -> Self {
        Self {
            api_version: API_VERSION,
            version: env!("CARGO_PKG_VERSION").into(),
            agent_id,
            platform: std::env::consts::OS.into(),
            name: cfg.name.clone(),
            kind: cfg.kind,
            environment: cfg.environment.clone(),
            capabilities: Capabilities {
                input: cfg.input,
                input_unavailable: None,
                power: cfg.power.clone(),
                actions: cfg
                    .actions
                    .iter()
                    .map(|a| ActionInfo {
                        id: a.id.clone(),
                        name: a.name.clone(),
                    })
                    .collect(),
                boots: cfg.boots.iter().map(|b| b.environment.clone()).collect(),
                metrics: true,
                gpu: metrics.as_ref().is_some_and(|m| m.gpu.is_some()),
                wake_broadcasts: cfg.wake_broadcasts.clone(),
            },
            metrics,
        }
    }
}

// Only a user-supplied origin and a fixed API path may be requested. Enforce
// the address policy in the transport resolver on every new connection.
fn allowed_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            v.is_loopback()
                || v.is_private()
                || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1]))
        }
        IpAddr::V6(v) => v.is_loopback() || v.is_unique_local(),
    }
}

pub struct PrivateDns;
impl dns::Resolve for PrivateDns {
    fn resolve(&self, name: dns::Name) -> dns::Resolving {
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|addr| allowed_ip(addr.ip()))
                .collect::<Vec<_>>();
            if addresses.is_empty() {
                return Err("no private network address".into());
            }
            Ok(Box::new(addresses.into_iter()) as dns::Addrs)
        })
    }
}

// Never serialize or print this type. Changing origin requires fresh credentials.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub url: String,
    pub token: String,
}

impl Connection {
    pub fn validate(&mut self, local_token: &str) -> Result<()> {
        ensure!(
            valid_token(&self.token) && self.token != local_token,
            "Enter a separate access token from the other agent."
        );
        let url = Url::parse(&self.url).map_err(|_| anyhow::anyhow!("Invalid agent URL."))?;
        ensure!(
            url.host().is_some()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none()
                && url.username().is_empty()
                && url.password().is_none(),
            "Enter only an agent origin, without credentials, path or query."
        );
        let ip = url
            .host_str()
            .unwrap()
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .ok();
        ensure!(
            ip.is_none_or(allowed_ip),
            "Use a Tailscale or private LAN address."
        );
        ensure!(
            url.scheme() == "https"
                || (url.scheme() == "http" && ip.is_some_and(|i| i.is_loopback())),
            "Use HTTPS for remote agents. HTTP is only supported on a loopback IP."
        );
        self.url = url.origin().ascii_serialization();
        Ok(())
    }
    pub fn endpoint(&self) -> String {
        format!("{}/api/agent", self.url)
    }

    pub async fn probe(&self, client: &Client, expected: Option<Uuid>) -> Result<Sample, Failure> {
        let start = Instant::now();
        let response = client
            .get(self.endpoint())
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .map_err(connection_failure)?;
        if matches!(response.status().as_u16(), 401 | 403) {
            return Err(Failure(Status::Unauthorized, "Access token rejected."));
        }
        if response.status().is_server_error() {
            return Err(Failure::offline(
                "Server error. Verify the agent behind the HTTPS proxy is running.",
            ));
        }
        if !response.status().is_success() {
            return Err(Failure(
                Status::Incompatible,
                "The agent endpoint returned an unexpected HTTP status.",
            ));
        }
        let data = limited(response)
            .await
            .map_err(|_| Failure::offline("Incomplete or oversized agent response."))?;
        let host: Host = serde_json::from_slice(&data)
            .map_err(|_| Failure(Status::Incompatible, "Expected an Arelius v0.2 agent."))?;
        if host.api_version != API_VERSION
            || host.agent_id.is_nil()
            || host.environment.trim().is_empty()
        {
            return Err(Failure(
                Status::Incompatible,
                "Incompatible agent protocol or invalid identity.",
            ));
        }
        if expected.is_some_and(|id| id != host.agent_id) {
            return Err(Failure(
                Status::Conflict,
                "Agent identity changed. Verify the installation before registering it again.",
            ));
        }
        Ok(Sample {
            host,
            latency_ms: start.elapsed().as_millis() as u64,
        })
    }
}

// Return actionable diagnostics without forwarding transport internals or URLs.
fn connection_failure(error: reqwest::Error) -> Failure {
    use std::error::Error;
    if error.is_timeout() {
        return Failure::offline("Connection timed out. Check network access and the agent port.");
    }
    let mut cause = error.source();
    while let Some(err) = cause {
        if let Some(io) = err.downcast_ref::<std::io::Error>()
            && io.kind() == std::io::ErrorKind::ConnectionRefused
        {
            return Failure::offline("Connection refused. Verify the port and start the agent.");
        }
        let message = err.to_string().to_lowercase();
        if message.contains("certificate") || message.contains("tls") {
            return Failure::offline("TLS failed. Check the HTTPS hostname and certificate.");
        }
        if message.contains("dns") || message.contains("no private network address") {
            return Failure::offline("No private address found. Check DNS and Tailscale.");
        }
        cause = err.source();
    }
    Failure::offline("Agent unreachable. Check network access and the agent port.")
}

pub async fn limited(mut res: reqwest::Response) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(buf.len() + chunk.len() <= 256 * 1024, "oversized response");
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

#[derive(Clone, Serialize)]
pub struct Sample {
    pub host: Host,
    pub latency_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Unknown,
    Offline,
    Degraded,
    Incompatible,
    Unauthorized,
    Online,
    Conflict,
}
pub struct Failure(pub Status, pub &'static str);
impl Failure {
    pub fn offline(detail: &'static str) -> Self {
        Self(Status::Offline, detail)
    }
}
