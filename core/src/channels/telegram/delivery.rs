use super::*;

pub(super) fn key(title: &str, callback: &str) -> Value {
    json!({"text":title,"callback_data":callback})
}
pub(super) fn link(title: &str, url: String) -> Value {
    json!({"text":title,"url":url})
}
pub(super) fn content(chat: i64, text: &str, buttons: Vec<Vec<Value>>) -> Value {
    json!({"chat_id":chat,"text":text.chars().take(3900).collect::<String>(),
        "link_preview_options":{"is_disabled":true},"protect_content":true,
        "reply_markup":{"inline_keyboard":buttons}})
}

fn buttons(m: &Message<'_>, event: Option<i64>, closed: bool) -> Vec<Vec<Value>> {
    let ru = m.locale == "ru";
    let tr = |en: &'static str, local: &'static str| if ru { local } else { en };
    let mut rows = Vec::new();
    let mut open = Vec::new();
    if let Some(base) = notifications::dashboard() {
        if let Some(id) = event {
            open.push(link(
                tr("Incident", "Инцидент"),
                format!("{base}incidents?incident={id}"),
            ));
        }
        let safe_id = |key: &str| {
            m.payload[key].as_str().filter(|s| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            })
        };
        let at = m.payload["started"].as_i64().unwrap_or_else(now);
        if let Some(id) = safe_id("serverId") {
            open.push(link(tr("Server", "Сервер"), format!("{base}servers/{id}")));
            if let Some(metric) = safe_id("metric") {
                rows.push(vec![link(
                    tr("View chart", "Открыть график"),
                    format!("{base}servers/{id}?at={at}&metric={metric}"),
                )]);
            }
        }
        if let Some(id) = safe_id("monitorId") {
            open.push(link(
                tr("Monitor", "Монитор"),
                format!("{base}monitors/{id}"),
            ));
            rows.push(vec![link(
                tr("View chart", "Открыть график"),
                format!("{base}monitors/{id}?section=response&at={at}"),
            )]);
        }
        if open.is_empty() {
            open.push(link("EngiCloud", base));
        }
        rows.insert(0, open);
    }
    if let Some(id) = event.filter(|_| !closed) {
        rows.push(vec![
            key(tr("Acknowledge", "Подтвердить"), &format!("ack:{id}")),
            key(tr("Mute 1 h", "Тишина на 1 ч"), "muteHour"),
        ]);
    }
    rows
}

pub(super) async fn authorized(app: &App, recipient: &str) -> ApiResult<(i64, i64)> {
    sqlx::query_as(
        "SELECT r.chat,c.revision FROM recipients r JOIN channels c ON c.id=r.channel
        WHERE r.id=? AND r.approved AND c.bot IS NOT NULL AND json_extract(c.config,'$.enabled')",
    )
    .bind(recipient)
    .fetch_optional(&app.db)
    .await
    .map_err(database)?
    .ok_or_else(|| SendError::permanent("revoked"))
}

pub async fn send(app: &App, token: &str, m: Message<'_>) -> Sent {
    dispatch(app, &BotApi::new(token), m).await
}

pub(super) async fn dispatch(app: &App, api: &BotApi<'_>, m: Message<'_>) -> Sent {
    let event = m.payload["incidentId"]
        .as_str()
        .and_then(|s| s.parse::<i64>().ok());
    let anchor: Option<i64> = sqlx::query_scalar(
        "SELECT message FROM telegram_messages WHERE recipient=? AND event=? AND original",
    )
    .bind(m.recipient)
    .bind(event)
    .fetch_optional(&app.db)
    .await
    .map_err(database)?;
    let (chat, revision) = authorized(app, m.recipient).await?;
    let closed = m.phase == "resolved" || m.payload["status"] == "acknowledged";
    let mut msg = content(chat, m.text, buttons(&m, event, closed));
    let mut edited = false;
    if let Some(previous) = anchor {
        if m.phase == "opened" {
            return Ok(());
        }
        if m.phase != "reminder" {
            msg["message_id"] = json!(previous);
            msg.as_object_mut()
                .expect("outbound message")
                .remove("protect_content");
            match api.call("editMessageText", &msg).await {
                Ok(_) => edited = true,
                Err(err) if err.code == "rejected" => {}
                Err(err) => return Err(err),
            }
            if edited && m.phase != "resolved" {
                return Ok(());
            }
            msg.as_object_mut()
                .expect("outbound message")
                .remove("message_id");
            msg["protect_content"] = json!(true);
            if authorized(app, m.recipient).await? != (chat, revision) {
                return Err(SendError::permanent("revoked"));
            }
        }
    }
    let sent = api.call("sendMessage", &msg).await?;
    if let Some(id) = event.filter(|_| m.phase != "resolved") {
        let message = sent["message_id"].as_i64().ok_or_else(invalid)?;
        sqlx::query("INSERT OR REPLACE INTO telegram_messages(recipient,event,message,original,acknowledged)
            SELECT ?,id,?,?,? FROM events WHERE id=? AND EXISTS(SELECT 1 FROM recipients WHERE id=? AND approved)")
            .bind(m.recipient).bind(message).bind(m.phase!="reminder").bind(closed)
            .bind(id).bind(m.recipient).execute(&app.db).await.map_err(database)?;
    }
    Ok(())
}

pub(super) async fn sync_acknowledged(app: &App, bot: &Bot, api: &BotApi<'_>) -> Sent {
    let messages=sqlx::query("SELECT m.message,m.recipient,m.event,r.chat,r.locale FROM telegram_messages m
        JOIN recipients r ON m.recipient=r.id JOIN events e ON m.event=e.id
        WHERE r.channel=? AND r.approved AND e.acknowledged AND NOT m.acknowledged AND e.ended IS NULL LIMIT 8")
        .bind(&bot.id).fetch_all(&app.db).await.map_err(database)?;
    for row in messages {
        let id = row.get::<&str, _>("recipient");
        let chat = row.get::<i64, _>("chat");
        let event = row.get::<i64, _>("event");
        let msg = row.get::<i64, _>("message");
        if !authorized(app, id)
            .await
            .is_ok_and(|pair| pair == (chat, bot.revision))
        {
            continue;
        }
        let title = if row.get::<&str, _>("locale") == "ru" {
            "✓ Подтверждено"
        } else {
            "✓ Acknowledged"
        };
        let button = if let Some(base) = notifications::dashboard() {
            link(title, format!("{base}incidents?incident={event}"))
        } else {
            key(title, "inactive")
        };
        let body =
            json!({"chat_id":chat,"message_id":msg,"reply_markup":{"inline_keyboard":[[button]]}});
        match api.call("editMessageReplyMarkup", &body).await {
            Ok(_) => {}
            Err(e) if e.code == "rejected" || e.code == "blocked" => {}
            Err(e) => return Err(e),
        }
        sqlx::query("UPDATE telegram_messages SET acknowledged=1 WHERE recipient=? AND message=?")
            .bind(id)
            .bind(msg)
            .execute(&app.db)
            .await
            .map_err(database)?;
    }
    Ok(())
}
