use super::*;
use delivery::content;
pub(super) struct Reply {
    chat: i64,
    callback: Option<String>,
    message: Option<i64>,
    member: Option<String>,
    language: String,
    command: String,
    changed: bool,
}
fn pin(raw: &str) -> bool {
    raw.len() == 20 && raw.bytes().all(|c| c.is_ascii_hexdigit())
}
async fn pair(
    db: &mut SqliteConnection,
    bot: &Bot,
    message: &Value,
    chat: i64,
    actor: i64,
    code: &str,
) -> sqlx::Result<bool> {
    if !pin(code) {
        return Ok(false);
    }
    let expires: Option<i64> = sqlx::query_scalar(
        "DELETE FROM pair_codes WHERE channel=? AND digest=? AND expires>? RETURNING expires",
    )
    .bind(&bot.id)
    .bind(digest(code))
    .bind(now())
    .fetch_optional(&mut *db)
    .await?;
    let Some(expires) = expires else {
        return Ok(false);
    };
    let name = safe_name(
        message["chat"]["title"]
            .as_str()
            .or_else(|| message["from"]["first_name"].as_str())
            .unwrap_or("Telegram"),
    );
    let name = format!("{} · {chat} / {actor}", name.replace(code, "•••"));
    // Never reuse a pending id for another actor: a stale owner approval
    // must not authorize a newer request for the same group.
    sqlx::query(
        "DELETE FROM recipients WHERE channel=? AND chat=? AND NOT approved AND expires<=?",
    )
    .bind(&bot.id)
    .bind(chat)
    .bind(now())
    .execute(&mut *db)
    .await?;
    let result = sqlx::query(
        "INSERT INTO recipients(id,channel,chat,actor,name,locale,expires)
        VALUES(?,?,?,?,?,?,?) ON CONFLICT(channel,chat) DO NOTHING",
    )
    .bind(secret()[..24].to_owned())
    .bind(&bot.id)
    .bind(chat)
    .bind(actor)
    .bind(name)
    .bind(&bot.locale)
    .bind(expires)
    .execute(db)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub(super) async fn accept(
    db: &mut SqliteConnection,
    bot: &Bot,
    update: &Value,
) -> sqlx::Result<Option<Reply>> {
    let callback = &update["callback_query"];
    let inline = callback.is_object();
    let message = if inline {
        &callback["message"]
    } else {
        &update["message"]
    };
    let sender = if inline {
        &callback["from"]
    } else {
        &message["from"]
    };
    let (Some(actor), Some(chat)) = (sender["id"].as_i64(), message["chat"]["id"].as_i64()) else {
        return Ok(None);
    };
    if sender["is_bot"] != false
        || actor <= 0
        || !message["sender_chat"].is_null()
        || !message["forward_origin"].is_null()
        || !message["via_bot"].is_null()
    {
        return Ok(None);
    }
    let private = match message["chat"]["type"].as_str() {
        Some("private") if chat == actor => true,
        Some("group" | "supergroup") if chat < 0 => false,
        _ => return Ok(None),
    };
    let (command, argument) = if inline {
        let Some(data) = callback["data"].as_str().filter(|d| d.len() <= 64) else {
            return Ok(None);
        };
        if callback["id"].as_str().is_none()
            || message["message_id"].as_i64().is_none()
            || message["from"]["is_bot"] != true
            || !message["from"]["username"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(&bot.username))
        {
            return Ok(None);
        }
        (data, "")
    } else {
        let Some(text) = message["text"].as_str().filter(|s| s.len() <= 256) else {
            return Ok(None);
        };
        let mut parts = text.split_whitespace();
        let first = parts.next().unwrap_or_default();
        if let Some(cmd) = first.strip_prefix('/') {
            let (name, who) = cmd.split_once('@').unwrap_or((cmd, ""));
            if !who.is_empty() && !who.eq_ignore_ascii_case(&bot.username) {
                return Ok(None);
            }
            (name, parts.next().unwrap_or_default())
        } else if private && pin(first) {
            ("start", first)
        } else {
            return Ok(None);
        }
    };
    let mut reply = Reply {
        chat,
        callback: callback["id"].as_str().map(str::to_owned),
        message: inline.then(|| message["message_id"].as_i64()).flatten(),
        language: bot.locale.clone(),
        command: command.into(),
        member: None,
        changed: false,
    };
    let member: Option<(String, String)> = sqlx::query_as(
        "SELECT id,locale FROM recipients WHERE channel=? AND chat=? AND actor=? AND approved",
    )
    .bind(&bot.id)
    .bind(chat)
    .bind(actor)
    .fetch_optional(&mut *db)
    .await?;
    let Some((id, language)) = member else {
        if command == "start" && !inline && pair(db, bot, message, chat, actor, argument).await? {
            reply.command = "pending".into();
            reply.changed = true;
        } else if private || inline || command == "start" {
            reply.command = "denied".into();
        } else {
            return Ok(None);
        }
        return Ok(Some(reply));
    };
    reply.language = language;
    if let Some(event) = command
        .strip_prefix("ack:")
        .and_then(|e| e.parse::<i64>().ok())
        .filter(|_| inline)
    {
        let result=sqlx::query("UPDATE events SET acknowledged=1 WHERE id=? AND ended IS NULL AND NOT acknowledged
            AND EXISTS (SELECT 1 FROM telegram_messages WHERE recipient=? AND event=? AND message=?)")
            .bind(event).bind(&id).bind(event).bind(reply.message).execute(&mut *db).await?;
        reply.changed = result.rows_affected() > 0;
        reply.command = if reply.changed {
            "acknowledged"
        } else {
            "inactive"
        }
        .into();
    } else if matches!(command, "mute" | "unmute" | "muteHour") {
        let until = if command == "unmute" {
            0
        } else {
            now() + 3600000
        };
        sqlx::query("UPDATE recipients SET muted_until=? WHERE id=?")
            .bind(until)
            .bind(&id)
            .execute(&mut *db)
            .await?;
        reply.command = if command == "muteHour" {
            "muted"
        } else {
            "alerts"
        }
        .into();
        reply.changed = true;
    } else if command == "server" && !argument.is_empty() {
        reply.command = format!("server:{argument}");
    }
    reply.member = Some(id);
    Ok(Some(reply))
}

impl Reply {
    pub(super) async fn respond(&self, app: &App, bot: &Bot, api: &BotApi<'_>) -> ApiResult<()> {
        if self.changed {
            app.changed("notifications", &bot.id);
            app.notify();
        }
        let ru = self.language == "ru";
        let text = match self.command.as_str() {
            "denied" => {
                if ru {
                    "Для подключения отправьте /start и одноразовый код владельца."
                } else {
                    "Send /start followed by your one-time code to request access."
                }
            }
            "pending" => {
                if ru {
                    "Дождитесь подтверждения владельцем."
                } else {
                    "Awaiting owner approval."
                }
            }
            "acknowledged" => {
                if ru {
                    "Инцидент подтверждён."
                } else {
                    "Incident acknowledged."
                }
            }
            "muted" => {
                if ru {
                    "Уведомления отключены на час."
                } else {
                    "Muted for one hour."
                }
            }
            "inactive" => {
                if ru {
                    "Действие недоступно."
                } else {
                    "Action unavailable."
                }
            }
            _ => "EngiCloud",
        };
        if let Some(callback) = &self.callback {
            api.call(
                "answerCallbackQuery",
                &json!({"callback_query_id":callback,"text":text}),
            )
            .await?;
            if self.member.is_none()
                || matches!(self.command.as_str(), "muted" | "acknowledged" | "inactive")
            {
                return Ok(());
            }
        }
        let mut body = if let Some(id) = &self.member {
            let view = views::render(app, self.chat, id, ru, &self.command)
                .await
                .map_err(|_| SendError::temporary("internal"))?;
            if delivery::authorized(app, id).await? != (self.chat, bot.revision) {
                return Err(SendError::permanent("revoked"));
            }
            view
        } else {
            content(self.chat, text, vec![])
        };
        let method = if let Some(message) = self.message {
            body["message_id"] = json!(message);
            body.as_object_mut()
                .expect("outbound message")
                .remove("protect_content");
            "editMessageText"
        } else {
            "sendMessage"
        };
        api.call(method, &body).await?;
        Ok(())
    }
}
