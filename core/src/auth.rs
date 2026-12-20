use super::*;
use argon2::{password_hash::SaltString, Argon2, PasswordHash, PasswordHasher, PasswordVerifier};
use axum::extract::ws::{Message, WebSocketUpgrade};

pub async fn configured(app: &App) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM owner)")
        .fetch_one(&app.db)
        .await
}
pub(super) async fn valid(app: &App, key: &str) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM sessions WHERE digest=? AND expires>?)")
            .bind(key)
            .bind(now())
            .fetch_one(&app.db)
            .await?,
    )
}
const SESSION: &str = "x-engicloud-session";
// Password changes and opening a fresh SSH challenge share the login limit.
pub async fn reauthenticate(
    app: &App,
    pass: zeroize::Zeroizing<String>,
) -> Result<tokio::sync::MutexGuard<'_, i64>> {
    let mut next = app.login.try_lock().map_err(|_| SLOW)?;
    if *next > now() {
        return Err(SLOW);
    }
    *next = now() + 1500;
    if pass.len() > 256 {
        return Err(Failure(StatusCode::FORBIDDEN));
    }
    let stored: String = sqlx::query_scalar("SELECT password FROM owner WHERE id=1")
        .fetch_one(&app.db)
        .await?;
    let valid = tokio::task::spawn_blocking(move || {
        PasswordHash::new(&stored).is_ok_and(|p| {
            Argon2::default()
                .verify_password(pass.as_bytes(), &p)
                .is_ok()
        })
    })
    .await
    .map_err(|_| INTERNAL)?;
    if !valid {
        return Err(Failure(StatusCode::FORBIDDEN));
    }
    *next = 0;
    Ok(next)
}
pub async fn guard(State(app): State<App>, request: Request, next: Next) -> Result<Response> {
    let key = header(request.headers(), SESSION)?;
    if !valid(&app, &key).await? {
        return Err(DENIED);
    }
    Ok(next.run(request).await)
}
pub async fn session(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    if let Ok(key) = header(&h, SESSION) {
        if valid(&app, &key).await? {
            let r = sqlx::query("SELECT settings,email FROM owner")
                .fetch_one(&app.db)
                .await?;
            let mut prefs: Value = serde_json::from_str(r.get("settings"))?;
            prefs["email"] = json!(r.get::<String, _>("email"));
            return Ok(Json(json!({"authenticated":true,"settings":prefs})));
        }
    }
    Ok(Json(
        json!({"authenticated":false,"setupRequired":!configured(&app).await?}),
    ))
}
fn email(s: &str) -> Result<String> {
    if !s.contains('@') || s.len() > 254 || s.chars().any(char::is_whitespace) {
        return Err(BAD);
    }
    Ok(s.to_lowercase())
}
#[derive(Deserialize)]
pub struct Credentials {
    password: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    code: String,
}
async fn hash(pass: String) -> Result<String> {
    if !(12..=256).contains(&pass.len()) {
        return Err(BAD);
    }
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&secret().as_bytes()[..24]).map_err(|_| INTERNAL)?;
        Argon2::default()
            .hash_password(pass.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|_| INTERNAL)
    })
    .await
    .map_err(|_| INTERNAL)?
}
pub async fn login(State(app): State<App>, Json(input): Json<Credentials>) -> Result<Json<Value>> {
    let mut next = app.login.try_lock().map_err(|_| SLOW)?;
    if *next > now() {
        return Err(SLOW);
    }
    *next = now() + 1000;
    let mail = email(input.email.trim())?;
    let pass = input.password;
    if pass.len() > 256 {
        return Err(BAD);
    }
    if let Some(row) = sqlx::query("SELECT email,password FROM owner")
        .fetch_optional(&app.db)
        .await?
    {
        let stored: String = row.get("password");
        let ok = tokio::task::spawn_blocking(move || {
            PasswordHash::new(&stored).is_ok_and(|p| {
                Argon2::default()
                    .verify_password(pass.as_bytes(), &p)
                    .is_ok()
            })
        })
        .await
        .map_err(|_| INTERNAL)?;
        if !ok || mail != row.get::<String, _>("email") {
            return Err(DENIED);
        }
    } else {
        let code = fs::read_to_string(&app.setup).map_err(|_| DENIED)?;
        if code.trim().len() != 64 || digest(code.trim()) != digest(input.code.trim()) {
            return Err(DENIED);
        }
        let encoded = hash(pass).await?;
        sqlx::query("INSERT INTO owner (id,email,password,settings) VALUES (1,?,?,?)")
            .bind(mail)
            .bind(encoded)
            .bind(json!({"thresholds": incidents::defaults()}).to_string())
            .execute(&app.db)
            .await?;
        if fs::remove_file(&app.setup).is_err() {
            eprintln!("Could not remove consumed bootstrap code")
        }
    }
    let key = secret();
    sqlx::query("INSERT INTO sessions VALUES(?,?)")
        .bind(digest(&key))
        .bind(now() + DAY / 2)
        .execute(&app.db)
        .await?;
    *next = 0;
    Ok(Json(json!({"session":key})))
}
pub async fn logout(State(app): State<App>, h: HeaderMap) -> Result<StatusCode> {
    app.provision.discard(&header(&h, SESSION)?).await;
    sqlx::query("DELETE FROM sessions WHERE digest=?")
        .bind(header(&h, SESSION)?)
        .execute(&app.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasswordChange {
    current_password: zeroize::Zeroizing<String>,
    password: String,
}
pub async fn password(
    State(app): State<App>,
    h: HeaderMap,
    data: std::result::Result<Json<PasswordChange>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode> {
    let Json(input) = data.map_err(|_| BAD)?;
    let _lock = reauthenticate(&app, input.current_password).await?;
    let key = header(&h, SESSION)?;
    if !valid(&app, &key).await? {
        return Err(DENIED);
    }
    let encoded = hash(input.password).await?;
    let mut tx = app.db.begin().await?;
    sqlx::query("UPDATE owner SET password=?")
        .bind(encoded)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE digest!=?")
        .bind(key)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    app.provision.clear().await;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn save(State(app): State<App>, Json(mut prefs): Json<Value>) -> Result<StatusCode> {
    let mail = email(prefs["email"].as_str().ok_or(BAD)?)?;
    if prefs["timezone"]
        .as_str()
        .and_then(|s| s.parse::<chrono_tz::Tz>().ok())
        .is_none()
        || !matches!(prefs["locale"].as_str(), Some("ru" | "en"))
        || prefs
            .get("setupProfiles")
            .is_some_and(|v| !setup::valid_templates(v))
        || prefs
            .get("delay")
            .is_some_and(|v| v.as_u64().is_none_or(|n| n > 3600))
        || !(1..=3600).contains(&prefs["interval"].as_u64().unwrap_or_default())
        || ["cpu", "memory", "disk"]
            .iter()
            .any(|k| !(1.0..=100.).contains(&prefs[k].as_f64().unwrap_or_default()))
    {
        return Err(BAD);
    }
    incidents::settings(&prefs)?;
    if prefs.get("overviewHidden").is_some_and(|x| {
        x.as_array().is_none_or(|a| {
            a.len() > 20 || a.iter().any(|k| k.as_str().is_none_or(|k| k.len() > 64))
        })
    }) {
        return Err(BAD);
    }
    if prefs.get("overviewHidden").is_none() {
        let existing = metrics::settings(&mut *app.db.acquire().await?).await?;
        if let Some(hidden) = existing.get("overviewHidden") {
            prefs["overviewHidden"] = hidden.clone()
        }
    }
    prefs.as_object_mut().ok_or(BAD)?.retain(|key, _| {
        matches!(
            key.as_str(),
            "title"
                | "locale"
                | "timezone"
                | "dateFormat"
                | "units"
                | "interval"
                | "theme"
                | "compact"
                | "collapsed"
                | "view"
                | "setupProfiles"
                | "privacy"
                | "delay"
                | "cpu"
                | "memory"
                | "disk"
                | "thresholds"
                | "overviewHidden"
                | "user"
        )
    });
    sqlx::query("UPDATE owner SET settings=?,email=?")
        .bind(prefs.to_string())
        .bind(mail)
        .execute(&app.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
pub async fn live(State(app): State<App>, ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(256)
        .max_frame_size(256)
        .on_upgrade(move |mut socket| async move {
            // The first frame authenticates the connection without putting secrets in the URL.
            let Ok(Some(Ok(Message::Text(token)))) =
                tokio::time::timeout(Duration::from_secs(5), socket.recv()).await
            else {
                return;
            };
            let key = digest(token.as_bytes());
            let mut changes = app.changes.subscribe();
            let mut scopes = app.updates.subscribe();
            let mut message = String::from("refresh");
            loop {
                if !valid(&app, &key).await.unwrap_or(false) {
                    return;
                }
                if socket.send(Message::Text(message.into())).await.is_err() {
                    return;
                }
                message = tokio::select! {
                    _=changes.changed()=>"metrics".into(),
                    scope=scopes.recv()=>scope.unwrap_or_else(|_|"refresh".into()),
                    _=tokio::time::sleep(Duration::from_secs(25))=>"ping".into(),
                    _=socket.recv()=>return,
                };
            }
        })
}
