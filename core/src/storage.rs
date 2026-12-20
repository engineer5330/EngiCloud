use super::*;
use anyhow::{ensure, Context};
use nix::sys::statvfs::statvfs;
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags,
};
use std::{
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Instant,
};

pub struct Health {
    pub reports: AtomicU64,
    pub errors: AtomicU64,
    started: Instant,
    backup_ok: AtomicBool,
    policy: Policy,
}
#[derive(Clone, Copy)]
struct Policy {
    hours: u64,
    days: u64,
    limit: u64,
    reserve: u64,
    budget: u64,
}
impl Policy {
    fn load() -> anyhow::Result<Self> {
        fn value(key: &str, default: u64, max: u64) -> anyhow::Result<u64> {
            let Some(s) = env::var_os(key) else {
                return Ok(default);
            };
            let n = s
                .to_string_lossy()
                .parse::<u64>()
                .with_context(|| format!("invalid {key}"))?;
            ensure!((1..=max).contains(&n), "invalid {key}");
            Ok(n)
        }
        Ok(Self {
            hours: value("ENGICLOUD_BACKUP_HOURS", 24, 24 * 365)?,
            days: value("ENGICLOUD_BACKUP_DAYS", 7, 3650)?,
            limit: value("ENGICLOUD_BACKUP_LIMIT", 7, 365)?,
            reserve: value("ENGICLOUD_BACKUP_RESERVE_MB", 512, 10_000_000)? * 1_000_000,
            budget: value("ENGICLOUD_BACKUP_MAX_MB", 10_000, 100_000_000)? * 1_000_000,
        })
    }
}
impl Health {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            reports: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            started: Instant::now(),
            backup_ok: AtomicBool::new(true),
            policy: Policy::load()?,
        })
    }
}
fn size(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}
fn free(dir: &Path) -> anyhow::Result<u64> {
    let v = statvfs(dir)?;
    Ok(v.blocks_available().saturating_mul(v.fragment_size()))
}
fn inventory(dir: &Path) -> std::io::Result<Vec<(i64, PathBuf, u64)>> {
    let mut list = vec![];
    if !dir.try_exists()? {
        return Ok(list);
    }
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if !e.file_type()?.is_file() {
            continue;
        }
        let name = e.file_name();
        let Some(t) = name
            .to_str()
            .and_then(|s| s.strip_prefix("core-"))
            .and_then(|s| s.strip_suffix(".sqlite3"))
            .filter(|s| s.len() == 13)
            .and_then(|s| s.parse::<i64>().ok())
        else {
            continue;
        };
        list.push((t, e.path(), e.metadata()?.len()));
    }
    list.sort_by_key(|item| item.0);
    Ok(list)
}

fn copy(source: &Connection, target: &Path, reserve: u64) -> anyhow::Result<()> {
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(target)?;
    let mut dest = Connection::open(target)?;
    {
        let handle = Backup::new(source, &mut dest)?;
        let begin = Instant::now();
        loop {
            ensure!(
                begin.elapsed() < Duration::from_secs(1800),
                "backup timed out"
            );
            ensure!(free(target)? > reserve, "insufficient reserve");
            match handle.step(256)? {
                StepResult::Done => break,
                StepResult::More => std::thread::yield_now(),
                _ => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
    let result: String = dest.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(result == "ok", "integrity check failed");
    ensure!(
        !dest.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "foreign key check failed"
    );
    dest.close().map_err(|(_, e)| e)?;
    Ok(())
}
fn backup(root: &Path, p: Policy, at: i64, force: bool) -> anyhow::Result<()> {
    let dir = root.join("backups");
    if !dir.try_exists()? {
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
    }
    let metadata = dir.symlink_metadata()?;
    ensure!(
        metadata.is_dir() && metadata.permissions().mode() & 0o077 == 0,
        "private backup directory required"
    );
    let mut old = inventory(&dir)?;
    if !force
        && old
            .last()
            .is_some_and(|(t, _, _)| at - t < (p.hours * 3_600_000) as i64)
    {
        return Ok(());
    }
    let db =
        Connection::open_with_flags(root.join("core.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    // Pin one WAL snapshot. Continuous reports must not restart the entire
    // copy after each chunk of 256 pages.
    db.execute_batch("BEGIN")?;
    let bytes: u64 = db.query_row(
        "SELECT page_count*page_size FROM pragma_page_count,pragma_page_size",
        [],
        |r| r.get(0),
    )?;
    ensure!(
        bytes <= p.budget && free(&dir)? > p.reserve + 2 * bytes,
        "insufficient space for backup and restore"
    );
    let temp = dir.join(format!(".snapshot-{at}"));
    let restore = dir.join(format!(".verify-{at}"));
    let path = dir.join(format!("core-{at}.sqlite3"));
    let result = (|| -> anyhow::Result<()> {
        copy(&db, &temp, p.reserve)?;
        db.execute_batch("COMMIT")?;
        ensure!(size(&temp) <= p.budget, "backup exceeds budget");
        let saved = Connection::open_with_flags(&temp, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        copy(&saved, &restore, p.reserve)?;
        drop(saved);
        fs::File::open(&temp)?.sync_all()?;
        fs::rename(&temp, &path)?;
        fs::File::open(&dir)?.sync_all()?;
        Ok(())
    })();
    // No previous good snapshot is removed before successful validation.
    for candidate in [&temp, &restore] {
        for suffix in ["", "-shm", "-wal", "-journal"] {
            let mut name = candidate.as_os_str().to_owned();
            name.push(suffix);
            if let Err(e) = fs::remove_file(name) {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(e.into());
                }
            }
        }
    }
    result?;
    let mut used = size(&path);
    let mut retained = 1;
    while let Some((t, file, len)) = old.pop() {
        if retained >= p.limit || at - t > DAY * p.days as i64 || used + len > p.budget {
            fs::remove_file(file)?;
        } else {
            retained += 1;
            used += len;
        }
    }
    Ok(())
}
pub async fn protect_upgrade(root: PathBuf, health: &Health) -> anyhow::Result<()> {
    let policy = health.policy;
    tokio::task::spawn_blocking(move || backup(&root, policy, now(), true)).await?
}
pub async fn schedule(app: App) {
    loop {
        let root = app.setup.with_file_name(".");
        let policy = app.health.policy;
        let ok = matches!(
            tokio::task::spawn_blocking(move || backup(&root, policy, now(), false)).await,
            Ok(Ok(()))
        );
        if !ok {
            eprintln!("SQLite backup or restore verification failed");
        }
        app.health.backup_ok.store(ok, Ordering::Relaxed);
        let sql = if ok {
            "UPDATE events SET ended=? WHERE source='backup' AND ended IS NULL"
        } else {
            "INSERT OR IGNORE INTO events(source,type,severity,started) VALUES('backup','backup','critical',?)"
        };
        if sqlx::query(sql)
            .bind(now())
            .execute(&app.db)
            .await
            .is_ok_and(|r| r.rows_affected() > 0)
        {
            app.notify()
        }

        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}
pub async fn diagnostics(State(app): State<App>) -> Result<Json<Value>> {
    let health = &app.health;
    let policy = health.policy;
    let result: std::result::Result<(i64, i64), _> = sqlx::query_as(
        "SELECT COUNT(*),COUNT(*) FILTER(WHERE updated>=? AND offline IS NULL) FROM servers",
    )
    .bind(now() - 30_000)
    .fetch_one(&app.db)
    .await;
    let ok = result.is_ok();
    let (registered, active) = result.unwrap_or_default();
    let dir = app.setup.with_file_name("backups");
    let list = inventory(&dir);
    let backup_ok = list.is_ok() && health.backup_ok.load(Ordering::Relaxed);
    let copies = list.unwrap_or_default();
    Ok(Json(json!({
        "version":env!("CARGO_PKG_VERSION"),"agentVersion":env!("CARGO_PKG_VERSION"),
        "uptime":health.started.elapsed().as_millis(),"databaseOk":ok,
        "databaseBytes":size(&app.setup.with_file_name("core.sqlite3")),
        "walBytes":size(&app.setup.with_file_name("core.sqlite3-wal")),
        "backupBytes":copies.iter().map(|v|v.2).sum::<u64>(),"lastBackup":copies.last().map(|v|v.0),
        "backupOk":backup_ok,"backupIntervalHours":policy.hours,"backupLimit":policy.limit,
        "backupRetentionDays":policy.days,"registered":registered,"active":active,"unavailable":registered-active,
        "reports":health.reports.load(Ordering::Relaxed),"errors":health.errors.load(Ordering::Relaxed)
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn populated_upgrade_preserves_identity_history_and_verifies_wal_restore() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("core.sqlite3");
        let at = now();
        let settings=json!({"locale":"ru","cpu":84,"setupProfiles":[{"name":"saved","profile":{"updates":true}}]}).to_string();
        let password = secret();
        let hash = secret();
        let session = secret();
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
            .unwrap();
        db.execute_batch(include_str!("../tests/fixtures/v0_3.sql"))
            .unwrap();
        db.execute(
            "INSERT INTO owner VALUES(1,'owner@example.org',?,?)",
            [&password, &settings],
        )
        .unwrap();
        db.execute("INSERT INTO sessions VALUES(?,?)", (&session, at + DAY))
            .unwrap();
        db.execute(
            "INSERT INTO servers VALUES('node','one',?,'{}','{}',?,?,NULL,5)",
            (&hash, at - DAY, at),
        )
        .unwrap();
        db.execute_batch("INSERT INTO invitations VALUES('digest','pending','{}',10000);
            INSERT INTO samples VALUES('node',123,12,13,14,15,16,17,18,19,20);
            INSERT INTO traffic VALUES('node',123,15,16);
            INSERT INTO events VALUES(31,'node','disk','warning',123,234,90,1);
            INSERT INTO ssh_hosts VALUES('192.0.2.1','pinned');
            INSERT INTO setup_jobs VALUES('job','192.0.2.1','one','node',0,123,234,'{\"status\":\"done\"}');").unwrap();
        db.execute(
            "UPDATE servers SET offline=?1,updated=?1 WHERE id='node'",
            [at - 45000],
        )
        .unwrap();
        assert!(size(&dir.path().join("core.sqlite3-wal")) > 0);
        // Leave the previous connection open: copying just the main file would miss these rows.
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        let folder = dir.path().join("backups");
        let copies = inventory(&folder).unwrap();
        assert_eq!(copies.len(), 1);
        let check = |source: &Path, version: i64| {
            let c = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let scalar = |sql| c.query_row::<i64, _, _>(sql, [], |r| r.get(0)).unwrap();
            assert_eq!(scalar("PRAGMA user_version"), version);
            assert_eq!(
                scalar("SELECT count(*) FROM samples WHERE server='node' AND time=123 AND cpu=12"),
                1
            );
            assert_eq!(
                scalar("SELECT count(*) FROM traffic WHERE server='node' AND rx=15 AND tx=16"),
                1
            );
            assert_eq!(
                scalar("SELECT count(*) FROM events WHERE id=31 AND acknowledged=1 AND value=90"),
                1
            );
            assert_eq!(scalar("SELECT count(*) FROM setup_jobs WHERE id='job' AND json_extract(report,'$.status')='done'"),1);
            assert_eq!(
                scalar("SELECT count(*) FROM ssh_hosts WHERE fingerprint='pinned'"),
                1
            );
            assert_eq!(
                scalar("SELECT count(*) FROM invitations WHERE id='pending'"),
                1
            );
            assert!(c.prepare("SELECT 1 FROM owner WHERE email='owner@example.org' AND password=? AND settings=?").unwrap().exists([&password,&settings]).unwrap());
            assert!(c
                .prepare("SELECT 1 FROM servers WHERE id='node' AND digest=?")
                .unwrap()
                .exists([&hash])
                .unwrap());
            assert!(c
                .prepare("SELECT 1 FROM sessions WHERE digest=?")
                .unwrap()
                .exists([&session])
                .unwrap());
        };
        check(&copies[0].1, 0);
        let start: i64 =
            sqlx::query_scalar("SELECT started FROM availability_intervals WHERE kind='offline'")
                .fetch_one(&app.db)
                .await
                .unwrap();
        assert_eq!(start, at - 15000);
        sqlx::query("UPDATE servers SET updated=?,offline=NULL WHERE id='node'")
            .bind(at)
            .execute(&app.db)
            .await
            .unwrap();
        let duration: i64 = sqlx::query_scalar(
            "SELECT ended-started FROM availability_intervals WHERE kind='offline'",
        )
        .fetch_one(&app.db)
        .await
        .unwrap();
        assert_eq!(duration, 15000);
        check(&path, 40);
        app.db.close().await;
        drop(db);
        let app = App::open(dir.path().into(), secret()).await.unwrap();
        check(&path, 40);
        let mut policy = Policy {
            hours: 1,
            days: 1,
            limit: 2,
            reserve: 1000,
            budget: 10_000_000,
        };
        let stamp = copies[0].0;
        backup(dir.path(), policy, stamp + 1000, false).unwrap();
        assert_eq!(inventory(&folder).unwrap().len(), 1);
        for index in 1..=2 {
            backup(dir.path(), policy, stamp + index * 3_600_000, false).unwrap();
        }
        let copies = inventory(&folder).unwrap();
        assert_eq!(copies.len(), 2);
        check(&copies[1].1, 40);
        policy.budget = 1;
        assert!(backup(dir.path(), policy, stamp + DAY * 2, false).is_err());
        assert_eq!(inventory(&folder).unwrap(), copies);
        policy.budget = 10_000_000;
        backup(dir.path(), policy, stamp + DAY * 2, false).unwrap();
        assert_eq!(inventory(&folder).unwrap().len(), 1);
        app.db.close().await;
    }
}
