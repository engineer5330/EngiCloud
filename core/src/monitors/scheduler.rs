//! A single scheduler owns all active probes. Durable deadlines are advanced
//! by the result transaction only. Dropping the JoinSet cancels remaining I/O.
use super::*;
use std::{collections::HashMap, time::Duration};
use tokio::task::{Id, JoinSet};
const CONCURRENCY: usize = 24;
const BATCH: usize = 12;
type Workers = JoinSet<crate::Result<()>>;

async fn dispatch(
    app: &App,
    workers: &mut Workers,
    busy: &mut HashMap<Id, String>,
) -> crate::Result<()> {
    // Missed beats are local work, so they never wait for a remote socket.
    for heartbeat in [true, false] {
        if !heartbeat && workers.len() >= CONCURRENCY {
            return Ok(());
        }
        let rows = sqlx::query(
            "SELECT id,config,revision,due FROM monitors
            WHERE due<=? AND (json_extract(config,'$.type')='heartbeat')=? ORDER BY due LIMIT ?",
        )
        .bind(now())
        .bind(heartbeat)
        .bind((BATCH + busy.len()) as i64)
        .fetch_all(&app.db)
        .await?;
        let mut launched = 0;
        for row in rows {
            let id: String = row.get("id");
            if busy.values().any(|name| name == &id) {
                continue;
            }
            let trigger = state::Trigger::Due(row.get("revision"), row.get("due"));
            if heartbeat {
                state::record(
                    app,
                    &id,
                    trigger,
                    Observation {
                        error: Some("missed"),
                        ..Default::default()
                    },
                )
                .await?;
            } else {
                let cfg: Config = serde_json::from_str(row.get("config"))?;
                let app = app.clone();
                let key = id.clone();
                let handle = workers.spawn(async move {
                    let result = probe::check(&cfg).await;
                    state::record(&app, &key, trigger, result).await
                });
                busy.insert(handle.id(), id);
            }
            launched += 1;
            if launched == BATCH || (!heartbeat && workers.len() >= CONCURRENCY) {
                break;
            }
        }
    }
    Ok(())
}
pub async fn run(app: App) {
    let mut workers = Workers::new();
    let mut busy = HashMap::new();
    let mut clock = tokio::time::interval(Duration::from_millis(250));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            Some(done)=workers.join_next_with_id(),if !workers.is_empty()=>{
                let key=match done{
                    Ok((key,outcome))=>{
                        if outcome.is_err(){eprintln!("Monitor result transaction failed");}
                        key
                    }
                    Err(e)=>{eprintln!("Monitor worker stopped");e.id()}
                };
                busy.remove(&key);
            }
            _=clock.tick()=>{
                if dispatch(&app,&mut workers,&mut busy).await.is_err(){
                    eprintln!("Monitor scheduling failed");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }
}
