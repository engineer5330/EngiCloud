use super::*;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};
mod email;
mod telegram;
mod webhook;
pub use telegram::poll;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub kind: String,
    pub name: String,
    pub enabled: bool,
    pub locale: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub severities: Vec<String>,
    pub retries: u32,
    pub timeout_ms: u64,
    #[serde(default)]
    host: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    username: String,
    #[serde(default)]
    tls: String,
    #[serde(default)]
    from: String,
    #[serde(default)]
    sender: String,
    #[serde(default)]
    pub emails: Vec<String>,
}
#[derive(Serialize, Deserialize, Zeroize, ZeroizeOnDrop, Default)]
pub struct Credentials {
    pub secret: String,
    pub url: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    current_password: String,
    #[serde(default)]
    secret: String,
    #[serde(default)]
    url: String,
    #[serde(flatten)]
    config: Channel,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Password {
    current_password: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recipient {
    current_password: String,
    approved: bool,
    locale: String,
    events: Vec<String>,
    severities: Vec<String>,
    muted_until: i64,
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/notifications/channels", get(list).post(create))
        .route("/notifications/channels/{id}", put(edit).delete(remove))
        .route("/notifications/channels/{id}/verify", post(verify))
        .route("/notifications/channels/{id}/test", post(test))
        .route("/notifications/channels/{id}/code", post(code))
        .route(
            "/notifications/channels/{id}/recipients/{recipient}",
            put(recipient),
        )
}

pub fn decode(app: &App, id: &str, sealed: Vec<u8>) -> Result<Credentials> {
    Ok(serde_json::from_str(&app.vault.open(id, sealed)?)?)
}
fn validate(cfg: &Channel, auth: &Credentials) -> Result<()> {
    if cfg.name.trim().is_empty()
        || cfg.name.len() > 160
        || cfg.retries > 8
        || !(1000..=30000).contains(&cfg.timeout_ms)
        || !matches!(cfg.locale.as_str(), "en" | "ru")
        || !notifications::filters_valid(&cfg.events, &cfg.severities)
        || auth.secret.is_empty()
        || auth.secret.len() > 4096
        || auth.url.len() > 2048
        || [&cfg.name, &cfg.sender, &cfg.host, &cfg.username, &cfg.from]
            .iter()
            .any(|x| x.len() > 254 || x.chars().any(char::is_control))
    {
        return Err(BAD);
    }
    match cfg.kind.as_str() {
        "email" => email::validate(cfg),
        "webhook" => webhook::validate(&auth.url, &auth.secret),
        "telegram" if telegram::valid_token(&auth.secret) => Ok(()),
        _ => Err(BAD),
    }
}
async fn list(State(app): State<App>) -> Result<Json<Vec<Value>>> {
    let mut out = vec![];
    for row in
        sqlx::query("SELECT id,config,bot,last_success,error,errors FROM channels ORDER BY rowid")
            .fetch_all(&app.db)
            .await?
    {
        let id: &str = row.get("id");
        let mut item: Value = serde_json::from_str(row.get("config"))?;
        item["id"] = json!(id);
        item["configured"] = json!(true);
        item["bot"] = json!(row.get::<Option<String>, _>("bot"));
        item["lastSuccess"] = json!(row.get::<Option<i64>, _>("last_success"));
        item["errors"] = json!(row.get::<i64, _>("errors"));
        item["error"] = json!(row.get::<Option<String>, _>("error"));
        let mut people = vec![];
        for p in sqlx::query("SELECT * FROM recipients WHERE channel=? AND (approved OR expires>?) ORDER BY approved DESC,rowid").bind(id).bind(now()).fetch_all(&app.db).await?{
            people.push(json!({"id":p.get::<String,_>("id"),"name":p.get::<String,_>("name"),"approved":p.get::<bool,_>("approved"),"locale":p.get::<String,_>("locale"),"events":serde_json::from_str::<Value>(p.get("events"))?,"severities":serde_json::from_str::<Value>(p.get("severities"))?,"mutedUntil":p.get::<i64,_>("muted_until")}));
        }
        item["recipients"] = Value::Array(people);
        out.push(item)
    }
    Ok(Json(out))
}
async fn create(
    State(app): State<App>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> Result<Json<Value>> {
    save(app, h, None, input).await
}
async fn edit(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> Result<Json<Value>> {
    save(app, h, Some(id), input).await
}
async fn save(app: App, h: HeaderMap, id: Option<String>, input: Input) -> Result<Json<Value>> {
    confirm(&app, &h, input.current_password).await?;
    let mut creds = Credentials {
        secret: input.secret,
        url: input.url,
    };
    let cfg = input.config;
    let key = id.clone().unwrap_or_else(|| secret()[..24].into());
    let mut bot = None;
    let mut revision = 0;
    let mut replaced = false;
    if id.is_some() {
        let row = sqlx::query("SELECT * FROM channels WHERE id=?")
            .bind(&key)
            .fetch_one(&app.db)
            .await?;
        let old: Channel = serde_json::from_str(row.get("config"))?;
        if cfg.kind != old.kind {
            return Err(BAD);
        }
        revision = row.get("revision");
        let saved = decode(&app, &key, row.get("sealed"))?;
        if creds.url.is_empty() {
            creds.url = saved.url.clone()
        }
        if creds.secret.is_empty() {
            // A changed SMTP endpoint must never inherit the old password.
            if cfg.kind == "email"
                && (old.host != cfg.host
                    || old.username != cfg.username
                    || old.port != cfg.port
                    || old.tls != cfg.tls)
            {
                return Err(BAD);
            }
            creds.secret = saved.secret.clone();
        }
        bot = row.get("bot");
        replaced = cfg.kind == "telegram" && saved.secret != creds.secret;
    }
    validate(&cfg, &creds)?;
    if cfg.kind == "telegram" && (replaced || bot.is_none()) {
        bot = Some(
            telegram::verify(&creds.secret)
                .await
                .map_err(|_| Failure(StatusCode::BAD_GATEWAY))?,
        );
    }
    let plaintext = zeroize::Zeroizing::new(serde_json::to_string(&creds)?);
    let sealed = app.vault.seal(&key, &plaintext)?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    // A network token check can outlive the session or a concurrent edit.
    let session = header(&h, "x-engicloud-session")?;
    if !sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE digest=? AND expires>?)",
    )
    .bind(session)
    .bind(now())
    .fetch_one(&mut *tx)
    .await?
    {
        return Err(DENIED);
    }
    if id.is_some()
        && !sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM channels WHERE id=? AND revision=?)",
        )
        .bind(&key)
        .bind(revision)
        .fetch_one(&mut *tx)
        .await?
    {
        return Err(Failure(StatusCode::CONFLICT));
    }
    if id.is_none()
        && sqlx::query_scalar::<_, i64>("SELECT count(*) FROM channels")
            .fetch_one(&mut *tx)
            .await?
            >= 32
    {
        return Err(SLOW);
    }
    if cfg.kind=="telegram" && sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM channels WHERE id<>? AND json_extract(config,'$.kind')='telegram')").bind(&key).fetch_one(&mut *tx).await?{return Err(Failure(StatusCode::CONFLICT))}
    if sqlx::query("INSERT INTO channels(id,config,sealed,bot) VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET config=excluded.config,sealed=excluded.sealed,bot=excluded.bot,error=NULL,revision=revision+1,offset=CASE WHEN ? THEN 0 ELSE offset END WHERE revision=?")
        .bind(&key).bind(serde_json::to_string(&cfg)?).bind(sealed).bind(bot).bind(replaced).bind(revision)
        .execute(&mut *tx).await?.rows_affected()!=1{return Err(Failure(StatusCode::CONFLICT))}
    if replaced {
        sqlx::query("DELETE FROM recipients WHERE channel=?")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM pair_codes WHERE channel=?")
            .bind(&key)
            .execute(&mut *tx)
            .await?;
    }
    cancel(&mut tx, &key).await?;
    tx.commit().await?;
    app.changed("notifications", &key);
    Ok(Json(json!({"id":key})))
}
async fn cancel(db: &mut SqliteConnection, key: &str) -> Result<()> {
    sqlx::query("UPDATE deliveries SET status='cancelled',finished=? WHERE channel=? AND status IN ('pending','retrying')").bind(now()).bind(key).execute(db).await?;
    Ok(())
}
async fn remove(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(input): Json<Password>,
) -> Result<StatusCode> {
    confirm(&app, &h, input.current_password).await?;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("DELETE FROM channels WHERE id=? RETURNING id")
        .bind(&id)
        .fetch_one(&mut *tx)
        .await?;
    cancel(&mut tx, &id).await?;
    sqlx::query(
        "UPDATE events SET ended=? WHERE source='delivery' AND resource=? AND ended IS NULL",
    )
    .bind(now())
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    app.changed("notifications", &id);
    Ok(StatusCode::NO_CONTENT)
}
async fn test(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    notifications::test(&app, &id).await?;
    Ok(StatusCode::ACCEPTED)
}
async fn verify(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(input): Json<Password>,
) -> Result<Json<Value>> {
    confirm(&app, &h, input.current_password).await?;
    let sealed = sqlx::query_scalar("SELECT sealed FROM channels WHERE id=? AND bot IS NOT NULL")
        .bind(&id)
        .fetch_one(&app.db)
        .await?;
    let auth = decode(&app, &id, sealed)?;
    let bot = telegram::verify(&auth.secret)
        .await
        .map_err(|_| Failure(StatusCode::BAD_GATEWAY))?;
    Ok(Json(json!({"bot":bot})))
}
async fn code(
    State(app): State<App>,
    Path(id): Path<String>,
    h: HeaderMap,
    Json(input): Json<Password>,
) -> Result<Json<Value>> {
    confirm(&app, &h, input.current_password).await?;
    let pin = secret()[..20].to_string();
    let expires = now() + 600000;
    sqlx::query("INSERT OR REPLACE INTO pair_codes SELECT ?,id,? FROM channels WHERE id=? AND bot IS NOT NULL AND json_extract(config,'$.enabled') RETURNING channel").bind(digest(&pin)).bind(expires).bind(id).fetch_one(&app.db).await?;
    Ok(Json(json!({"code":pin,"expiresAt":expires})))
}
async fn recipient(
    State(app): State<App>,
    Path((id, key)): Path<(String, String)>,
    h: HeaderMap,
    Json(input): Json<Recipient>,
) -> Result<StatusCode> {
    confirm(&app, &h, input.current_password).await?;
    if !matches!(input.locale.as_str(), "ru" | "en")
        || !notifications::filters_valid(&input.events, &input.severities)
    {
        return Err(BAD);
    }
    if input.approved {
        sqlx::query("UPDATE recipients SET approved=1,locale=?,events=?,severities=?,muted_until=? WHERE id=? AND channel=? AND (approved OR expires>?) RETURNING id").bind(input.locale).bind(serde_json::to_string(&input.events)?).bind(serde_json::to_string(&input.severities)?).bind(input.muted_until).bind(key).bind(&id).bind(now()).fetch_one(&app.db).await?;
    } else {
        sqlx::query("DELETE FROM recipients WHERE id=? AND channel=? RETURNING id")
            .bind(key)
            .bind(&id)
            .fetch_one(&app.db)
            .await?;
    }
    app.changed("notifications", &id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug)]
pub struct SendError {
    pub code: &'static str,
    pub retry_after: i64,
    pub permanent: bool,
}
impl SendError {
    pub fn temporary(code: &'static str) -> Self {
        Self {
            code,
            retry_after: 0,
            permanent: false,
        }
    }
    pub fn permanent(code: &'static str) -> Self {
        Self {
            code,
            retry_after: 0,
            permanent: true,
        }
    }
}
pub type Sent = std::result::Result<(), SendError>;
pub struct Message<'a> {
    pub delivery: &'a str,
    pub recipient: &'a str,
    pub payload: &'a Value,
    pub text: &'a str,
    pub locale: &'a str,
    pub phase: &'a str,
}
pub async fn send(app: &App, cfg: &Channel, auth: &Credentials, m: Message<'_>) -> Sent {
    let timeout = Duration::from_millis(cfg.timeout_ms);
    tokio::time::timeout(timeout, async {
        match cfg.kind.as_str() {
            "telegram" => telegram::send(app, &auth.secret, m).await,
            "email" => email::send(cfg, &auth.secret, m).await,
            "webhook" => webhook::send(auth, m, timeout).await,
            _ => Err(SendError::permanent("channel")),
        }
    })
    .await
    .unwrap_or_else(|_| Err(SendError::temporary("timeout")))
}
