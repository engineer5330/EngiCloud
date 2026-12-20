use super::*;
use crate::{digest, secret, tests::call};
use axum::{body::Body, http::Request};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tower::ServiceExt;

async fn setup() -> (tempfile::TempDir, App, String) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let session = secret();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&session))
        .bind(now() + DAY)
        .execute(&app.db)
        .await
        .unwrap();
    (dir, app, session)
}
fn config(input: Value) -> Config {
    let mut cfg: Config = serde_json::from_value(input).unwrap();
    cfg.validate().unwrap();
    cfg
}
async fn create(app: &App, key: &str, cfg: &Config) -> String {
    call(app, "POST", "monitors", key, json!(cfg), 200).await["id"]
        .as_str()
        .unwrap()
        .into()
}
async fn store(app: &App, id: &str, ob: Observation) {
    let (revision, due) = sqlx::query_as("SELECT revision,due FROM monitors WHERE id=?")
        .bind(id)
        .fetch_one(&app.db)
        .await
        .unwrap();
    state::record(app, id, state::Trigger::Due(revision, due), ob)
        .await
        .unwrap();
}

#[tokio::test]
async fn owner_only_validation_pagination_revision_and_stale_results() {
    let (_dir, app, key) = setup().await;
    for (method, path) in [
        ("GET", "monitors"),
        ("POST", "monitors"),
        ("GET", "monitors/capabilities"),
        ("GET", "monitors/x"),
        ("PUT", "monitors/x"),
        ("DELETE", "monitors/x"),
        ("POST", "monitors/x/check"),
        ("GET", "monitors/x/certificate"),
        ("GET", "monitors/x/availability"),
        ("GET", "monitors/x/history"),
        ("PUT", "monitors/x/secret"),
        ("DELETE", "monitors/x/secret"),
    ] {
        call(&app, method, path, "", Value::Null, 401).await;
    }
    for url in [
        "https://127.0.0.1",
        "https://2130706433/",
        "https://[::ffff:127.0.0.1]/",
        "https://localhost/",
        "https://169.254.169.254/latest",
        "https://user:password@example.invalid/",
        "https://example.invalid/?a=b",
        "http://example.invalid",
        "file:///etc/passwd",
    ] {
        call(
            &app,
            "POST",
            "monitors",
            &key,
            json!({"name":"private","type":"https","address":url}),
            400,
        )
        .await;
    }
    for data in [
        json!({"type":"tcp","address":"example.invalid"}),
        json!({"type":"tcp","address":"127.0.0.1","port":22}),
        json!({"type":"dns","address":"*.example.invalid"}),
        json!({"type":"heartbeat","interval":1}),
        json!({"type":"heartbeat","serverId":"missing"}),
        json!({"type":"heartbeat","ruleId":"missing"}),
    ] {
        let mut data = data;
        data["name"] = json!("invalid");
        call(&app, "POST", "monitors", &key, data, 400).await;
    }
    let mut cfg = config(
        json!({"name":"Resource","type":"https","address":"https://site.invalid/","tags":["web"]}),
    );
    let id = create(&app, &key, &cfg).await;
    let path = format!("monitors/{id}");
    let original = call(&app, "GET", &path, &key, Value::Null, 200).await;
    assert_eq!(original["status"], "unknown");
    assert!(original["availability"]["percent"].is_null());
    let check = format!("{path}/check");
    call(&app, "POST", &check, &key, Value::Null, 202).await;
    call(&app, "POST", &check, &key, Value::Null, 429).await;
    let rule=call(&app, "POST", "notifications/rules", &key, json!({"name":"monitor","channels":["mail"],"start":"00:00","end":"00:00","timezone":"UTC"}),200).await;
    cfg.rule_id = Some(rule["id"].as_str().unwrap().into());
    let rule_path = format!("notifications/rules/{}", cfg.rule_id.as_ref().unwrap());
    call(&app, "PUT", &path, &key, json!(cfg), 200).await;
    call(&app, "DELETE", &rule_path, &key, Value::Null, 409).await;
    let event=sqlx::query("INSERT INTO events(monitor,source,type,severity,started) VALUES(?,'monitor','http','critical',?)").bind(&id).bind(now()).execute(&app.db).await.unwrap().last_insert_rowid();
    cfg.rule_id = None;
    cfg.enabled = false;
    call(&app, "PUT", &path, &key, json!(cfg), 200).await;
    call(&app, "DELETE", &rule_path, &key, Value::Null, 204).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM notices WHERE event=? AND (NOT routed OR phase='resolved')"
        )
        .bind(event)
        .fetch_one(&app.db)
        .await
        .unwrap(),
        0
    );
    call(&app, "POST", &check, &key, Value::Null, 400).await;
    state::record(
        &app,
        &id,
        state::Trigger::Due(1, original["nextCheck"].as_i64().unwrap()),
        Observation::default(),
    )
    .await
    .unwrap();
    let result = call(
        &app,
        "GET",
        "monitors?type=https&status=paused&tag=web&limit=1",
        &key,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(result[0]["id"], id);
    assert!(result[0]["lastCheck"].is_null());
    assert!(result[0]["nextCheck"].is_null());
    call(
        &app,
        "GET",
        &format!("{path}/history?range=bad"),
        &key,
        Value::Null,
        400,
    )
    .await;
    call(&app, "DELETE", &path, &key, Value::Null, 204).await;
    call(&app, "GET", &path, &key, Value::Null, 404).await;
}

async fn reply(cfg: &Config, response: &str) -> Observation {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bytes = response.as_bytes().to_vec();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        let n = stream.read(&mut request).await.unwrap();
        assert!(n > 0);
        if bytes.is_empty() {
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        let _ = stream.write_all(&bytes).await;
    });
    let mut result = Observation::default();
    let client = probe::connect(&[addr]).await.unwrap();
    let url = cfg.address.parse().unwrap();
    result.error = tokio::time::timeout(
        Duration::from_millis(500),
        probe::http(client, &url, cfg, &mut result, 0),
    )
    .await
    .unwrap_or(Err("timeout"))
    .err();
    server.abort();
    result.response = Some(if result.error == Some("timeout") {
        500
    } else {
        40
    });
    result
}
const OK: &str = "HTTP/1.1 200 OK\r\nContent-Length: 18\r\n\r\n{\"data\":[\"ready\"]}";
const BAD_GATEWAY: &str = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n";

#[tokio::test]
async fn local_http_status_timeout_history_and_recovery() {
    let (_dir, app, key) = setup().await;
    let cfg = config(
        json!({"name":"API","type":"http","address":"http://api.invalid/health",
        "jsonField":"data.0","jsonValue":"ready","text":"ready","codes":[200,201]}),
    );
    let id = create(&app, &key, &cfg).await;
    for (wire, error) in [
        (OK, None),
        (BAD_GATEWAY, Some("http5xx")),
        (OK, None),
        ("", Some("timeout")),
        (OK, None),
    ] {
        let result = reply(&cfg, wire).await;
        assert_eq!(result.error, error);
        store(&app, &id, result).await;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM events WHERE ended IS NULL")
            .fetch_one(&app.db)
            .await
            .unwrap();
        assert_eq!(count, i64::from(error.is_some()));
    }
    let events: Vec<String> = sqlx::query_scalar("SELECT type FROM events ORDER BY id")
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert_eq!(events, ["http", "monitorDown"]);
    let history = call(
        &app,
        "GET",
        &format!("monitors/{id}/history?range=1h&limit=2&page=2"),
        &key,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(history["total"], 5);
    assert_eq!(history["items"][1]["code"], 502);
    assert_eq!(history["stats"]["success"], 60.);
    assert_eq!(history["stats"]["p50"], 40);
    assert_eq!(history["stats"]["p95"], 500);
    assert_eq!(history["stats"]["errors"]["timeout"], 1);
    assert_eq!(history["stats"]["codes"]["200"], 3);
    assert!(!history.to_string().contains("ready"));
    let mut redirects = cfg.clone();
    redirects.redirects = 2;
    assert_eq!(
        reply(
            &redirects,
            "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/\r\n\r\n"
        )
        .await
        .error,
        Some("blocked")
    );
    assert_eq!(
        reply(&cfg, &OK.replace("ready", "wrong")).await.error,
        Some("mismatch")
    );
    assert_eq!(
        reply(
            &cfg,
            &format!(
                "HTTP/1.1 200 OK\r\nContent-Length: 262145\r\n\r\n{}",
                "x".repeat(262145)
            )
        )
        .await
        .error,
        Some("unexpected")
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    assert_eq!(probe::connect(&[addr]).await.unwrap_err(), "refused");
}

async fn beat(app: &App, id: &str, token: &str) -> u16 {
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/heartbeats/{id}"))
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    crate::router(app.clone())
        .oneshot(request)
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn heartbeat_hash_scheduler_restart_miss_rotation_and_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let password = secret();
    let code = std::fs::read_to_string(&app.setup).unwrap();
    let login = call(
        &app,
        "POST",
        "login",
        "",
        json!({"email":"owner@example.invalid","password":password,"code":code}),
        200,
    )
    .await;
    let key = login["session"].as_str().unwrap();
    let result = call(
        &app,
        "POST",
        "monitors",
        key,
        json!({"name":"Nightly","type":"heartbeat","interval":60,"grace":5}),
        200,
    )
    .await;
    let id = result["id"].as_str().unwrap();
    let token = result["secret"].as_str().unwrap();
    let stored: String = sqlx::query_scalar("SELECT secret_hash FROM monitors")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(stored, digest(token));
    let before = call(&app, "GET", "monitors", key, Value::Null, 200).await;
    assert!(!before.to_string().contains(token) && !before.to_string().contains(&stored));
    assert_eq!(beat(&app, id, &secret()).await, 401);
    assert_eq!(beat(&app, id, token).await, 204);
    assert_eq!(beat(&app, id, token).await, 429);
    sqlx::query("UPDATE monitors SET due=0,last_success=last_success-65000")
        .execute(&app.db)
        .await
        .unwrap();
    app.db.close().await;
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let mut updates = app.updates.subscribe();
    let scheduler = tokio::spawn(run(app.clone()));
    let msg = tokio::time::timeout(Duration::from_secs(5), updates.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(msg, format!("monitors:{id}"));
    scheduler.abort();
    assert_eq!(
        call(&app, "GET", "monitors", key, Value::Null, 200).await[0]["status"],
        "down"
    );
    let path = format!("monitors/{id}/secret");
    call(
        &app,
        "PUT",
        &path,
        key,
        json!({"currentPassword":"wrong"}),
        403,
    )
    .await;
    *app.login.lock().await = 0;
    let issued = call(
        &app,
        "PUT",
        &path,
        key,
        json!({"currentPassword":password}),
        200,
    )
    .await;
    let new = issued["secret"].as_str().unwrap();
    assert_eq!(beat(&app, id, token).await, 401);
    assert_eq!(beat(&app, id, new).await, 204);
    call(
        &app,
        "DELETE",
        &path,
        key,
        json!({"currentPassword":password}),
        204,
    )
    .await;
    assert_eq!(beat(&app, id, new).await, 401);
    let (kind, closed): (String, bool) =
        sqlx::query_as("SELECT type,ended IS NOT NULL FROM events WHERE monitor=?")
            .bind(id)
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!(kind, "heartbeat");
    assert!(closed);
}

#[tokio::test]
async fn local_dns_resolution_changes_and_nxdomain() {
    use hickory_resolver::{
        config::{NameServerConfig, Protocol, ResolverConfig, ResolverOpts},
        proto::{
            op::{Message, MessageType, ResponseCode},
            rr::{rdata::A, RData, Record},
        },
        TokioAsyncResolver,
    };
    let (_dir, app, key) = setup().await;
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut settings = ResolverConfig::new();
    settings.add_name_server(NameServerConfig::new(
        udp.local_addr().unwrap(),
        Protocol::Udp,
    ));
    let server = tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        for address in [Some(1), Some(2), None] {
            let (n, peer) = udp.recv_from(&mut buf).await.unwrap();
            let query = Message::from_vec(&buf[..n]).unwrap();
            let mut result = Message::new();
            result
                .set_id(query.id())
                .set_message_type(MessageType::Response)
                .set_recursion_available(true)
                .set_authoritative(true)
                .add_query(query.queries()[0].clone());
            if let Some(last) = address {
                result.add_answer(Record::from_rdata(
                    query.queries()[0].name().clone(),
                    0,
                    RData::A(A::new(1, 1, 1, last)),
                ));
            } else {
                result.set_response_code(ResponseCode::NXDomain);
            }
            udp.send_to(&result.to_vec().unwrap(), peer).await.unwrap();
        }
    });
    let cfg = config(
        json!({"name":"DNS","type":"dns","address":"dns.example.org","expected":["1.1.1.1"]}),
    );
    let id = create(&app, &key, &cfg).await;
    for error in [None, Some("mismatch"), Some("dns")] {
        let mut ob = Observation::default();
        let resolver = TokioAsyncResolver::tokio(settings.clone(), ResolverOpts::default());
        ob.error =
            tokio::time::timeout(Duration::from_secs(2), probe::dns(&cfg, &mut ob, &resolver))
                .await
                .unwrap()
                .err();
        assert_eq!(ob.error, error);
        store(&app, &id, ob).await;
    }
    server.await.unwrap();
    let result = call(
        &app,
        "GET",
        &format!("monitors/{id}/history"),
        &key,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(result["items"][1]["changed"], true);
    assert_eq!(result["items"][1]["records"], json!(["1.1.1.2"]));
}

async fn local_tls(
    cfg: &Config,
    before: i32,
    after: i32,
    host: &str,
    trusted: bool,
) -> Observation {
    use rcgen::{date_time_ymd, BasicConstraints, CertificateParams, IsCa, KeyPair};
    use rustls::{pki_types::PrivatePkcs8KeyDer, RootCertStore, ServerConfig};
    use tokio_rustls::TlsAcceptor;
    let mut params = CertificateParams::new(vec![]).unwrap();
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let ca_key = KeyPair::generate().unwrap();
    let ca = params.self_signed(&ca_key).unwrap();
    let mut leaf = CertificateParams::new(vec!["monitor.invalid".into()]).unwrap();
    leaf.not_before = date_time_ymd(before, 1, 1);
    leaf.not_after = date_time_ymd(after, 1, 1);
    let key = KeyPair::generate().unwrap();
    let cert = leaf.signed_by(&key, &ca, &ca_key).unwrap();
    let server = ServerConfig::builder_with_provider(certificate::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (client, _) = listener.accept().await.unwrap();
        let _ = TlsAcceptor::from(std::sync::Arc::new(server))
            .accept(client)
            .await;
    });
    let mut roots = RootCertStore::empty();
    if trusted {
        roots.add(ca.der().clone()).unwrap();
    } else {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    }
    let mut result = Observation::default();
    let client = probe::connect(&[addr]).await.unwrap();
    result.error = certificate::handshake(client, host, cfg, &mut result, roots)
        .await
        .err();
    task.await.unwrap();
    result
}

#[tokio::test]
async fn strict_tls_rejects_expired_future_mismatch_and_untrusted_then_recovers() {
    let (_dir, app, key) = setup().await;
    let cfg = config(json!({"name":"TLS","type":"tls","address":"monitor.invalid"}));
    let id = create(&app, &key, &cfg).await;
    for (before, after, host, trust, error) in [
        (2000, 2001, "monitor.invalid", true, Some("expired")),
        (2080, 2100, "monitor.invalid", true, Some("notYetValid")),
        (2000, 2100, "other.invalid", true, Some("hostnameMismatch")),
        (2000, 2100, "monitor.invalid", false, Some("untrusted")),
        (2000, 2100, "monitor.invalid", true, None),
    ] {
        let result = local_tls(&cfg, before, after, host, trust).await;
        assert_eq!(result.error, error);
        let info = result.certificate.as_ref().unwrap();
        assert_eq!(info.status, error.unwrap_or("valid"));
        assert_eq!(info.trusted, Some(error.is_none()));
        assert!(info.valid_until.is_some());
        store(&app, &id, result).await;
    }
    let cert = call(
        &app,
        "GET",
        &format!("monitors/{id}/certificate"),
        &key,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(cert["names"], json!(["monitor.invalid"]));
    assert_eq!(cert["tls"], "TLS 1.3");
    let (total, closed): (i64, i64) =
        sqlx::query_as("SELECT count(*),count(ended) FROM events WHERE type='tls'")
            .fetch_one(&app.db)
            .await
            .unwrap();
    assert_eq!((total, closed), (1, 1));
}

#[tokio::test]
async fn certificate_thresholds_are_deduplicated_and_renewal_closes_warning() {
    let (_dir, app, key) = setup().await;
    let cfg = config(json!({"name":"TLS","type":"tls","address":"monitor.invalid"}));
    let id = create(&app, &key, &cfg).await;
    let mut ob = local_tls(&cfg, 2000, 2100, "monitor.invalid", true).await;
    let mut cert = ob.certificate.take().unwrap();
    for days in [29, 29, 13, 6, 2, 1, 1, 70] {
        cert.days = Some(days);
        cert.valid_until = Some(cert.checked_at + days * DAY);
        cert.status = if days <= 30 { "expiring" } else { "valid" }.into();
        let copy = serde_json::from_value(json!(cert)).unwrap();
        store(
            &app,
            &id,
            Observation {
                certificate: Some(copy),
                ..Default::default()
            },
        )
        .await;
    }
    let phases: Vec<String> = sqlx::query_scalar("SELECT phase FROM notices ORDER BY id")
        .fetch_all(&app.db)
        .await
        .unwrap();
    assert_eq!(
        phases,
        [
            "opened",
            "threshold:14",
            "threshold:7",
            "escalated",
            "threshold:1",
            "resolved"
        ]
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM timeline WHERE kind='renewed'")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn downtime_uses_intervals_omits_gaps_and_ignores_history_page_size() {
    let (_dir, app, key) = setup().await;
    let cfg = config(json!({"name":"Clock","type":"tcp","address":"test.invalid","port":80}));
    let id = create(&app, &key, &cfg).await;
    let start = now() - 3000000;
    let mut db = app.db.acquire().await.unwrap();
    for (begin, end, state, maintenance, exclude) in [
        (0, 1000, "up", false, false),
        (1000, 2000, "up", false, false),
        (2000, 4500, "down", false, false),
        (4000, 5000, "down", true, true),
        (7000, 8000, "down", true, false),
        (8000, 9000, "slow", false, false),
    ] {
        history::span(
            &mut db,
            &id,
            start + begin,
            start + end,
            state,
            maintenance,
            exclude,
        )
        .await
        .unwrap();
    }
    drop(db);
    assert_eq!(
        summary(&app.db, start, start + 10000).await.unwrap(),
        (6000, 3000)
    );
    assert_eq!(
        summary(&app.db, start + 1800, start + 4100).await.unwrap(),
        (2200, 2000)
    );
    let response = call(
        &app,
        "GET",
        &format!("monitors/{id}/availability?range=1h&bins=48"),
        &key,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(response["percent"], 50.);
    assert_eq!(response["observedMs"], 6000);
    assert_eq!(response["downMs"], 3000);
    assert_eq!(response["bins"][0]["percent"], Value::Null);
}

#[tokio::test]
async fn overlapping_maintenance_failure_hysteresis_and_pruning() {
    let (_dir, app, key) = setup().await;
    let mut cfg = config(
        json!({"name":"Clock","type":"tcp","address":"test.invalid","port":80,"failures":2,"successes":2,"maintenance":true}),
    );
    let id = create(&app, &key, &cfg).await;
    let path = format!("monitors/{id}");
    let failure = || Observation {
        error: Some("refused"),
        ..Default::default()
    };
    store(&app, &id, failure()).await;
    let window=call(&app,"POST","maintenance",&key,json!({"name":"patch","description":"","start":now()-3000,"end":now()+60000,
        "timezone":"UTC","repeat":"once","servers":[],"services":[],"tags":[],"monitors":[id],"exclude":false,"suppress":true}),200).await;
    cfg.maintenance = false;
    call(&app, "PUT", &path, &key, json!(cfg), 200).await;
    store(&app, &id, failure()).await;
    let current = call(&app, "GET", &path, &key, Value::Null, 200).await;
    assert_eq!(current["status"], "maintenance");
    assert_eq!(current["incident"], false);
    call(
        &app,
        "DELETE",
        &format!("maintenance/{}", window["id"].as_str().unwrap()),
        &key,
        Value::Null,
        204,
    )
    .await;
    store(&app, &id, failure()).await;
    store(&app, &id, Observation::default()).await;
    assert_eq!(
        call(&app, "GET", &path, &key, Value::Null, 200).await["incident"],
        true
    );
    store(&app, &id, Observation::default()).await;
    assert_eq!(
        call(&app, "GET", &path, &key, Value::Null, 200).await["incident"],
        false
    );
    prune(&app.db, now() + 31 * DAY).await.unwrap();
    let result = call(
        &app,
        "GET",
        &format!("{path}/history?range=90d"),
        &key,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(result["total"], 0);
    assert_eq!(result["stats"]["success"], 40.);
    prune(&app.db, now() + 366 * DAY).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM monitor_hours")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM monitors")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn tcp_listener_refusal_and_recovery() {
    let (_dir, app, key) = setup().await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer = listener.local_addr().unwrap();
    let cfg = config(
        json!({"name":"TCP test","type":"tcp","address":"example.invalid","port":peer.port()}),
    );
    let id = create(&app, &key, &cfg).await;
    // Exercise the connector with a fixed loopback peer, never the external resolver.
    drop(listener);
    let error = probe::connect(&[peer]).await.unwrap_err();
    assert_eq!(error, "refused");
    store(
        &app,
        &id,
        Observation {
            error: Some(error),
            ..Default::default()
        },
    )
    .await;
    let server = TcpListener::bind(peer).await.unwrap();
    let client = probe::connect(&[peer]).await.unwrap();
    let (_conn, _) = server.accept().await.unwrap();
    drop(client);
    store(
        &app,
        &id,
        Observation {
            response: Some(1),
            ..Default::default()
        },
    )
    .await;
    let phases:Vec<String>=sqlx::query_scalar("SELECT n.phase FROM notices n JOIN events e ON e.id=n.event WHERE e.monitor=? AND e.type='tcp' ORDER BY n.id")
        .bind(id).fetch_all(&app.db).await.unwrap();
    assert_eq!(phases, ["opened", "resolved"]);
}
