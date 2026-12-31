use super::*;
use crate::{
    config::{self, Backend},
    peer::{Failure, Status},
    registry::Wake,
};
use serde_json::{Value, json};

fn node(dir: &std::path::Path, name: &str) -> Result<App> {
    let path = dir.join(format!("{name}.toml"));
    if !path.exists() {
        config::init(&path)?;
    }
    let mut cfg = Config::load(&path)?;
    cfg.name = name.into();
    cfg.actions.truncate(1);
    let action = &mut cfg.actions[0];
    if cfg!(windows) {
        action.program = std::env::var("ComSpec")?;
        action.args = ["/D", "/C", "echo fixed output"].map(String::from).into();
    } else {
        action.program = "/usr/bin/printf".into();
        action.args = vec!["fixed output".into()];
    }
    Ok(Arc::new(Controller {
        cfg,
        input: None,
        metrics: watch::channel(None).1,
        registry: Registry::open(&path)?,
        client: client()?,
        slots: Semaphore::new(2),
        tests: Semaphore::new(2),
        refresh: Notify::new(),
    }))
}

async fn serve_test(router: Router) -> Result<String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(url)
}

#[tokio::test]
async fn authenticated_api_enforces_action_and_environment() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let app = node(tmp.path(), "test")?;
    let base = serve_test(router(app.clone(), "dist".into())).await?;
    let url = format!("{base}/api/devices");
    let client = &app.client;
    for route in ["devices", "agent", "registry/test"] {
        let req = if route == "registry/test" {
            client.post(format!("{base}/api/{route}"))
        } else {
            client.get(format!("{base}/api/{route}"))
        };
        assert_eq!(req.send().await?.status(), 401);
    }
    let token = &app.cfg.token;
    let list = client
        .get(&url)
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    for private in [token.as_str(), "printf", "cmd.exe", "fixed output"] {
        assert!(!list.contains(private));
    }
    let action = json!({"type":"run","id":"uptime"});
    let post = |query: &str| {
        client
            .post(format!("{url}/local?{query}"))
            .bearer_auth(token)
    };
    for query in [
        "expected=Other".to_string(),
        format!("agent_id={}", Uuid::new_v4()),
    ] {
        assert_eq!(post(&query).json(&action).send().await?.status(), 409);
    }
    let extra = json!({"type":"run","id":"uptime","args":["extra"]});
    assert_eq!(post("").json(&extra).send().await?.status(), 422);
    let disabled = post("")
        .json(&json!({"type":"input","event":{"kind":"move","x":1,"y":0}}))
        .send()
        .await?;
    assert_eq!(disabled.status(), 422);
    assert_eq!(disabled.text().await?, "remote input is disabled");
    assert_eq!(
        post("")
            .json(&action)
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?
            .trim(),
        "fixed output"
    );
    Ok(())
}

#[tokio::test]
#[cfg(target_os = "linux")]
async fn agent_stays_online_without_a_desktop() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir()?;
    std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700))?;
    let mut app = node(tmp.path(), "service")?;
    let service = Arc::get_mut(&mut app).unwrap();
    service.cfg.input = Some(Backend::Uinput);
    let listener = crate::platform::Listener::at(&tmp.path().join("test.sock"))?;
    service.input = Some(InputDevice::listen(Backend::Uinput, listener));
    let origin = serve_test(router(app.clone(), "dist".into())).await?;
    let url = format!("{origin}/api/agent");
    let host = app
        .client
        .get(&url)
        .bearer_auth(&app.cfg.token)
        .send()
        .await?
        .error_for_status()?
        .json::<Host>()
        .await?;
    assert!(matches!(host.capabilities.input, Some(Backend::Uinput)));
    let reason = host.capabilities.input_unavailable.unwrap();
    assert!(reason.contains("disconnected"));
    let post = || app.client.post(&url).bearer_auth(&app.cfg.token);
    let input = post()
        .json(&json!({"type":"input","event":{"kind":"click","right":false}}))
        .send()
        .await?;
    assert_eq!(input.status(), 422);
    assert_eq!(input.text().await?, reason);
    let action = post()
        .json(&json!({"type":"run","id":app.cfg.actions[0].id}))
        .send()
        .await?;
    assert_eq!(action.error_for_status()?.text().await?, "fixed output");
    Ok(())
}

#[tokio::test]
async fn registration_pins_identity_and_forwards_to_a_foreign_backend() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let controller = node(tmp.path(), "test")?;
    let agent = node(tmp.path(), "foreign")?;
    let mut host = agent.host();
    host.capabilities.input = Some(if cfg!(windows) {
        Backend::Uinput
    } else {
        Backend::SendInput
    });
    let agent_id = host.agent_id;
    let remote_token = agent.cfg.token.clone();
    let expected = host.environment.clone();
    // Only this mock receives the command. No physical input device is opened.
    let peer = Router::new().route(
        "/api/agent",
        get(move || async move { Json(host) }).post(
            move |headers: axum::http::HeaderMap,
                  Query(target): Query<Target>,
                  Json(req): Json<Value>| async move {
                assert_eq!(
                    headers[header::AUTHORIZATION],
                    format!("Bearer {remote_token}")
                );
                assert_eq!(target.agent_id, Some(agent_id));
                assert_eq!(target.expected, Some(expected));
                assert_eq!(
                    req,
                    json!({"type":"input","event":{"kind":"key","key":"VolumeDown"}})
                );
                "received"
            },
        ),
    );
    let origin = serve_test(peer).await?;
    let base = serve_test(router(controller.clone(), "dist".into())).await?;
    let post = |suffix: &str| {
        controller
            .client
            .post(format!("{base}/api/{suffix}"))
            .bearer_auth(&controller.cfg.token)
    };
    let connection = json!({"url":origin,"token":agent.cfg.token});
    let info = post("registry/test")
        .json(&connection)
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    assert_eq!(info["host"]["agent_id"], json!(agent_id));
    let mut args = json!({"connection":connection,"agent_id":Uuid::new_v4(),"name":"Dual boot","kind":"laptop"});
    assert_eq!(post("registry").json(&args).send().await?.status(), 422);
    args["agent_id"] = json!(agent_id);
    let device = post("registry")
        .json(&args)
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    assert!(!device.to_string().contains(&agent.cfg.token));
    assert_eq!(device["status"], "online");
    assert_eq!(post("registry").json(&args).send().await?.status(), 422);
    let id = device["id"].as_str().unwrap();
    let cmd = json!({"type":"input","event":{"kind":"key","key":"VolumeDown"}});
    let res = post(&format!("devices/{id}"))
        .json(&cmd)
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(res.text().await?, "received");
    let res = post(&format!("registry/{id}/check"))
        .send()
        .await?
        .error_for_status()?
        .json::<Value>()
        .await?;
    assert_eq!(res["status"], "online");
    Ok(())
}

fn settings(name: &str) -> Settings {
    Settings {
        name: name.into(),
        kind: Kind::Laptop,
        wake: None,
    }
}
fn sample(app: &App) -> Sample {
    Sample {
        host: app.host(),
        latency_ms: 17,
    }
}
fn conn(app: &App) -> Arc<Connection> {
    Arc::new(Connection {
        url: "https://test.example.ts.net".into(),
        token: app.cfg.token.clone(),
    })
}

#[tokio::test]
async fn registry_persists_identity_and_encrypted_credentials_without_restoring_live_state()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let peer = node(tmp.path(), "peer")?;
    let ctl = node(tmp.path(), "controller")?;
    let local_id = ctl.registry.agent_id;
    let host = ctl.host();
    let link = conn(&peer);
    let report = sample(&peer);
    let device = ctl
        .registry
        .call(move |s| {
            let d = s.register(None, settings("Laptop"), link, report, false)?;
            s.edit(&d.id, settings("Renamed"), &host)
        })
        .await?;
    drop(ctl);
    let bytes = std::fs::read(tmp.path().join("controller.sqlite3"))?;
    assert!(
        !bytes
            .windows(peer.cfg.token.len())
            .any(|b| b == peer.cfg.token.as_bytes())
    );
    let ctl = node(tmp.path(), "controller")?;
    assert_eq!(local_id, ctl.registry.agent_id);
    ctl.registry
        .call(move |s| {
            let restored = s.devices().pop().unwrap();
            assert_eq!(restored.settings.name, "Renamed");
            assert_eq!(restored.id, device.id);
            assert_eq!(restored.last_seen, device.last_seen);
            assert_eq!(restored.status, Status::Unknown);
            assert!(s.route(&device.id).is_err());
            let (id, connection) = s.probes(None)?.pop().unwrap();
            assert_eq!(id, peer.registry.agent_id);
            assert_eq!(connection.token, peer.cfg.token);
            s.remove(&device.id, None)?;
            Ok(())
        })
        .await?;
    drop(ctl);
    let ctl = node(tmp.path(), "controller")?;
    assert!(ctl.registry.call(|s| s.probes(None)).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn conflicts_fail_closed_and_stale_checks_cannot_restore_a_removed_or_replaced_agent()
-> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ctl = node(tmp.path(), "controller")?;
    let a = node(tmp.path(), "a")?;
    let b = node(tmp.path(), "b")?;
    ctl.registry
        .call(move |s| {
            let first = s.register(None, settings("Legion"), conn(&a), sample(&a), false)?;
            let id = first.id;
            let both = s.register(
                Some(id.clone()),
                settings("Unused"),
                conn(&b),
                sample(&b),
                false,
            )?;
            assert_eq!(both.status, Status::Conflict);
            assert!(both.host.is_none() && s.route(&id).is_err());
            let old = s.probes(None)?.pop().unwrap();
            s.observe(
                old.clone(),
                Instant::now(),
                Err(Failure::offline("No response")),
            )?;
            assert_eq!(s.route(&id)?.1.agent_id, a.registry.agent_id);
            s.register(
                Some(id.clone()),
                settings("Unused"),
                conn(&b),
                sample(&b),
                true,
            )?;
            assert!(
                s.observe(old, Instant::now(), Err(Failure::offline("stale")))?
                    .is_none()
            );
            assert!(s.route(&id).is_err());
            let replaced = s.probes(None)?.pop().unwrap();
            s.observe(
                replaced.clone(),
                Instant::now(),
                Err(Failure(Status::Conflict, "Identity mismatch")),
            )?;
            assert!(s.route(&id).is_err());
            s.remove(&id, Some(b.registry.agent_id))?;
            assert!(
                s.observe(replaced, Instant::now(), Ok(sample(&b)))?
                    .is_none()
            );
            assert_eq!(s.route(&id)?.1.agent_id, a.registry.agent_id);
            assert!(s.remove(&id, Some(a.registry.agent_id)).is_err());
            Ok(())
        })
        .await
}

#[tokio::test]
async fn relay_requires_explicit_broadcast_and_offline_target() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ctl = node(tmp.path(), "controller")?;
    let peer = node(tmp.path(), "peer")?;
    let broadcast = "192.168.1.255".parse()?;
    let mac = "00:11:22:33:44:55".to_string();
    let mut local = ctl.host();
    let disabled = agent::run(
        &ctl.cfg,
        None,
        Request::Relay {
            mac: mac.clone(),
            broadcast,
        },
    )
    .await;
    assert!(disabled.is_err());
    ctl.registry
        .call(move |s| {
            let d = s.register(None, settings("PC"), conn(&peer), sample(&peer), false)?;
            let mut config = d.settings;
            config.wake = Some(Wake {
                mac,
                relay: "local".into(),
                broadcast,
            });
            assert!(s.edit(&d.id, config.clone(), &local).is_err());
            local.capabilities.wake_broadcasts.push(broadcast);
            s.edit(&d.id, config, &local)?;
            assert!(s.wake(&d.id).is_err());
            let probe = s.probes(None)?.pop().unwrap();
            for _ in 0..2 {
                s.observe(
                    probe.clone(),
                    Instant::now(),
                    Err(Failure::offline("no response")),
                )?;
                assert!(s.route(&d.id).is_err());
            }
            assert_eq!(s.wake(&d.id)?.broadcast, broadcast);
            Ok(())
        })
        .await
}

#[test]
fn validates_addresses_before_sending_credentials() {
    let check = |url: &str| {
        let mut connection = Connection {
            url: url.into(),
            token: "A".repeat(64),
        };
        connection.validate("local")
    };
    for url in [
        "file:///etc/passwd",
        "http://192.168.1.2",
        "https://169.254.169.254",
        "https://user:secret@agent",
        "https://agent/?token=secret",
        "https://agent/api",
        "https://8.8.8.8",
    ] {
        assert!(check(url).is_err());
    }
    for url in [
        "https://agent.example.ts.net:7810",
        "http://127.0.0.1:7810",
        "https://100.65.2.1",
        "https://[fd7a:115c:a1e0::1]",
    ] {
        assert!(check(url).is_ok());
    }
}

#[tokio::test]
async fn diagnostics_distinguish_bad_tokens_old_protocol_and_identity_changes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let agent = node(tmp.path(), "peer")?;
    let url = serve_test(router(agent.clone(), "dist".into())).await?;
    let mut connection = Connection {
        url,
        token: "bad".repeat(20),
    };
    let probe = connection.probe(&agent.client, None).await;
    assert!(matches!(probe, Err(Failure(Status::Unauthorized, _))));
    connection.token = agent.cfg.token.clone();
    let probe = connection.probe(&agent.client, Some(Uuid::new_v4())).await;
    assert!(matches!(probe, Err(Failure(Status::Conflict, _))));
    connection.url = serve_test(Router::new().route(
        "/api/agent",
        get(|| async { Json(json!({"environment":"legacy"})) }),
    ))
    .await?;
    let probe = connection.probe(&agent.client, None).await;
    assert!(matches!(probe, Err(Failure(Status::Incompatible, _))));
    Ok(())
}

#[test]
fn legacy_config_fails_without_modifying_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("agent.toml");
    let old = "[[devices]]\nid='legion'\n";
    std::fs::write(&path, old)?;
    let error = Config::load(&path).err().unwrap();
    assert!(error.to_string().contains("[[devices]]"));
    assert_eq!(std::fs::read_to_string(path)?, old);
    Ok(())
}
