//! One long poller per Core. The API origin, permitted methods and request
//! fields are fixed by this adapter. Never log a URL, bot error body or update.
use super::*;
mod commands;
mod delivery;
#[cfg(test)]
mod tests;
mod views;
pub use delivery::send;
type ApiResult<T> = std::result::Result<T, SendError>;

pub fn valid_token(token: &str) -> bool {
    let Some((number, key)) = token.split_once(':') else {
        return false;
    };
    (5..=20).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
        && (30..=64).contains(&key.len())
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
fn connection() -> SendError {
    SendError::temporary("connection")
}
fn invalid() -> SendError {
    SendError::temporary("telegramResponse")
}
fn database(_: sqlx::Error) -> SendError {
    SendError::temporary("internal")
}

async fn post_api(client: reqwest::Client, url: reqwest::Url, body: &Value) -> ApiResult<Value> {
    let mut response = client
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|_| connection())?;
    let status = response.status();
    let mut raw = Vec::new();
    while let Some(part) = response.chunk().await.map_err(|_| connection())? {
        if raw.len() + part.len() > 512 * 1024 {
            return Err(invalid());
        }
        raw.extend_from_slice(&part);
    }
    let mut data: Value = serde_json::from_slice(&raw).unwrap_or_default();
    if status.is_success() && data["ok"] == true && !data["result"].is_null() {
        return Ok(data["result"].take());
    }
    let code = data["error_code"]
        .as_i64()
        .unwrap_or(status.as_u16() as i64);
    if code == 429 || status.as_u16() == 429 {
        let seconds = data["parameters"]["retry_after"]
            .as_i64()
            .unwrap_or(60)
            .clamp(1, 86400);
        return Err(SendError {
            code: "rateLimit",
            retry_after: seconds * 1000,
            permanent: false,
        });
    }
    if status.is_success() && data["ok"] != false {
        return Err(invalid());
    }
    if code == 400
        && data["description"]
            .as_str()
            .is_some_and(|d| d.contains("message is not modified"))
    {
        return Ok(Value::Bool(true));
    }
    Err(match code {
        401 => SendError::permanent("token"),
        403 => SendError::permanent("blocked"),
        409 => SendError::temporary("pollConflict"),
        408 | 500..=599 => SendError::temporary("http5xx"),
        _ => SendError::permanent("rejected"),
    })
}
struct BotApi<'a> {
    token: &'a str,
    #[cfg(test)]
    local: Option<std::net::SocketAddr>,
}
impl<'a> BotApi<'a> {
    fn new(token: &'a str) -> Self {
        Self {
            token,
            #[cfg(test)]
            local: None,
        }
    }
    async fn call(&self, method: &'static str, body: &Value) -> ApiResult<Value> {
        #[cfg(test)]
        if let Some(addr) = self.local {
            assert!(addr.ip().is_loopback());
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(2))
                .build()
                .map_err(|_| connection())?;
            let url = format!("http://{addr}/{method}")
                .parse()
                .map_err(|_| connection())?;
            return post_api(client, url, body).await;
        }
        let token = self.token;
        if !valid_token(token) {
            return Err(SendError::permanent("token"));
        }
        let url = reqwest::Url::parse(&format!("https://api.telegram.org/bot{token}/{method}"))
            .map_err(|_| SendError::permanent("token"))?;
        let timeout = Duration::from_secs(if method == "getUpdates" { 20 } else { 8 });
        tokio::time::timeout(timeout, async {
            let client = outbound::client(&url, timeout)
                .await
                .map_err(|_| connection())?;
            post_api(client, url, body).await
        })
        .await
        .unwrap_or_else(|_| Err(SendError::temporary("timeout")))
    }
}
fn safe_name(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(80)
        .collect()
}
fn identity(bot: &Value) -> ApiResult<String> {
    let username = bot["username"]
        .as_str()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .ok_or_else(invalid)?;
    if bot["is_bot"] != true {
        return Err(invalid());
    }
    Ok(format!(
        "{} @{username}",
        safe_name(bot["first_name"].as_str().unwrap_or_default())
    ))
}
pub async fn verify(token: &str) -> ApiResult<String> {
    identity(&BotApi::new(token).call("getMe", &json!({})).await?)
}

struct Bot {
    id: String,
    revision: i64,
    offset: i64,
    locale: String,
    username: String,
    credentials: Credentials,
}
impl Bot {
    async fn active(app: &App) -> Result<Option<Self>> {
        let Some(row)=sqlx::query("SELECT id,revision,offset,json_extract(config,'$.locale') AS locale,bot,sealed FROM channels WHERE bot IS NOT NULL AND json_extract(config,'$.kind')='telegram' AND json_extract(config,'$.enabled') LIMIT 1")
            .fetch_optional(&app.db).await? else{return Ok(None)};
        let id: String = row.get("id");
        Ok(Some(Self {
            credentials: decode(app, &id, row.get("sealed"))?,
            id,
            revision: row.get("revision"),
            offset: row.get("offset"),
            locale: row.get("locale"),
            username: row
                .get::<&str, _>("bot")
                .rsplit('@')
                .next()
                .unwrap_or_default()
                .to_owned(),
        }))
    }
    async fn cycle(&self, app: &App, api: &BotApi<'_>) -> ApiResult<()> {
        let updates=api.call("getUpdates",&json!({
            "offset":self.offset,"limit":10,"timeout":10,"allowed_updates":["message","callback_query"]
        })).await?;
        for update in updates.as_array().ok_or_else(invalid)? {
            let Some(update_id) = update["update_id"]
                .as_i64()
                .filter(|id| *id >= 0 && *id < i64::MAX)
            else {
                continue;
            };
            let mut db = app
                .db
                .begin_with("BEGIN IMMEDIATE")
                .await
                .map_err(database)?;
            let claimed=sqlx::query("UPDATE channels SET offset=? WHERE id=? AND revision=? AND offset<=? AND json_extract(config,'$.enabled')")
                .bind(update_id+1).bind(&self.id).bind(self.revision).bind(update_id).execute(&mut *db).await.map_err(database)?;
            if claimed.rows_affected() == 0 {
                continue;
            }
            let reply = commands::accept(&mut db, self, update)
                .await
                .map_err(database)?;
            db.commit().await.map_err(database)?;
            if let Some(reply) = reply {
                if let Err(e) = reply.respond(app, self, api).await {
                    if e.code == "rateLimit" || e.code == "token" {
                        return Err(e);
                    }
                }
            }
        }
        delivery::sync_acknowledged(app, self, api).await
    }
}

pub async fn poll(app: App) {
    let mut failures = 0u32;
    loop {
        let Ok(Some(bot)) = Bot::active(&app).await else {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let wait = match bot.cycle(&app, &BotApi::new(&bot.credentials.secret)).await {
            Ok(()) => {
                if failures > 0 {
                    let _=sqlx::query("UPDATE channels SET error=NULL WHERE id=? AND revision=? AND error LIKE 'poll.%'").bind(&bot.id).bind(bot.revision).execute(&app.db).await;
                    app.changed("notifications", &bot.id);
                }
                failures = 0;
                250
            }
            Err(e) => {
                failures = (failures + 1).min(6);
                if failures == 1 {
                    let _=sqlx::query("UPDATE channels SET error=? WHERE id=? AND revision=? AND (error IS NULL OR error LIKE 'poll.%')")
                        .bind(format!("poll.{}",e.code)).bind(&bot.id).bind(bot.revision).execute(&app.db).await;
                    app.changed("notifications", &bot.id);
                }
                (1000_i64 << failures).max(e.retry_after)
            }
        };
        tokio::time::sleep(Duration::from_millis(wait as u64)).await;
    }
}
