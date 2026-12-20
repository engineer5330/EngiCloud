use super::*;
use chrono::TimeZone;

pub(crate) fn label(key: &str, ru: bool) -> &str {
    let titles = match key {
        "cpu" => ("High CPU usage", "Высокая загрузка CPU"),
        "memory" => ("High RAM usage", "Высокий расход RAM"),
        "swap" => ("High swap usage", "Высокий расход Swap"),
        "disk" => ("Low disk space", "Мало места на диске"),
        "inodes" => ("Low inode count", "Заканчиваются inode"),
        "pressure" => ("Resource pressure", "Давление на ресурсы"),
        "oom" => ("Out of memory", "Нехватка памяти"),
        "ioWait" => ("High I/O wait", "Долгое ожидание ввода-вывода"),
        "steal" => ("High CPU steal", "Высокий CPU Steal"),
        "load" => ("High load average", "Высокая средняя нагрузка"),
        "forecast" => ("Traffic forecast", "Прогноз расхода трафика"),
        "traffic" => ("Traffic limit", "Лимит трафика"),
        "reboot" => ("Server reboot", "Перезагрузка сервера"),
        "offline" => ("No agent reports", "Нет данных от агента"),
        "http" => ("HTTP error", "Ошибка HTTP"),
        "tcp" => ("TCP connection failed", "Ошибка подключения TCP"),
        "tls" => ("TLS error", "Ошибка TLS"),
        "dns" => ("DNS error", "Ошибка DNS"),
        "monitorDown" => ("Unavailable", "Ресурс недоступен"),
        "certificate" => ("Certificate expiry", "Истечение сертификата"),
        "heartbeat" => ("Heartbeat missed", "Сигнал Heartbeat пропущен"),
        "slow" => ("Slow response", "Долгий ответ"),
        "serviceStopped" => ("Service stopped", "Служба остановлена"),
        "serviceFailed" => ("Service failed", "Ошибка службы"),
        "serviceRestart" => ("Service restarted", "Перезапуск службы"),
        "serviceFrequent" => ("Repeated restarts", "Частые перезапуски"),
        "serviceAutostart" => ("Autostart disabled", "Автозапуск отключён"),
        "delivery" => ("Delivery failure", "Ошибка доставки"),
        "backup" => ("Backup failed", "Ошибка резервного копирования"),
        "setup" => ("VPS setup failed", "Ошибка настройки VPS"),
        _ => return key,
    };
    if ru {
        titles.1
    } else {
        titles.0
    }
}

pub(super) fn message(v: &Value, phase: &str, locale: &str, zone: &str) -> String {
    let ru = locale == "ru";
    let tr = |en: &'static str, local: &'static str| if ru { local } else { en };
    if phase == "test" {
        return tr(
            "EngiCloud · Test notification",
            "EngiCloud · Проверка уведомлений",
        )
        .into();
    }
    if phase == "summary" {
        return format!(
            "{} · {}",
            tr("Missed during quiet hours", "Пропущено за тихие часы"),
            v["count"]
        );
    }
    if matches!(phase, "daily" | "weekly") {
        return reports::render(v, locale);
    }
    let kind = v["eventType"].as_str().unwrap_or_default();
    let title = match phase {
        "resolved" => tr("🟢 Recovered", "🟢 Работа восстановлена"),
        "reminder" => tr("⏱ Unacknowledged incident", "⏱ Инцидент не подтверждён"),
        _ if v["severity"] == "critical" => tr("🔴 Critical incident", "🔴 Критический инцидент"),
        _ if v["severity"] == "warning" => tr("🟡 Warning", "🟡 Предупреждение"),
        _ => tr("🔵 Information", "🔵 Информация"),
    };
    let mut lines = vec![title.to_owned(), label(kind, ru).to_owned()];
    if let Some(count) = v["groupCount"].as_i64() {
        lines.push(format!(
            "{} · {count}",
            tr("Affected resources", "Затронуто ресурсов")
        ))
    }
    for k in ["name", "host", "serverName", "country", "city", "resource"] {
        if let Some(s) = v[k].as_str() {
            lines.push(s.chars().take(120).collect())
        }
    }
    let unit = match kind {
        "certificate" => tr(" days", " дн."),
        "slow" => tr(" ms", " мс"),
        "cpu" | "memory" | "swap" | "disk" | "inodes" | "pressure" | "ioWait" | "steal"
        | "load" | "traffic" | "forecast" => "%",
        _ => "",
    };
    for (key, caption) in [
        ("value", tr("Value", "Значение")),
        ("peak", tr("Peak", "Максимум")),
        ("threshold", tr("Threshold", "Порог")),
    ] {
        if let Some(x) = v[key].as_f64() {
            let mut n = if x.fract() == 0. {
                format!("{x:.0}")
            } else {
                format!("{x:.1}")
            };
            if ru {
                n = n.replace('.', ",")
            }
            lines.push(format!("{caption} · {n}{unit}"))
        }
    }
    if let Some(count) = v["failures"].as_i64().filter(|n| *n > 0) {
        lines.push(format!(
            "{} · {count}",
            tr("Consecutive failures", "Ошибок подряд")
        ));
    }
    if let Some(duration) = v["duration"].as_i64() {
        lines.push(format!(
            "{} · {} {} {} {}",
            tr("Duration", "Длительность"),
            duration / 60000,
            tr("min", "мин"),
            duration / 1000 % 60,
            tr("s", "с")
        ));
    }
    let tz = zone.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    for (key, caption) in [
        (
            "lastSuccess",
            tr("Last success", "Последняя успешная проверка"),
        ),
        ("started", tr("Started", "Начало")),
        ("timestamp", tr("Recovered", "Восстановление")),
    ] {
        if key == "timestamp" && phase != "resolved" {
            continue;
        }
        if let Some(t) = v[key]
            .as_i64()
            .and_then(|at| tz.timestamp_millis_opt(at).single())
        {
            lines.push(format!("{caption} · {}", t.format("%Y-%m-%d %H:%M:%S %Z")))
        }
    }
    if let (Some(base), Some(id)) = (v["dashboardUrl"].as_str(), v["incidentId"].as_str()) {
        lines.push(format!("{base}incidents?incident={id}"))
    }
    lines.join("\n")
}
