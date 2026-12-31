use crate::{
    agent::{self, Request},
    config::{Config, Kind},
    desktop::InputDevice,
    metrics::{self, Metrics},
    peer::{self, Connection, Host, Sample},
    registry::{Device, Probe, Registry, Settings},
};
use anyhow::Result;
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use tokio::sync::{Notify, Semaphore, watch};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};
use uuid::Uuid;

#[cfg(test)]
mod tests;

type App = Arc<Controller>;
type ApiResult<T = String> = Result<T, (StatusCode, String)>;

struct Controller {
    cfg: Config,
    runtime: peer::Runtime,
    input: Option<InputDevice>,
    metrics: watch::Receiver<Option<Metrics>>,
    registry: Registry,
    slots: Semaphore,
    tests: Semaphore,
    refresh: Notify,
    client: Client,
}

impl Controller {
    fn host(&self) -> Host {
        let mut host = Host::local(
            &self.cfg,
            self.registry.agent_id,
            self.metrics.borrow().clone(),
        );
        host.capabilities.input_unavailable = self.input.as_ref().and_then(InputDevice::problem);
        host.runtime = Some(self.runtime);
        host
    }

    async fn probe(&self, probe: Probe) -> Result<Option<Duration>> {
        let start = Instant::now();
        let result = probe.1.probe(&self.client, Some(probe.0)).await;
        self.registry
            .call(move |s| s.observe(probe, start, result))
            .await
    }

    fn monitor(self: &Arc<Self>, (id, connection): Probe) {
        let weak = Arc::downgrade(&connection);
        let app = Arc::downgrade(self);
        tokio::spawn(async move {
            while let (Some(app), Some(conn)) = (app.upgrade(), weak.upgrade()) {
                let delay = match app.probe((id, conn)).await {
                    Ok(Some(delay)) => delay,
                    Ok(None) => break,
                    Err(e) => {
                        eprintln!("Health checkpoint failed: {e}");
                        Duration::from_secs(2)
                    }
                };
                tokio::select! {
                    _=tokio::time::sleep(delay)=>{},
                    _=app.refresh.notified()=>{},
                }
            }
        });
    }
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .dns_resolver(Arc::new(peer::PrivateDns))
        .timeout(Duration::from_secs(35))
        .build()?)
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

fn invalid(e: anyhow::Error) -> (StatusCode, String) {
    if e.is::<rusqlite::Error>() || e.is::<tokio::task::JoinError>() {
        eprintln!("Registry error: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Registry unavailable.".into(),
        )
    } else {
        (StatusCode::UNPROCESSABLE_ENTITY, e.to_string())
    }
}
fn busy(_: tokio::sync::TryAcquireError) -> (StatusCode, String) {
    (StatusCode::TOO_MANY_REQUESTS, "Agent is busy.".into())
}

async fn devices(State(app): State<App>) -> ApiResult<Json<Vec<Device>>> {
    let mut devices = vec![Device::local(app.host(), app.cfg.bind.ip().to_string())];
    devices.extend(
        app.registry
            .call(|s| Ok(s.devices()))
            .await
            .map_err(invalid)?,
    );
    for i in 1..devices.len() {
        if devices[i].can_wake
            && let Some(wake) = &devices[i].settings.wake
        {
            let allowed = devices
                .iter()
                .find(|d| d.id == wake.relay)
                .and_then(|relay| relay.host.as_ref())
                .is_some_and(|host| host.capabilities.wake_broadcasts.contains(&wake.broadcast));
            if !allowed {
                devices[i].can_wake = false;
                devices[i].detail = Some("Saved Wake-on-LAN relay or broadcast is unavailable.");
            }
        }
    }
    Ok(Json(devices))
}

async fn verify(
    app: &App,
    connection: &mut Connection,
    expected: Option<Uuid>,
) -> ApiResult<Sample> {
    let _slot = app.tests.try_acquire().map_err(busy)?;
    connection.validate(&app.cfg.token).map_err(invalid)?;
    let sample = connection.probe(&app.client, expected).await.map_err(|e| {
        let detail = match e.http_status() {
            Some(code) => format!("HTTP {code} · {}", e.detail()),
            None => e.detail().into(),
        };
        (StatusCode::UNPROCESSABLE_ENTITY, detail)
    })?;
    if sample.host.agent_id == app.registry.agent_id {
        return Err((
            StatusCode::CONFLICT,
            "Cannot register this agent as its own peer.".into(),
        ));
    }
    Ok(sample)
}

async fn test(
    State(app): State<App>,
    Json(mut connection): Json<Connection>,
) -> ApiResult<Json<Sample>> {
    verify(&app, &mut connection, None).await.map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Registration {
    connection: Connection,
    agent_id: Uuid,
    device_id: Option<String>,
    name: String,
    kind: Kind,
}

async fn register(
    State(app): State<App>,
    Json(mut data): Json<Registration>,
) -> ApiResult<Json<Device>> {
    let sample = verify(&app, &mut data.connection, Some(data.agent_id)).await?;
    let conn = Arc::new(data.connection);
    let probe = (data.agent_id, conn.clone());
    let settings = Settings {
        name: data.name,
        kind: data.kind,
        wake: None,
    };
    let device = app
        .registry
        .call(move |s| s.register(data.device_id, settings, conn, sample, None))
        .await
        .map_err(invalid)?;
    app.monitor(probe);
    Ok(Json(device))
}

async fn reconnect(
    State(app): State<App>,
    Path((id, agent)): Path<(String, Uuid)>,
    Json(connection): Json<Connection>,
) -> ApiResult<Json<Device>> {
    update_connection(app, id, agent, agent, connection).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    agent_id: Uuid,
    connection: Connection,
}

async fn replace(
    State(app): State<App>,
    Path((id, old)): Path<(String, Uuid)>,
    Json(data): Json<Replacement>,
) -> ApiResult<Json<Device>> {
    if data.agent_id == old {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Same installation. Use Edit connection.".into(),
        ));
    }
    update_connection(app, id, old, data.agent_id, data.connection).await
}

async fn update_connection(
    app: App,
    id: String,
    old: Uuid,
    agent: Uuid,
    mut connection: Connection,
) -> ApiResult<Json<Device>> {
    let sample = verify(&app, &mut connection, Some(agent)).await?;
    let conn = Arc::new(connection);
    let probe = (agent, conn.clone());
    let settings = Settings {
        name: sample.host.name.clone(),
        kind: sample.host.kind,
        wake: None,
    };
    let device = app
        .registry
        .call(move |s| s.register(Some(id), settings, conn, sample, Some(old)))
        .await
        .map_err(invalid)?;
    app.monitor(probe);
    Ok(Json(device))
}

async fn edit(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(settings): Json<Settings>,
) -> ApiResult<Json<Device>> {
    let local = app.host();
    app.registry
        .call(move |s| s.edit(&id, settings, &local))
        .await
        .map(Json)
        .map_err(invalid)
}
async fn remove(State(app): State<App>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.registry
        .call(move |s| s.remove(&id, None))
        .await
        .map_err(invalid)?;
    Ok(StatusCode::NO_CONTENT)
}
async fn detach(
    State(app): State<App>,
    Path((id, agent)): Path<(String, Uuid)>,
) -> ApiResult<StatusCode> {
    app.registry
        .call(move |s| s.remove(&id, Some(agent)))
        .await
        .map_err(invalid)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn check(State(app): State<App>, Path(id): Path<String>) -> ApiResult<Json<Device>> {
    let _slot = app.tests.try_acquire().map_err(busy)?;
    let target = id.clone();
    let probes = app
        .registry
        .call(move |s| s.probes(Some(&target)))
        .await
        .map_err(invalid)?;
    let mut tasks = tokio::task::JoinSet::new();
    for probe in probes {
        let app = app.clone();
        tasks.spawn(async move { app.probe(probe).await });
    }
    while let Some(result) = tasks.join_next().await {
        result.map_err(|e| invalid(e.into()))?.map_err(invalid)?;
    }
    app.refresh.notify_waiters();
    app.registry
        .call(move |s| {
            s.devices()
                .into_iter()
                .find(|d| d.id == id)
                .ok_or_else(|| anyhow::anyhow!("Device removed."))
        })
        .await
        .map(Json)
        .map_err(invalid)
}

#[derive(Default, Deserialize, Serialize)]
struct Target {
    expected: Option<String>,
    agent_id: Option<Uuid>,
}
impl Target {
    fn matches(&self, host: &Host) -> ApiResult<()> {
        if self
            .expected
            .as_ref()
            .is_some_and(|env| *env != host.environment)
            || self.agent_id.is_some_and(|id| id != host.agent_id)
        {
            return Err((
                StatusCode::CONFLICT,
                "Agent or environment changed; refresh and retry.".into(),
            ));
        }
        Ok(())
    }
}

async fn local(
    State(app): State<App>,
    Query(target): Query<Target>,
    Json(req): Json<Request>,
) -> ApiResult {
    target.matches(&app.host())?;
    let _permit = app.slots.try_acquire().map_err(busy)?;
    agent::run(&app.cfg, app.input.as_ref(), req)
        .await
        .map_err(|e| (StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))
}

async fn dispatch(
    State(app): State<App>,
    Path(mut id): Path<String>,
    Query(mut target): Query<Target>,
    Json(mut req): Json<Request>,
) -> ApiResult {
    if matches!(req, Request::Relay { .. }) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Select a configured wake target.".into(),
        ));
    }
    if matches!(req, Request::Wake) {
        let w = app
            .registry
            .call(move |s| s.wake(&id))
            .await
            .map_err(invalid)?;
        id = w.relay;
        req = Request::Relay {
            mac: w.mac,
            broadcast: w.broadcast,
        };
        target = Target::default();
    }
    if id == "local" {
        return local(State(app), Query(target), Json(req)).await;
    }
    let (connection, host) = app
        .registry
        .call(move |s| {
            let (conn, h) = s.route(&id)?;
            Ok((conn, h.clone()))
        })
        .await
        .map_err(|e| (StatusCode::CONFLICT, e.to_string()))?;
    target.matches(&host)?;
    // Pin both identity and environment even for CLI callers. No recursive routing.
    let target = Target {
        expected: Some(host.environment),
        agent_id: Some(host.agent_id),
    };
    let response = app
        .client
        .post(connection.endpoint())
        .bearer_auth(&connection.token)
        .query(&target)
        .json(&req)
        .send()
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "Agent unreachable.".into()))?;
    let status = response.status();
    if status.is_redirection() || status == StatusCode::UNAUTHORIZED {
        return Err((
            StatusCode::BAD_GATEWAY,
            "Peer rejected the connection. Check its address and token.".into(),
        ));
    }
    let body = peer::limited(response)
        .await
        .map_err(|_| (StatusCode::BAD_GATEWAY, "Invalid peer response.".into()))?;
    let text = String::from_utf8_lossy(&body).into_owned();
    if !status.is_success() {
        return Err((status, text));
    }
    Ok(text)
}

pub async fn serve(
    cfg: Config,
    web: PathBuf,
    path: &std::path::Path,
    service_user: Option<crate::platform::ServiceUser>,
    ready: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(cfg.bind).await?;
    let app = Arc::new(Controller {
        runtime: peer::Runtime {
            service: service_user.is_some(),
            started_at: crate::registry::now(),
        },
        registry: Registry::open(path)?,
        input: cfg
            .input
            .map(|b| InputDevice::open(b, service_user))
            .transpose()?,
        cfg,
        metrics: metrics::sample(),
        client: client()?,
        slots: Semaphore::new(4),
        tests: Semaphore::new(4),
        refresh: Notify::new(),
    });
    for probe in app.registry.call(|s| s.probes(None)).await? {
        app.monitor(probe);
    }
    println!(
        "Arelius {} listening on http://{}",
        env!("CARGO_PKG_VERSION"),
        listener.local_addr()?
    );
    if !web.join("index.html").exists() {
        eprintln!("API only: run `pnpm build` to enable the controller.");
    }
    let router = router(app, web);
    ready()?;
    axum::serve(listener, router).await?;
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
        .route("/api/devices/{id}", post(dispatch))
        .route("/api/registry/test", post(test))
        .route("/api/registry", post(register))
        .route("/api/registry/{id}", put(edit).delete(remove))
        .route("/api/registry/{id}/check", post(check))
        .route(
            "/api/registry/{id}/environments/{agent}/replace",
            post(replace),
        )
        .route(
            "/api/registry/{id}/environments/{agent}",
            put(reconnect).delete(detach),
        )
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
