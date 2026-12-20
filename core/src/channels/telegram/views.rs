//! Commands expose an explicit subset of live data. Never forward a report,
//! channel configuration, address, free-form comment or command argument.
use super::*;
use chrono::TimeZone;
use delivery::{content, key, link};
const PAGE: usize = 6;
type Keys = Vec<Vec<Value>>;
struct View<'a> {
    ru: bool,
    prefs: Value,
    member: &'a str,
    lines: Vec<String>,
    keys: Keys,
}

impl View<'_> {
    fn t(&self, en: &'static str, ru: &'static str) -> &'static str {
        if self.ru {
            ru
        } else {
            en
        }
    }
    fn timestamp(&self, at: i64) -> String {
        let tz = self.prefs["timezone"]
            .as_str()
            .and_then(|s| s.parse::<chrono_tz::Tz>().ok())
            .unwrap_or(chrono_tz::UTC);
        tz.timestamp_millis_opt(at)
            .single()
            .map(|d| d.format("%d.%m.%Y %H:%M %Z").to_string())
            .unwrap_or_else(|| "—".into())
    }
    fn asset(&self, name: &str, index: usize) -> String {
        if self.prefs["privacy"] == true {
            format!("••• #{}", index + 1)
        } else {
            safe_name(name)
        }
    }
    fn number(&self, x: Option<f64>, unit: &str) -> String {
        x.map_or_else(
            || "—".into(),
            |n| {
                let value = format!("{n:.2}{unit}");
                if self.ru {
                    value.replace('.', ",")
                } else {
                    value
                }
            },
        )
    }
    fn status(&self, s: &str) -> &'static str {
        match s {
            "up" | "online" => self.t("Online", "Доступен"),
            "offline" | "down" => self.t("Offline", "Недоступен"),
            "critical" => self.t("Critical", "Критический"),
            "slow" => self.t("Slow", "Замедление"),
            "warning" => self.t("Warning", "Предупреждение"),
            "maintenance" => self.t("Maintenance", "Обслуживание"),
            "paused" => self.t("Paused", "Пауза"),
            _ => self.t("Unknown", "Нет данных"),
        }
    }
    fn link(&mut self, title: &str, path: &str) {
        if let Some(root) = notifications::dashboard() {
            self.keys.push(vec![link(title, format!("{root}{path}"))]);
        }
    }
    fn next(&mut self, section: &str, page: usize, more: bool) {
        if page == 0 && !more {
            return;
        }
        let mut buttons = Vec::new();
        if page > 0 {
            buttons.push(key("‹", &format!("{section}:{}", page - 1)));
        }
        buttons.push(key(&(page + 1).to_string(), &format!("{section}:{page}")));
        if more {
            buttons.push(key("›", &format!("{section}:{}", page + 1)));
        }
        self.keys.push(buttons);
    }
    fn help(&mut self) {
        self.lines
            .push(self.t("EngiCloud commands", "Команды EngiCloud").into());
        for (name, en, ru) in [
            ("start", "Main menu", "Главное меню"),
            ("help", "Command list", "Список команд"),
            (
                "status",
                "Infrastructure status",
                "Состояние инфраструктуры",
            ),
            ("servers", "Server list", "Список серверов"),
            ("server", "Select a server", "Выбор сервера"),
            ("incidents", "Open incidents", "Открытые инциденты"),
            (
                "monitors",
                "Site and service checks",
                "Проверки сайтов и служб",
            ),
            ("traffic", "Traffic this month", "Трафик за месяц"),
            ("uptime", "30-day availability", "Доступность за 30 дней"),
            ("alerts", "Notification settings", "Настройки уведомлений"),
            ("mute", "Mute for one hour", "Тишина на один час"),
            ("unmute", "Resume notifications", "Включить уведомления"),
            ("version", "Component versions", "Версии компонентов"),
        ] {
            self.lines.push(format!("/{name} · {}", self.t(en, ru)));
        }
    }
    async fn overview(&mut self, app: &App) -> Result<()> {
        let (fresh, total): (i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE updated>=? AND offline IS NULL),count(*) FROM servers",
        )
        .bind(now() - 30000)
        .fetch_one(&app.db)
        .await?;
        let (up,monitors):(i64,i64)=sqlx::query_as("SELECT count(*) FILTER (WHERE status IN ('up','slow') AND
             EXISTS(SELECT 1 FROM monitor_spans WHERE monitor=m.id AND end>?)),count(*) FROM monitors m")
            .bind(now()).fetch_one(&app.db).await?;
        let (critical,events):(i64,i64)=sqlx::query_as("SELECT count(*) FILTER (WHERE severity='critical'),count(*) FROM events WHERE ended IS NULL")
            .fetch_one(&app.db).await?;
        self.lines.extend([
            "EngiCloud".into(),
            format!(
                "{} · {fresh}/{total}",
                self.t("Reporting servers", "Серверы со свежими данными")
            ),
            format!(
                "{} · {up}/{monitors}",
                self.t("Monitors up", "Доступные мониторы")
            ),
            format!(
                "{} · {events}",
                self.t("Open incidents", "Открытые инциденты")
            ),
            format!("{} · {critical}", self.t("Critical", "Критические")),
        ]);
        self.keys.extend([
            vec![
                key(self.t("Servers", "Серверы"), "servers"),
                key(self.t("Monitors", "Мониторы"), "monitors"),
            ],
            vec![
                key(self.t("Incidents", "Инциденты"), "incidents"),
                key(self.t("Notifications", "Уведомления"), "alerts"),
            ],
            vec![
                key(self.t("Traffic", "Трафик"), "traffic"),
                key(self.t("Availability", "Доступность"), "uptime"),
            ],
            vec![
                key(self.t("Versions", "Версии"), "version"),
                key(self.t("Help", "Помощь"), "help"),
            ],
        ]);
        self.link(self.t("Open dashboard", "Открыть панель"), "");
        Ok(())
    }
    async fn servers(&mut self, app: &App, topic: &str, arg: &str, page: usize) -> Result<()> {
        // Reuse the panel's maintenance precedence and stale agent rules.
        let state = nodes::state(State(app.clone())).await?.0;
        let servers = state["servers"].as_array().ok_or(INTERNAL)?;
        if topic == "server" && !arg.is_empty() {
            if let Some((i, node)) = servers.iter().enumerate().find(|(_, s)| {
                s["id"] == arg || (self.prefs["privacy"] != true && s["name"] == arg)
            }) {
                let report = &state["metrics"][i];
                self.lines
                    .push(self.asset(node["name"].as_str().unwrap_or_default(), i));
                self.lines.push(
                    self.status(node["status"].as_str().unwrap_or_default())
                        .to_owned(),
                );
                for (title, k) in [
                    ("CPU", "cpu"),
                    ("RAM", "memory"),
                    (self.t("Disk", "Диск"), "disk"),
                ] {
                    self.lines.push(format!(
                        "{title} · {}",
                        self.number(report[k].as_f64(), "%")
                    ));
                }
                if let Some(at) = node["lastReportAt"].as_i64().filter(|n| *n > 0) {
                    self.lines.push(format!(
                        "{} · {}",
                        self.t("Last report", "Последние данные"),
                        self.timestamp(at)
                    ));
                }
                if let Some(id) = node["id"].as_str() {
                    self.link(
                        self.t("Open server", "Открыть сервер"),
                        &format!("servers/{id}"),
                    );
                }
                self.keys.push(vec![key(
                    self.t("Servers", "Серверы"),
                    &format!("servers:{}", i / PAGE),
                )]);
            } else {
                self.lines
                    .push(self.t("Server not found", "Сервер не найден").into());
            }
            return Ok(());
        }
        self.lines.push(
            match topic {
                "traffic" => self.t("Traffic this month · RX / TX", "Трафик за месяц · RX / TX"),
                "version" => self.t("Agent versions", "Версии агентов"),
                _ => self.t("Servers", "Серверы"),
            }
            .to_owned(),
        );
        if topic == "version" {
            self.lines.insert(
                0,
                format!(
                    "Core {} · {} {}",
                    env!("CARGO_PKG_VERSION"),
                    self.t("protocol", "протокол"),
                    engicloud_protocol::PROTOCOL
                ),
            );
        }
        for (i, node) in servers.iter().enumerate().skip(page * PAGE).take(PAGE) {
            let report = &state["metrics"][i];
            let title = self.asset(node["name"].as_str().unwrap_or_default(), i);
            let status = match topic {
                "traffic" => {
                    let gb = |key: &str| {
                        self.number(
                            report["month"][key].as_f64().map(|n| n / 1000.),
                            self.t(" GB", " ГБ"),
                        )
                    };
                    format!("{} / {}", gb("rx"), gb("tx"))
                }
                "version" => report["system"]["agent"]
                    .as_str()
                    .filter(|v| {
                        !v.is_empty()
                            && v.len() <= 32
                            && v.bytes()
                                .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'v' | b'-'))
                    })
                    .unwrap_or("—")
                    .to_owned(),
                _ => self
                    .status(node["status"].as_str().unwrap_or_default())
                    .into(),
            };
            self.lines.push(format!("{title} · {status}"));
            if let Some(id) = node["id"].as_str() {
                self.keys.push(vec![key(&title, &format!("server:{id}"))]);
            }
        }
        if servers.is_empty() {
            self.lines.push(self.t("No servers", "Нет серверов").into());
        }
        let route = if topic == "server" { "servers" } else { topic };
        self.next(route, page, servers.len() > (page + 1) * PAGE);
        Ok(())
    }

    async fn monitors(&mut self, app: &App, page: usize) -> Result<()> {
        let rows=sqlx::query("SELECT id,json_extract(config,'$.name') AS name,response,
            CASE WHEN status IN ('maintenance','paused') OR EXISTS(SELECT 1 FROM monitor_spans WHERE monitor=m.id AND end>?)
                THEN status ELSE 'unknown' END AS status FROM monitors m ORDER BY rowid LIMIT ? OFFSET ?")
            .bind(now()).bind((PAGE+1) as i64).bind((page*PAGE) as i64).fetch_all(&app.db).await?;
        self.lines.push(self.t("Monitors", "Мониторы").into());
        for (i, row) in rows.iter().take(PAGE).enumerate() {
            let title = self.asset(row.get("name"), page * PAGE + i);
            let status = self.status(row.get("status"));
            let ms = row
                .get::<Option<i64>, _>("response")
                .map_or_else(String::new, |v| format!(" · {v} {}", self.t("ms", "мс")));
            self.lines.push(format!("{title} · {status}{ms}"));
            self.link(&title, &format!("monitors/{}", row.get::<&str, _>("id")));
        }
        if rows.is_empty() {
            self.lines
                .push(self.t("No monitors", "Нет мониторов").into());
        }
        self.next("monitors", page, rows.len() > PAGE);
        Ok(())
    }

    async fn incidents(&mut self, app: &App, page: usize) -> Result<()> {
        let rows=sqlx::query("SELECT e.id,e.type,e.started,e.severity,e.acknowledged,coalesce(s.name,e.label,'EngiCloud') AS name
            FROM events e LEFT JOIN servers s ON s.id=e.server WHERE e.ended IS NULL ORDER BY e.severity='critical' DESC,e.started DESC,e.id DESC LIMIT ? OFFSET ?")
            .bind((PAGE+1) as i64).bind((page*PAGE) as i64).fetch_all(&app.db).await?;
        self.lines
            .push(self.t("Open incidents", "Открытые инциденты").into());
        for (i, row) in rows.iter().take(PAGE).enumerate() {
            let name = self.asset(row.get("name"), page * PAGE + i);
            let id = row.get::<i64, _>("id");
            let status = if row.get::<bool, _>("acknowledged") {
                "✓"
            } else if row.get::<&str, _>("severity") == "critical" {
                "🔴"
            } else {
                "🟡"
            };
            self.lines.push(format!(
                "{status} #{id} · {name}\n{} · {}",
                notifications::label(row.get("type"), self.ru),
                self.timestamp(row.get("started"))
            ));
            self.link(
                &format!("#{id} · {name}"),
                &format!("incidents?incident={id}"),
            );
        }
        if rows.is_empty() {
            self.lines.push(
                self.t("No open incidents", "Открытых инцидентов нет")
                    .into(),
            );
        }
        self.next("incidents", page, rows.len() > PAGE);
        Ok(())
    }

    async fn uptime(&mut self, app: &App) -> Result<()> {
        let query = serde_json::from_value(json!({"days":30}))?;
        let servers = availability::get(State(app.clone()), Query(query)).await?.0;
        let end = now();
        let (observed, down) = monitors::summary(&app.db, end - 30 * DAY, end).await?;
        let uptime = (observed > 0).then(|| 100. * (observed - down) as f64 / observed as f64);
        self.lines.extend([
            self.t("30-day availability", "Доступность за 30 дней")
                .into(),
            format!(
                "{} · {}",
                self.t("Servers", "Серверы"),
                self.number(servers["percent"].as_f64(), "%")
            ),
            format!(
                "{} · {}",
                self.t("Monitors", "Мониторы"),
                self.number(uptime, "%")
            ),
        ]);
        Ok(())
    }

    async fn alerts(&mut self, app: &App) -> Result<()> {
        let row = sqlx::query(
            "SELECT muted_until,events,severities FROM recipients WHERE id=? AND approved",
        )
        .bind(self.member)
        .fetch_one(&app.db)
        .await?;
        let until = row.get::<i64, _>("muted_until");
        if until > now() {
            self.lines.push(format!(
                "{} · {}",
                self.t("Muted until", "Тишина до"),
                self.timestamp(until)
            ));
            self.keys.push(vec![key(
                self.t("Unmute", "Включить уведомления"),
                "unmute",
            )]);
        } else {
            self.lines.push(
                self.t("Notifications enabled", "Уведомления включены")
                    .into(),
            );
            self.keys
                .push(vec![key(self.t("Mute 1 h", "Тишина на 1 ч"), "mute")]);
        }
        for (label, column) in [
            (self.t("Severity", "Важность"), "severities"),
            (self.t("Events", "События"), "events"),
        ] {
            let values: Vec<String> = serde_json::from_str(row.get(column))?;
            let display = if values.is_empty() {
                self.t("All", "Все").to_owned()
            } else {
                values
                    .iter()
                    .map(|key| match key.as_str() {
                        "warning" | "critical" => self.status(key),
                        "info" => self.t("Information", "Информация"),
                        _ => notifications::label(key, self.ru),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            self.lines.push(format!("{label} · {display}"));
        }
        self.link(
            self.t("Notification settings", "Настройки уведомлений"),
            "notifications?section=channels",
        );
        Ok(())
    }
}

pub(super) async fn render(
    app: &App,
    chat: i64,
    member: &str,
    ru: bool,
    command: &str,
) -> Result<Value> {
    let prefs = {
        let mut db = app.db.acquire().await?;
        metrics::settings(&mut db).await?
    };
    let mut view = View {
        ru,
        prefs,
        member,
        lines: vec![],
        keys: vec![],
    };
    let (topic, arg) = command.split_once(':').unwrap_or((command, ""));
    let page = if topic == "server" {
        0
    } else {
        arg.parse::<usize>().unwrap_or(0).min(100000)
    };
    match topic {
        "start" | "status" => view.overview(app).await?,
        "servers" | "server" | "version" | "traffic" => view.servers(app, topic, arg, page).await?,
        "incidents" => view.incidents(app, page).await?,
        "monitors" => view.monitors(app, page).await?,
        "uptime" => view.uptime(app).await?,
        "alerts" => view.alerts(app).await?,
        _ => view.help(),
    }
    if !matches!(topic, "start" | "status") {
        view.keys
            .push(vec![key(view.t("Main menu", "Главное меню"), "status")]);
    }
    Ok(content(chat, &view.lines.join("\n"), view.keys))
}
