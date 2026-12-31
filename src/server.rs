use crate::{
    agent::{self, Request},
    config::{Backend, Config, Kind, Peer, Power},
    metrics::{self, Metrics},
    platform::InputDevice,
};
use anyhow::Result;
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::sync::{Semaphore, watch};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

#[derive(Serialize, Deserialize, Clone)]
struct Host {
    environment: String,
    input: Option<Backend>,
    power: Vec<Power>,
    actions: Vec<ActionInfo>,
    boots: Vec<String>,
    metrics: Option<Metrics>,
}

#[derive(Serialize, Deserialize, Clone)]
struct ActionInfo {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct Device<'a> {
    id: &'a str,
    name: &'a str,
    kind: Kind,
    address: String,
    can_wake: bool,
    host: Option<Host>,
}

type PeerState = Option<(usize, Host)>;
type App = Arc<Controller>;
type ApiResult = Result<String, (StatusCode, String)>;

struct Controller {
    cfg: Config,
    input: Option<InputDevice>,
    metrics: watch::Receiver<Option<Metrics>>,
    peers: Vec<watch::Receiver<PeerState>>,
    slots: Semaphore,
    client: Client,
}

impl Controller {
    fn host(&self) -> Host {
        Host {
            environment: self.cfg.environment.clone(),
            input: self.cfg.input,
            power: self.cfg.power.clone(),
            actions: self
                .cfg
                .actions
                .iter()
                .map(|a| ActionInfo {
                    id: a.id.clone(),
                    name: a.name.clone(),
                })
                .collect(),
            boots: self
                .cfg
                .boots
                .iter()
                .map(|b| b.environment.clone())
                .collect(),
            metrics: self.metrics.borrow().clone(),
        }
    }
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(35))
        .build()?)
}

fn endpoint(peer: &Peer, index: usize) -> String {
    format!("{}/api/agent", peer.urls[index].trim_end_matches('/'))
}

// An agent always reports only its own state, even if it controls peers itself.
async fn discover(client: &Client, peer: &Peer) -> PeerState {
    let mut tasks = tokio::task::JoinSet::new();
    for i in 0..peer.urls.len() {
        let req = client
            .get(endpoint(peer, i))
            .bearer_auth(&peer.token)
            .timeout(Duration::from_millis(1600));
        tasks.spawn(async move {
            let res = req.send().await.ok()?.error_for_status().ok()?;
            Some((i, res.json::<Host>().await.ok()?))
        });
    }
    while let Some(res) = tasks.join_next().await {
        if let Ok(Some(found)) = res {
            return Some(found);
        }
    }
    None
}

async fn authorized(
    State(app): State<App>,
    req: axum::http::Request<Body>,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .unwrap_or("");
    if !bool::from(app.cfg.token.as_bytes().ct_eq(token.as_bytes())) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    next.run(req).await
}

async fn devices(State(app): State<App>) -> Response {
    let cfg = &app.cfg;
    let mut devices = vec![Device {
        id: "local",
        name: &cfg.name,
        kind: cfg.kind,
        address: cfg.bind.ip().to_string(),
        can_wake: false,
        host: Some(app.host()),
    }];
    for (peer, state) in cfg.devices.iter().zip(&app.peers) {
        let snapshot = state.borrow().clone();
        let index = snapshot.as_ref().map_or(0, |s| s.0);
        let url = reqwest::Url::parse(&peer.urls[index]).unwrap();
        devices.push(Device {
            id: &peer.id,
            name: &peer.name,
            kind: peer.kind,
            address: url.host_str().unwrap().to_owned(),
            can_wake: peer.mac.is_some(),
            host: snapshot.map(|s| s.1),
        });
    }
    Json(devices).into_response()
}

#[derive(Deserialize, Serialize)]
struct Target {
    expected: Option<String>,
}

async fn local(
    State(app): State<App>,
    Query(target): Query<Target>,
    Json(req): Json<Request>,
) -> ApiResult {
    if target
        .expected
        .is_some_and(|env| env != app.cfg.environment)
    {
        return Err((
            StatusCode::CONFLICT,
            "boot environment changed; refresh and retry".into(),
        ));
    }
    let _permit = app
        .slots
        .try_acquire()
        .map_err(|_| (StatusCode::TOO_MANY_REQUESTS, "agent is busy".into()))?;
    agent::run(&app.cfg, app.input.as_ref(), req)
        .await
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))
}

async fn dispatch(
    State(app): State<App>,
    Path(id): Path<String>,
    query: Query<Target>,
    Json(req): Json<Request>,
) -> ApiResult {
    if id == "local" {
        return local(State(app), query, Json(req)).await;
    }
    let (i, peer) = app
        .cfg
        .devices
        .iter()
        .enumerate()
        .find(|(_, p)| p.id == id)
        .ok_or((StatusCode::NOT_FOUND, "unknown device".into()))?;
    if matches!(req, Request::Wake) {
        return agent::wake(peer)
            .await
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()));
    }
    let index = app.peers[i]
        .borrow()
        .as_ref()
        .map(|s| s.0)
        .ok_or((StatusCode::SERVICE_UNAVAILABLE, "device is offline".into()))?;
    let response = app
        .client
        .post(endpoint(peer, index))
        .bearer_auth(&peer.token)
        .query(&query.0)
        .json(&req)
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "agent unreachable".into()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "agent response interrupted".into()))?;
    if status.is_client_error() {
        return Err((status, text));
    }
    if !status.is_success() {
        return Err((StatusCode::BAD_GATEWAY, text));
    }
    Ok(text)
}

pub async fn serve(cfg: Config, web: PathBuf, client: Client) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    let (senders, peers): (Vec<_>, Vec<_>) =
        cfg.devices.iter().map(|_| watch::channel(None)).unzip();
    let app = Arc::new(Controller {
        input: cfg.input.map(InputDevice::open).transpose()?,
        cfg,
        metrics: metrics::sample(),
        peers,
        client,
        slots: Semaphore::new(4),
    });
    for (i, tx) in senders.into_iter().enumerate() {
        let app = app.clone();
        tokio::spawn(async move {
            let mut timer = tokio::time::interval(Duration::from_secs(2));
            loop {
                timer.tick().await;
                tx.send_replace(discover(&app.client, &app.cfg.devices[i]).await);
            }
        });
    }
    println!("Arelius listening on http://{}", listener.local_addr()?);
    if !web.join("index.html").exists() {
        eprintln!("API only: run `pnpm build` to enable the controller.");
    }
    axum::serve(listener, router(app, web)).await?;
    Ok(())
}

fn router(app: App, web: PathBuf) -> Router {
    let policy = HeaderValue::from_static(
        "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    );
    Router::new()
        .route(
            "/api/agent",
            get(|State(app): State<App>| async move { Json(app.host()) }).post(local),
        )
        .route("/api/devices", get(devices))
        .route("/api/devices/{id}", axum::routing::post(dispatch))
        .layer(DefaultBodyLimit::max(8192))
        .route_layer(middleware::from_fn_with_state(app.clone(), authorized))
        .with_state(app)
        .route_service("/", ServeFile::new(web.join("index.html")))
        .nest_service("/assets", ServeDir::new(web.join("assets")))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            policy,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn forwards_input_to_a_peer_with_another_backend() -> Result<()> {
        let (environment, backend) = if cfg!(windows) {
            ("Linux", "uinput")
        } else {
            ("Windows", "sendinput")
        };
        let info = json!({
            "environment": environment, "input": backend, "power": [],
            "actions": [], "boots": [], "metrics": null,
        });
        let peer = Router::new().route(
            "/api/agent",
            get(move || async move { Json(info) }).post(
                move |headers: axum::http::HeaderMap,
                      Query(target): Query<Target>,
                      Json(req): Json<serde_json::Value>| async move {
                    assert_eq!(headers[header::AUTHORIZATION], "Bearer peer-token");
                    assert_eq!(target.expected.as_deref(), Some(environment));
                    assert_eq!(
                        req,
                        json!({"type":"input","event":{"kind":"key","key":"VolumeDown"}})
                    );
                    "received"
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let cfg: Config = toml::from_str(&format!(
            r#"
            bind = "127.0.0.1:0"
            token = "local-token"
            name = "controller"
            kind = "desktop"
            environment = "Local"
            [[devices]]
            id = "peer"
            name = "Peer"
            kind = "desktop"
            urls = ["http://{}"]
            token = "peer-token"
        "#,
            listener.local_addr()?
        ))?;
        let server = tokio::spawn(async move { axum::serve(listener, peer).await });
        let client = client()?;
        let state = discover(&client, &cfg.devices[0])
            .await
            .expect("peer online");
        assert_eq!(json!(state.1.input), backend);
        let app = Arc::new(Controller {
            cfg,
            input: None,
            metrics: watch::channel(None).1,
            peers: vec![watch::channel(Some(state)).1],
            slots: Semaphore::new(1),
            client,
        });
        let result = dispatch(
            State(app),
            Path("peer".into()),
            Query(Target {
                expected: Some(environment.into()),
            }),
            Json(Request::Input {
                event: agent::Input::Key {
                    key: agent::Key::VolumeDown,
                },
            }),
        )
        .await
        .unwrap();
        assert_eq!(result, "received");
        server.abort();
        Ok(())
    }

    #[tokio::test]
    async fn authenticated_api_enforces_action_and_environment() -> Result<()> {
        let mut cfg: Config = toml::from_str(
            r#"
            bind = "127.0.0.1:0"
            token = "test-only-private-token-for-api-test"
            name = "test"
            kind = "server"
            environment = "Linux"
            [[actions]]
            id = "hello"
            name = "Hello"
            program = "/usr/bin/printf"
            args = ["fixed output"]
        "#,
        )?;
        if cfg!(windows) {
            cfg.actions[0].program = std::env::var("ComSpec")?;
            cfg.actions[0].args = ["/D", "/C", "echo fixed output"].map(String::from).into();
        }
        let token = cfg.token.clone();
        let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
        let url = format!("http://{}/api/devices", listener.local_addr()?);
        let client = client()?;
        let controller = Arc::new(Controller {
            cfg,
            input: None,
            metrics: watch::channel(None).1,
            peers: vec![],
            slots: Semaphore::new(1),
            client: client.clone(),
        });
        let app = router(controller, "dist".into());
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        assert_eq!(
            client.get(&url).send().await?.status(),
            StatusCode::UNAUTHORIZED
        );
        let list = client
            .get(&url)
            .bearer_auth(&token)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        assert!(list.contains("hello"));
        for private in [&token, "printf", "cmd.exe", "fixed output"] {
            assert!(!list.contains(private));
        }
        let action = json!({"type":"run","id":"hello"});
        let post = |env: &str| {
            client
                .post(format!("{url}/local?expected={env}"))
                .bearer_auth(&token)
        };
        let wrong = post("Other").json(&action).send().await?;
        assert_eq!(wrong.status(), StatusCode::CONFLICT);
        let args = post("Linux")
            .json(&json!({"type":"run","id":"hello","args":["extra"]}))
            .send()
            .await?;
        assert_eq!(args.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let disabled = post("Linux")
            .json(&json!({"type":"input","event":{"kind":"move","x":1,"y":0}}))
            .send()
            .await?;
        assert_eq!(disabled.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(disabled.text().await?, "remote input is disabled");
        let res = post("Linux")
            .json(&action)
            .send()
            .await?
            .error_for_status()?;
        assert_eq!(res.text().await?.trim_end(), "fixed output");
        server.abort();
        Ok(())
    }
}
