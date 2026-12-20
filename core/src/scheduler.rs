//! Each worker owns its timers. Dropping the set cancels pending network jobs.
//! The persistent delivery queue recovers interrupted claims on the next boot.
use super::*;
use tokio::{task::JoinSet, time::sleep};

pub async fn recover(app: &App) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE deliveries SET status='retrying',grouped=NULL,due=? WHERE status='sending'",
    )
    .bind(now())
    .execute(&app.db)
    .await?;
    Ok(())
}

pub async fn start(app: &App) -> anyhow::Result<JoinSet<()>> {
    maintenance::reconcile(app, now())
        .await
        .map_err(|_| anyhow::anyhow!("maintenance initialization failed"))?;
    monitors::reevaluate(app).await?;
    recover(app).await?;
    let mut workers = JoinSet::new();
    workers.spawn(storage::schedule(app.clone()));
    workers.spawn(monitors::run(app.clone()));
    workers.spawn(channels::poll(app.clone()));
    workers.spawn(notifications::run(app.clone()));
    workers.spawn(reports::run(app.clone()));
    let db = app.db.clone();
    workers.spawn(async move {
        loop {
            let wait = match history::aggregate(&db, now()).await {
                Ok(true) => Duration::from_millis(20),
                Ok(false) => Duration::from_secs(5),
                Err(_) => {
                    eprintln!("History aggregation failed");
                    Duration::from_secs(30)
                }
            };
            sleep(wait).await;
        }
    });
    let app = app.clone();
    workers.spawn(async move {
        let mut ticks = 0;
        loop {
            if maintenance::reconcile(&app, now()).await.is_err() {
                eprintln!("Schedule refresh failed")
            }
            if ticks % 5 == 0 {
                if let Err(e) = nodes::sweep(&app, ticks == 0).await {
                    eprintln!("cleanup: {e:?}")
                }
                app.provision.expire().await;
            }
            if ticks == 0 && prune(&app.db, now()).await.is_err() {
                eprintln!("Retention pass failed")
            }
            sleep(Duration::from_secs(1)).await;
            ticks = (ticks + 1) % 3600;
        }
    });
    Ok(workers)
}

async fn prune(db: &SqlitePool, at: i64) -> sqlx::Result<()> {
    monitors::prune(db, at).await?;
    services::prune(db, at).await?;
    for (query,days) in [
        ("DELETE FROM deliveries WHERE finished<?",90),
        ("DELETE FROM planned WHERE end<?",365),
        ("DELETE FROM windows WHERE json_extract(config,'$.repeat')='once' AND json_extract(config,'$.end')<?",365),
        ("DELETE FROM pair_codes WHERE expires<?",0),
        ("DELETE FROM recipients WHERE NOT approved AND expires<?",0)
    ]{
        sqlx::query(query).bind(at-days*DAY).execute(db).await?;
    }
    Ok(())
}
