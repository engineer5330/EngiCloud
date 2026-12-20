// Store only the billing inputs. With a late sample B between A and C, replace
// the edge A->C (credited at C) by A->B and B->C in their respective buckets.
use super::*;
use serde::Serialize;
use std::collections::BTreeMap;
type Bytes = (u64, u64);

#[derive(Serialize, Deserialize)]
struct Counters {
    boot: Option<String>,
    uptime: u64,
    total: Bytes,
    devices: Option<BTreeMap<String, Bytes>>,
}
impl From<&Report> for Counters {
    fn from(r: &Report) -> Self {
        let devices = r.interfaces.iter().any(|n| n.counted.is_some()).then(|| {
            r.interfaces
                .iter()
                .filter(|n| n.counted == Some(true))
                .filter_map(|n| {
                    Some((
                        format!("{}:{}", n.if_index.unwrap_or_default(), n.name),
                        (n.rx_bytes?, n.tx_bytes?),
                    ))
                })
                .collect()
        });
        Self {
            boot: r.boot_id.clone(),
            uptime: r.uptime,
            total: (r.rx_bytes, r.tx_bytes),
            devices,
        }
    }
}
fn change((a, b): Bytes, (c, d): Bytes) -> (f64, f64) {
    (
        c.saturating_sub(a) as f64 / 1e6,
        d.saturating_sub(b) as f64 / 1e6,
    )
}
fn delta(a: Option<&Counters>, b: &Counters) -> (f64, f64) {
    let Some(a) = a else { return (0., 0.) };
    if b.uptime < a.uptime || matches!((&a.boot,&b.boot),(Some(x),Some(y)) if x!=y) {
        return (0., 0.);
    }
    match (&a.devices, &b.devices) {
        (Some(old), Some(new)) => new
            .iter()
            .filter_map(|(name, &current)| old.get(name).map(|&prev| change(prev, current)))
            .fold((0., 0.), |(x, y), (dx, dy)| (x + dx, y + dy)),
        (None, None) => change(a.total, b.total),
        // The scope of legacy counters cannot be matched to a new interface set.
        _ => (0., 0.),
    }
}
async fn credit(
    db: &mut SqliteConnection,
    id: &str,
    time: i64,
    (rx, tx): (f64, f64),
) -> Result<()> {
    if rx == 0. && tx == 0. {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO traffic VALUES(?,?,?,?) ON CONFLICT(server,time)
        DO UPDATE SET rx=MAX(0,rx+excluded.rx),tx=MAX(0,tx+excluded.tx)",
    )
    .bind(id)
    .bind(time / 900_000 * 900_000)
    .bind(rx)
    .bind(tx)
    .execute(db)
    .await?;
    Ok(())
}
pub async fn store(
    db: &mut SqliteConnection,
    id: &str,
    at: i64,
    r: &Report,
    previous: Option<&Report>,
) -> Result<()> {
    let current = Counters::from(r);
    let prior: Option<String> = sqlx::query_scalar(
        "SELECT data FROM counters WHERE server=? AND time<? ORDER BY time DESC LIMIT 1",
    )
    .bind(id)
    .bind(at)
    .fetch_optional(&mut *db)
    .await?;
    let prior = prior
        .map(|v| serde_json::from_str(&v))
        .transpose()?
        .or_else(|| {
            previous
                .filter(|p| p.sampled_at.is_none_or(|x| x < at))
                .map(Counters::from)
        });
    let next: Option<(i64, String)> = sqlx::query_as(
        "SELECT time,data FROM counters WHERE server=? AND time>? ORDER BY time LIMIT 1",
    )
    .bind(id)
    .bind(at)
    .fetch_optional(&mut *db)
    .await?;
    if let Some((time, data)) = next {
        let next = serde_json::from_str(&data)?;
        let old = delta(prior.as_ref(), &next);
        let new = delta(Some(&current), &next);
        credit(db, id, time, (new.0 - old.0, new.1 - old.1)).await?;
    }
    credit(db, id, at, delta(prior.as_ref(), &current)).await?;
    sqlx::query("INSERT INTO counters VALUES(?,?,?)")
        .bind(id)
        .bind(at)
        .bind(serde_json::to_string(&current)?)
        .execute(db)
        .await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_reboot_and_interface_churn() {
        let mut a = Counters {
            uptime: 10,
            boot: Some("a".into()),
            total: (0, 0),
            devices: None,
        };
        let mut b = Counters {
            uptime: 20,
            boot: Some("a".into()),
            total: (0, 0),
            devices: None,
        };
        a.devices = Some(BTreeMap::from([
            ("eth0".into(), (1_000_000, 3)),
            ("eth1".into(), (4, 5)),
        ]));
        b.devices = Some(BTreeMap::from([
            ("eth0".into(), (2_000_000, 1)),
            ("eth2".into(), (90_000_000, 5)),
        ]));
        assert_eq!(delta(Some(&a), &b), (1., 0.));
        b.boot = Some("new".into());
        assert_eq!(delta(Some(&a), &b), (0., 0.));
        b.boot = None;
        b.uptime = 1;
        assert_eq!(delta(Some(&a), &b), (0., 0.));
    }
}
