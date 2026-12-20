use super::*;
use chrono::{Datelike, TimeZone, Timelike};
use chrono_tz::Tz;

pub fn filters_valid(events: &[String], severities: &[String]) -> bool {
    events.len() <= 64
        && events
            .iter()
            .all(|v| !v.is_empty() && v.len() <= 64 && v.bytes().all(|c| c.is_ascii_alphanumeric()))
        && severities.len() <= 3
        && severities
            .iter()
            .all(|v| matches!(v.as_str(), "info" | "warning" | "critical"))
}
pub fn matches(list: &[String], value: &str) -> bool {
    list.is_empty() || list.iter().any(|item| item == value)
}
pub fn minute(time: &str) -> Option<u32> {
    let (hour, min) = time.split_once(':')?;
    let (h, m) = (hour.parse::<u32>().ok()?, min.parse::<u32>().ok()?);
    (hour.len() == 2 && min.len() == 2 && h < 24 && m < 60).then_some(h * 60 + m)
}
fn valid_time(days: &[u32], start: &str, end: &str, zone: &str) -> bool {
    days.len() <= 7
        && days.iter().all(|d| (1..=7).contains(d))
        && minute(start).is_some()
        && minute(end).is_some()
        && zone.parse::<Tz>().is_ok()
}
fn within(days: &[u32], start: &str, end: &str, zone: &str, at: i64) -> bool {
    let (Some(a), Some(b), Ok(tz)) = (minute(start), minute(end), zone.parse::<Tz>()) else {
        return false;
    };
    let Some(local) = tz.timestamp_millis_opt(at).single() else {
        return false;
    };
    let m = local.hour() * 60 + local.minute();
    let mut day = local.weekday().number_from_monday();
    if a > b && m < b {
        day = (day + 5) % 7 + 1
    }
    (days.is_empty() || days.contains(&day))
        && if a < b {
            (a..b).contains(&m)
        } else {
            m >= a || m < b
        }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Quiet {
    pub enabled: bool,
    start: String,
    end: String,
    days: Vec<u32>,
    timezone: String,
    critical_bypass: bool,
    pub summary: bool,
}
impl Quiet {
    pub fn active(&self, severity: &str, at: i64) -> bool {
        self.enabled
            && !(self.critical_bypass && severity == "critical")
            && within(&self.days, &self.start, &self.end, &self.timezone, at)
    }
}
pub async fn quiet(db: &mut SqliteConnection) -> Result<Quiet> {
    let data: Option<String> = sqlx::query_scalar("SELECT config FROM quiet")
        .fetch_optional(db)
        .await?;
    Ok(if let Some(raw) = data {
        serde_json::from_str(&raw)?
    } else {
        Quiet {
            start: "22:00".into(),
            end: "07:00".into(),
            timezone: "UTC".into(),
            critical_bypass: true,
            summary: true,
            ..Default::default()
        }
    })
}
pub async fn get_quiet(State(app): State<App>) -> Result<Json<Quiet>> {
    Ok(Json(quiet(&mut *app.db.acquire().await?).await?))
}
pub async fn save_quiet(State(app): State<App>, Json(item): Json<Quiet>) -> Result<StatusCode> {
    if !valid_time(&item.days, &item.start, &item.end, &item.timezone) {
        return Err(BAD);
    }
    sqlx::query("INSERT OR REPLACE INTO quiet VALUES(1,?)")
        .bind(serde_json::to_string(&item)?)
        .execute(&app.db)
        .await?;
    app.changed("notifications", "");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Rule {
    pub id: String,
    name: String,
    pub enabled: bool,
    #[serde(rename = "override")]
    pub specific: bool,
    servers: Vec<String>,
    monitors: Vec<String>,
    services: Vec<String>,
    tags: Vec<String>,
    country: String,
    provider: String,
    events: Vec<String>,
    severities: Vec<String>,
    days: Vec<u32>,
    start: String,
    end: String,
    timezone: String,
    pub channels: Vec<String>,
    pub recipients: Vec<String>,
    pub delay_sec: i64,
    pub reminders: Vec<i64>,
    pub escalate_channels: Vec<String>,
    escalate_after: i64,
}
impl Rule {
    pub fn times<'a>(&'a self, channel: &str) -> impl Iterator<Item = i64> + 'a {
        let direct = self.channels.iter().any(|c| c == channel);
        let additional = self.escalate_channels.iter().any(|c| c == channel);
        self.reminders
            .iter()
            .copied()
            .filter(move |time| direct || (additional && *time >= self.escalate_after))
    }
    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.len() <= 160
            && filters_valid(&self.events, &self.severities)
            && valid_time(&self.days, &self.start, &self.end, &self.timezone)
            && self.channels.len() <= 32
            && !self.channels.is_empty()
            && self.escalate_channels.len() <= 32
            && self.recipients.len() <= 128
            && (0..=86400).contains(&self.delay_sec)
            && (self.escalate_after == 0 || self.reminders.contains(&self.escalate_after))
            && self.reminders.len() <= 8
            && self
                .reminders
                .iter()
                .all(|r| (self.delay_sec + 1..=604800).contains(r))
            && self.reminders.windows(2).all(|pair| pair[0] < pair[1])
    }
    pub fn accepts(&self, event: &Event, at: i64) -> bool {
        let cfg = &event.config;
        self.enabled
            && matches(&self.servers, &event.server)
            && matches(&self.monitors, &event.monitor)
            && (self.services.is_empty()
                || event.source == "service" && matches(&self.services, &event.resource))
            && (self.country.is_empty() || cfg["country"] == self.country)
            && (self.provider.is_empty() || cfg["provider"] == self.provider)
            && (self.tags.is_empty()
                || cfg["tags"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|tag| self.tags.iter().any(|s| tag == s))))
            && matches(&self.events, &event.kind)
            && matches(&self.severities, &event.severity)
            && within(&self.days, &self.start, &self.end, &self.timezone, at)
    }
}

pub async fn all(db: &mut SqliteConnection) -> Result<Vec<Rule>> {
    sqlx::query_scalar::<_, String>("SELECT config FROM notification_rules ORDER BY rowid")
        .fetch_all(db)
        .await?
        .iter()
        .map(|s| Ok(serde_json::from_str(s)?))
        .collect()
}
pub async fn list(State(app): State<App>) -> Result<Json<Vec<Rule>>> {
    Ok(Json(all(&mut *app.db.acquire().await?).await?))
}
pub async fn create(State(app): State<App>, Json(mut rule): Json<Rule>) -> Result<Json<Value>> {
    rule.id = secret()[..24].to_string();
    if !rule.valid() {
        return Err(BAD);
    }
    sqlx::query("INSERT INTO notification_rules SELECT ?,? WHERE (SELECT count(*) FROM notification_rules)<128 RETURNING id").bind(&rule.id).bind(serde_json::to_string(&rule)?).fetch_one(&app.db).await?;
    app.changed("notifications", "");
    Ok(Json(json!({"id":rule.id})))
}
pub async fn edit(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(mut rule): Json<Rule>,
) -> Result<Json<Value>> {
    rule.id = id;
    if !rule.valid() {
        return Err(BAD);
    }
    sqlx::query("UPDATE notification_rules SET config=? WHERE id=? RETURNING id")
        .bind(serde_json::to_string(&rule)?)
        .bind(&rule.id)
        .fetch_one(&app.db)
        .await?;
    app.changed("notifications", "");
    Ok(Json(json!({"id":rule.id})))
}
pub async fn remove(State(app): State<App>, Path(id): Path<String>) -> Result<StatusCode> {
    let mut db = app.db.begin_with("BEGIN IMMEDIATE").await?;
    if sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM monitors WHERE json_extract(config,'$.ruleId')=?)",
    )
    .bind(&id)
    .fetch_one(&mut *db)
    .await?
    {
        return Err(Failure(StatusCode::CONFLICT));
    }
    sqlx::query("DELETE FROM notification_rules WHERE id=? RETURNING id")
        .bind(id)
        .fetch_one(&mut *db)
        .await?;
    db.commit().await?;
    app.changed("notifications", "");
    Ok(StatusCode::NO_CONTENT)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escalation_can_start_with_a_later_reminder() {
        let rule = Rule {
            channels: vec!["first".into()],
            escalate_channels: vec!["second".into()],
            reminders: vec![900, 1800, 3600],
            escalate_after: 1800,
            ..Default::default()
        };
        assert_eq!(rule.times("first").collect::<Vec<_>>(), [900, 1800, 3600]);
        assert_eq!(rule.times("second").collect::<Vec<_>>(), [1800, 3600]);
        assert!(rule.times("other").next().is_none());
    }
    #[test]
    fn overnight_uses_previous_weekday() {
        let at = chrono::DateTime::parse_from_rfc3339("2026-03-10T02:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert!(within(&[1], "22:00", "07:00", "UTC", at));
        assert!(!within(&[2], "22:00", "07:00", "UTC", at));
        assert!(!within(&[1], "22:00", "07:00", "UTC", at + 5 * 3600000));
        assert!(minute("24:00").is_none());
    }
}
