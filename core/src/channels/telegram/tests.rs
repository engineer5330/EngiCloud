use super::*;
use crate::tests::call;
use std::{collections::VecDeque, sync::Mutex as StdMutex};

// Only the test transport accepts a loopback address. The production URL
// cannot be redirected through a proxy, an environment setting or a fixture.
#[derive(Default)]
struct Trace {
    updates: Vec<Value>,
    requests: Vec<(String, Value)>,
    failures: VecDeque<(u16, Value)>,
    last_id: i64,
}
type Shared = Arc<StdMutex<Trace>>;
struct Simulator {
    api: BotApi<'static>,
    trace: Shared,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Simulator {
    fn drop(&mut self) {
        self.task.abort();
    }
}
async fn handle(
    State(trace): State<Shared>,
    Path(method): Path<String>,
    Json(payload): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut trace = trace.lock().unwrap();
    trace.requests.push((method.clone(), payload));
    if let Some((status, result)) = trace.failures.pop_front() {
        return (StatusCode::from_u16(status).unwrap(), Json(result));
    }
    let result = match method.as_str() {
        "getMe" => json!({"is_bot":true,"first_name":"Test","username":"LocalBot"}),
        "sendMessage" => {
            trace.last_id += 1;
            json!({"message_id":trace.last_id})
        }
        "getUpdates" => json!(std::mem::take(&mut trace.updates)),
        "answerCallbackQuery" | "editMessageText" | "editMessageReplyMarkup" => Value::Bool(true),
        other => panic!("unexpected Telegram method {other}"),
    };
    (StatusCode::OK, Json(json!({"ok":true,"result":result})))
}
impl Simulator {
    async fn listen() -> Self {
        let trace = Shared::default();
        let app = Router::new()
            .route("/{method}", post(handle))
            .with_state(trace.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let api = BotApi {
            token: "",
            local: Some(listener.local_addr().unwrap()),
        };
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self { trace, api, task }
    }
    async fn run(&self, app: &App, updates: Vec<Value>) {
        self.trace.lock().unwrap().updates = updates;
        Bot::active(app)
            .await
            .unwrap()
            .unwrap()
            .cycle(app, &self.api)
            .await
            .unwrap();
    }
    fn requests(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.trace.lock().unwrap().requests)
    }
}
async fn setup() -> (tempfile::TempDir, App, Simulator) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::open(dir.path().into(), secret()).await.unwrap();
    let creds = json!({"secret":secret(),"url":""});
    let sealed = app.vault.seal("bot", &creds.to_string()).unwrap();
    let config = json!({"kind":"telegram","name":"Chat","locale":"en","enabled":true,"retries":3,"timeoutMs":5000});
    sqlx::query("INSERT INTO channels(id,config,sealed,bot) VALUES ('bot',?,?,'Test @LocalBot')")
        .bind(config.to_string())
        .bind(sealed)
        .execute(&app.db)
        .await
        .unwrap();
    (dir, app, Simulator::listen().await)
}
async fn allow(app: &App) {
    sqlx::query(
        "INSERT INTO recipients(id,channel,chat,actor,name,approved,locale,expires)
        VALUES('member','bot',-43,7,'Test',1,'ru',0)",
    )
    .execute(&app.db)
    .await
    .unwrap();
}
fn message(n: i64, chat: i64, actor: i64, text: &str) -> Value {
    json!({"update_id":n,"message":{"text":text,"chat":{"id":chat,"type":if chat<0{"group"}else{"private"},"title":"Group"},
        "from":{"id":actor,"is_bot":false,"first_name":"Owner"}}})
}
fn callback(n: i64, actor: i64, data: &str, message: i64) -> Value {
    json!({"update_id":n,"callback_query":{"id":format!("click{n}"),"data":data,"from":{"id":actor,"is_bot":false},
        "message":{"message_id":message,"from":{"is_bot":true,"username":"LocalBot"},"chat":{"type":"group","id":-43}}}})
}

#[tokio::test]
async fn token_shape_identity_provider_errors_and_retry_after() {
    let token = format!("123456:{}", secret());
    assert!(valid_token(&token));
    for invalid in [
        format!("{token}?secret"),
        format!("{token}/getMe"),
        secret(),
        format!("@{token}"),
    ] {
        assert!(!valid_token(&invalid));
    }
    let sim = Simulator::listen().await;
    assert_eq!(
        identity(&sim.api.call("getMe", &json!({})).await.unwrap()).unwrap(),
        "Test @LocalBot"
    );
    for (status, code, permanent) in [
        (429, "rateLimit", false),
        (500, "http5xx", false),
        (403, "blocked", true),
        (401, "token", true),
        (409, "pollConflict", false),
    ] {
        sim.trace.lock().unwrap().failures.push_back((status,json!({"ok":false,"error_code":status,"parameters":{"retry_after":27},"description":token})));
        let err = sim.api.call("sendMessage", &json!({})).await.unwrap_err();
        assert_eq!(err.code, code);
        assert_eq!(err.permanent, permanent);
        if status == 429 {
            assert_eq!(err.retry_after, 27000);
        }
        assert!(!format!("{err:?}").contains(&token));
    }
}

#[tokio::test]
async fn one_time_code_requires_owner_and_binds_exact_chat_and_actor() {
    let (_dir, app, sim) = setup().await;
    let password = secret();
    let login = call(
        &app,
        "POST",
        "login",
        "",
        json!({"email":"owner@example.invalid","password":password,
        "code":std::fs::read_to_string(&app.setup).unwrap()}),
        200,
    )
    .await;
    let key = login["session"].as_str().unwrap();
    let route = "notifications/channels/bot/code";
    call(
        &app,
        "POST",
        route,
        "",
        json!({"currentPassword":password}),
        401,
    )
    .await;
    let issued = call(
        &app,
        "POST",
        route,
        key,
        json!({"currentPassword":password}),
        200,
    )
    .await;
    assert!(issued["expiresAt"].as_i64().unwrap() <= now() + 600000);
    let code = issued["code"].as_str().unwrap();
    let stored: String = sqlx::query_scalar("SELECT digest FROM pair_codes")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_eq!(stored, digest(code));
    assert_ne!(stored, code);
    let start = format!("/start@LocalBot {code}");
    sim.run(
        &app,
        vec![
            message(1, -43, 7, &start),
            message(2, 8, 8, code),
            message(3, -43, 7, "/status"),
        ],
    )
    .await;
    let sent = sim.requests();
    assert_eq!(sent.len(), 3);
    assert!(sent[1].1["text"].as_str().unwrap().contains("Awaiting"));
    assert!(!json!(sent).to_string().contains(code));
    assert!(!json!(sent).to_string().contains("Reporting servers"));
    let channels = call(&app, "GET", "notifications/channels", key, Value::Null, 200).await;
    let people = channels[0]["recipients"].as_array().unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0]["approved"], false);
    let id = people[0]["id"].as_str().unwrap();
    let path = format!("notifications/channels/bot/recipients/{id}");
    let mut approval = json!({"currentPassword":"wrong","locale":"ru","approved":true,"events":[],"severities":[],"mutedUntil":0});
    call(&app, "PUT", &path, key, approval.clone(), 403).await;
    *app.login.lock().await = 0;
    approval["currentPassword"] = json!(password);
    call(&app, "PUT", &path, key, approval.clone(), 204).await;
    sim.run(
        &app,
        vec![
            message(4, -43, 8, "/status"),
            message(5, -43, 7, "/status@OtherBot"),
            message(6, -43, 7, "/status"),
        ],
    )
    .await;
    let replies = sim.requests();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0].1["offset"], 4);
    assert!(replies[1].1["text"].as_str().unwrap().contains("Серверы"));
    // Repeat of a previously handled update must not send twice.
    sim.run(&app, vec![message(6, -43, 7, "/status")]).await;
    assert_eq!(sim.requests().len(), 1);
    approval["approved"] = json!(false);
    call(&app, "PUT", &path, key, approval, 204).await;
    sim.run(
        &app,
        vec![message(7, -43, 7, "/status"), callback(8, 7, "servers", 1)],
    )
    .await;
    let revoked = sim.requests();
    assert_eq!(revoked.len(), 2);
    assert_eq!(revoked[1].0, "answerCallbackQuery");
    assert_eq!(
        delivery::authorized(&app, id).await.unwrap_err().code,
        "revoked"
    );
}

#[tokio::test]
async fn expired_request_does_not_transfer_to_new_actor_or_revision() {
    let (_dir, app, sim) = setup().await;
    let pin = secret()[..20].to_owned();
    let invite =
        || sqlx::query("INSERT OR REPLACE INTO pair_codes VALUES(?,'bot',?)").bind(digest(&pin));
    invite().bind(now() - 1).execute(&app.db).await.unwrap();
    let start = format!("/start {pin}");
    sim.run(&app, vec![message(1, -43, 7, &start)]).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM recipients")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        0
    );
    invite()
        .bind(now() + 600000)
        .execute(&app.db)
        .await
        .unwrap();
    sim.run(&app, vec![message(2, -43, 7, &start)]).await;
    let first: String = sqlx::query_scalar("SELECT id FROM recipients")
        .fetch_one(&app.db)
        .await
        .unwrap();
    sqlx::query("UPDATE recipients SET expires=0")
        .execute(&app.db)
        .await
        .unwrap();
    invite()
        .bind(now() + 600000)
        .execute(&app.db)
        .await
        .unwrap();
    sim.run(&app, vec![message(3, -43, 8, &start)]).await;
    let (next, actor): (String, i64) = sqlx::query_as("SELECT id,actor FROM recipients")
        .fetch_one(&app.db)
        .await
        .unwrap();
    assert_ne!(first, next);
    assert_eq!(actor, 8);
    let stale = Bot::active(&app).await.unwrap().unwrap();
    sqlx::query("UPDATE channels SET revision=revision+1")
        .execute(&app.db)
        .await
        .unwrap();
    sim.requests();
    sim.trace.lock().unwrap().updates = vec![message(4, 77, 77, "/status")];
    stale.cycle(&app, &sim.api).await.unwrap();
    assert_eq!(sim.requests().len(), 1);
}

fn notification<'a>(payload: &'a Value, phase: &'a str) -> Message<'a> {
    Message {
        delivery: "mock",
        recipient: "member",
        payload,
        text: "EngiCloud · CPU",
        locale: "en",
        phase,
    }
}

#[tokio::test]
async fn inline_buttons_require_valid_actor_message_and_event_and_recovery_is_separate() {
    let (_dir, app, sim) = setup().await;
    allow(&app).await;
    let id = sqlx::query("INSERT INTO events(type,severity,started) VALUES ('cpu','critical',?)")
        .bind(now())
        .execute(&app.db)
        .await
        .unwrap()
        .last_insert_rowid();
    let payload = json!({"incidentId":id.to_string(),"eventType":"cpu","serverId":"node","metric":"cpu","started":now()});
    for phase in ["opened", "opened", "escalated"] {
        delivery::dispatch(&app, &sim.api, notification(&payload, phase))
            .await
            .unwrap();
    }
    let sent = sim.requests();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].0, "sendMessage");
    assert_eq!(sent[1].0, "editMessageText");
    let action = format!("ack:{id}");
    assert!(sent[0].1.to_string().contains(&action));
    assert_eq!(sent[1].1["message_id"], 1);
    sim.run(
        &app,
        vec![
            callback(1, 8, &action, 1),
            callback(2, 7, &action, 999),
            callback(3, 7, "ack:999", 1),
        ],
    )
    .await;
    let acknowledged =
        || sqlx::query_scalar::<_, bool>("SELECT acknowledged FROM events WHERE id=?").bind(id);
    assert!(!acknowledged().fetch_one(&app.db).await.unwrap());
    sim.requests();
    sim.run(
        &app,
        vec![callback(4, 7, &action, 1), callback(5, 7, &action, 1)],
    )
    .await;
    assert!(acknowledged().fetch_one(&app.db).await.unwrap());
    let ack = sim.requests();
    assert_eq!(ack[3].0, "editMessageReplyMarkup");
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM timeline WHERE kind='acknowledged'")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        1
    );
    let muted = || sqlx::query_scalar::<_, i64>("SELECT muted_until FROM recipients");
    sim.run(&app, vec![callback(6, 8, "muteHour", 1)]).await;
    assert_eq!(muted().fetch_one(&app.db).await.unwrap(), 0);
    sim.run(&app, vec![callback(7, 7, "muteHour", 1)]).await;
    assert!(muted().fetch_one(&app.db).await.unwrap() > now() + 3500000);
    sim.run(&app, vec![message(8, -43, 7, "/unmute")]).await;
    assert_eq!(muted().fetch_one(&app.db).await.unwrap(), 0);
    sim.requests();
    sqlx::query("UPDATE events SET ended=?")
        .bind(now())
        .execute(&app.db)
        .await
        .unwrap();
    delivery::dispatch(&app, &sim.api, notification(&payload, "resolved"))
        .await
        .unwrap();
    let recovery = sim.requests();
    assert_eq!(recovery.len(), 2);
    assert_eq!(recovery[0].0, "editMessageText");
    assert_eq!(recovery[1].0, "sendMessage");
    assert!(recovery[1].1["message_id"].is_null());
    assert!(!recovery[1].1.to_string().contains(&action));
    sqlx::query("DELETE FROM recipients")
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(
        delivery::dispatch(&app, &sim.api, notification(&payload, "reminder"))
            .await
            .unwrap_err()
            .code,
        "revoked"
    );
    assert!(sim.requests().is_empty());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM telegram_messages")
            .fetch_one(&app.db)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn bilingual_views_paginate_and_do_not_expose_addresses_or_credentials() {
    let (_dir, app, sim) = setup().await;
    allow(&app).await;
    let mut report = Report {
        cpu: 17.,
        memory: 46.,
        cores: 2,
        ram: 4.,
        uptime: 7000,
        ip: "192.0.2.13".into(),
        ..Default::default()
    };
    report.system.hostname = "sample.invalid".into();
    report.system.agent = "0.3.1".into();
    let mut creds = Vec::new();
    for i in 0..8 {
        let ticket = nodes::issue(
            &app,
            nodes::Info {
                name: format!("node-{i}"),
                city: "Berlin".into(),
                country: "DE".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let enrolled = call(
            &app,
            "POST",
            "agent/enroll",
            ticket["token"].as_str().unwrap(),
            json!(report),
            200,
        )
        .await;
        // Keep ordering deterministic when two enrollments share a millisecond.
        sqlx::query("UPDATE servers SET since=? WHERE id=?")
            .bind(now() - 60000 + i * 1000)
            .bind(enrolled["id"].as_str())
            .execute(&app.db)
            .await
            .unwrap();
        creds.push(enrolled["key"].as_str().unwrap().to_owned());
    }
    for command in [
        "status",
        "servers",
        "server",
        "server:node-1",
        "traffic",
        "uptime",
        "help",
        "version",
        "monitors",
        "incidents",
        "alerts",
    ] {
        let body = views::render(&app, -43, "member", false, command)
            .await
            .unwrap();
        let text = body["text"].as_str().unwrap();
        assert!(!text.is_empty());
        assert!(!body.to_string().contains(&report.ip));
        for key in &creds {
            assert!(!body.to_string().contains(key));
        }
        if command == "servers" {
            assert!(body.to_string().contains("servers:1"));
            assert!(!text.contains("node-7"));
        }
        if command == "server:node-1" {
            assert!(text.contains("17.00%"));
        }
    }
    sim.run(&app, vec![callback(1, 7, "servers:1", 10)]).await;
    let requests = sim.requests();
    assert_eq!(requests[2].0, "editMessageText");
    assert!(requests[2].1["text"].as_str().unwrap().contains("node-7"));
    sqlx::query("INSERT INTO owner VALUES(1,'test','test','{\"privacy\":true}')")
        .execute(&app.db)
        .await
        .unwrap();
    let hidden = views::render(&app, -43, "member", true, "servers")
        .await
        .unwrap();
    assert!(!hidden.to_string().contains("node-"));
    assert!(hidden.to_string().contains("•••"));
}
