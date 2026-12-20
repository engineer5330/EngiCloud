use super::{
    model::*,
    worker::{Action, Pipe},
    Review,
};
use crate::{nodes, now, App};
use sqlx::Row;
use tokio::time::{sleep, timeout, Duration, Instant};

pub async fn recover(app: &App) -> anyhow::Result<()> {
    let rows = sqlx::query("SELECT report FROM setup_jobs WHERE active=1")
        .fetch_all(&app.db)
        .await?;
    for row in rows {
        let mut job: Job = serde_json::from_str(row.get("report"))?;
        job.status = Status::Failed;
        job.problem = Some(if job.restore_by.is_some() {
            job.cause.get_or_insert(Problem::Interrupted);
            Problem::Unknown
        } else {
            Problem::Interrupted
        });
        job.reconcile(app)
            .await
            .map_err(|_| anyhow::anyhow!("could not reconcile setup invitation"))?;
        job.save(app)
            .await
            .map_err(|_| anyhow::anyhow!("failed to recover setup job"))?;
    }
    Ok(())
}

pub(super) async fn start(app: App, review: Review) -> Outcome<Job> {
    let plan = review.plan;
    let mut tx = app.db.begin_with("BEGIN IMMEDIATE").await?;
    let address = plan.target.addr().to_string();
    let pin: Option<String> =
        sqlx::query_scalar("SELECT fingerprint FROM ssh_hosts WHERE address=?")
            .bind(&address)
            .fetch_optional(&mut *tx)
            .await?;
    if pin.as_deref() != Some(&plan.fingerprint) {
        return Err(Problem::HostChanged);
    }
    // A second preview of the same machine may still be pending when a
    // previous attempt finishes. Require a fresh host-key check for a retry,
    // including when the other attempt used a different port or address.
    let superseded = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM setup_jobs
         WHERE active=0 AND updated>? AND (address=? OR json_extract(report,'$.plan.fingerprint')=?))",
    )
    .bind(review.checked_at)
    .bind(&address)
    .bind(&plan.fingerprint)
    .fetch_one(&mut *tx)
    .await?;
    if superseded {
        return Err(Problem::Expired);
    }
    let server: Option<String> = sqlx::query_scalar("SELECT id FROM servers WHERE name=?")
        .bind(&plan.name)
        .fetch_optional(&mut *tx)
        .await?;
    if server != plan.server_id {
        return Err(Problem::NameConflict);
    }
    let at = now();
    let job = Job {
        plan,
        status: Status::Running,
        current: Step::Check,
        completed: vec![],
        durations: Default::default(),
        reboot_required: None,
        problem: None,
        cause: None,
        started: at,
        updated: at,
        restore_by: None,
        result: None,
    };
    sqlx::query("INSERT INTO setup_jobs(id,address,name,server,active,started,updated,report) VALUES(?,?,?,?,1,?,?,?)")
        .bind(&job.plan.id).bind(address).bind(&job.plan.name).bind(&job.plan.server_id)
        .bind(at).bind(at).bind(serde_json::to_string(&job)?).execute(&mut *tx).await?;
    if let Some(id) = &job.plan.server_id {
        nodes::close_incidents(&mut tx, id, at).await?;
    }
    tx.commit().await?;
    app.notify();
    let mut run = job.clone();
    tokio::spawn(async move {
        let mut pipe = review.pipe;
        let mut step_started = Instant::now();
        let outcome = timeout(
            Duration::from_secs(5400),
            run.execute(&app, &mut pipe, &review.inspection, &mut step_started),
        )
        .await;
        // An interrupted request leaves a frame outstanding. Do not interpret
        // its response as a successful restore on the same stream.
        let timed_out = outcome.is_err();
        let outcome = outcome.unwrap_or(Err(Problem::Timeout));
        match outcome {
            Ok(()) => run.status = Status::Done,
            Err(problem) => {
                run.durations
                    .insert(run.current, step_started.elapsed().as_millis() as u64);
                run.problem = Some(problem);
                if run.restore_by.is_some() {
                    run.cause = Some(problem);
                    if timed_out {
                        run.problem = Some(Problem::Unknown);
                    } else {
                        run.restore(&app, &mut pipe, &review.inspection).await;
                    }
                } else if !timed_out
                    && matches!(
                        run.current,
                        Step::Agent | Step::Finish | Step::Docker | Step::Updates
                    )
                {
                    // A package or registration step may have made partial
                    // progress. Show only what we can still verify.
                    if let Ok(Ok(report)) = timeout(Duration::from_secs(20), pipe.inspect()).await {
                        run.reboot_required = Some(report.facts.reboot);
                        run.result = Some(report.facts);
                    }
                }
                run.status = Status::Failed;
                if run.reconcile(&app).await.is_err() && run.restore_by.is_none() {
                    run.problem = Some(Problem::Internal);
                }
            }
        }
        if run.save(&app).await.is_err() {
            sleep(Duration::from_secs(2)).await;
            if run.save(&app).await.is_err() {
                eprintln!("Failed to save final VPS setup status");
            }
        }
    });
    Ok(job)
}

impl Job {
    async fn save(&mut self, app: &App) -> Outcome<()> {
        self.updated = now();
        let active = matches!(self.status, Status::Running | Status::Restoring);
        sqlx::query("UPDATE setup_jobs SET report=?,server=?,active=?,updated=? WHERE id=?")
            .bind(serde_json::to_string(self)?)
            .bind(&self.plan.server_id)
            .bind(active)
            .bind(self.updated)
            .bind(&self.plan.id)
            .execute(&app.db)
            .await?;
        app.notify();
        Ok(())
    }

    async fn execute(
        &mut self,
        app: &App,
        pipe: &mut Pipe,
        before: &Inspection,
        step_started: &mut Instant,
    ) -> Outcome<()> {
        let profile = self.plan.profile.clone();
        let mode = self.plan.firewall_mode.ok_or(Problem::Invalid)?;
        let id = self.plan.id.clone();
        let port = before.facts.ssh_port;
        for step in self.plan.steps.clone() {
            self.current = step;
            *step_started = Instant::now();
            self.save(app).await?;
            if matches!(step, Step::Firewall | Step::Hardening) && self.restore_by.is_none() {
                pipe.perform(Action::Arm {
                    id: id.clone(),
                    firewall: profile.firewall,
                    mode,
                    proof: before.firewall_hash.clone(),
                    hardening: profile.harden(),
                    listeners: before.facts.listeners.clone(),
                })
                .await?;
                self.restore_by = Some(now() + 240_000);
                self.save(app).await?;
            }
            match step {
                Step::Check => {
                    if !pipe.inspect().await?.fits_plan(before) {
                        return Err(Problem::Changed);
                    }
                }
                Step::Updates => {
                    pipe.perform(Action::Updates).await?;
                    let check = pipe.inspect().await?;
                    self.reboot_required = Some(check.facts.reboot);
                    if check.pending || check.agent_hash != before.agent_hash {
                        return Err(Problem::Changed);
                    }
                    if !check.facts.updates_enabled || check.facts.update_conflict {
                        return Err(Problem::Packages);
                    }
                }
                Step::Docker => pipe.perform(Action::Docker).await?,
                Step::Firewall => {
                    pipe.perform(Action::Firewall {
                        id: id.clone(),
                        rules: profile.rules.clone(),
                        mode,
                        port,
                    })
                    .await?
                }
                Step::Hardening => {
                    pipe.perform(Action::Hardening {
                        id: id.clone(),
                        password: profile.disable_password,
                        root: profile.disable_root,
                    })
                    .await?
                }
                Step::Verify => {
                    pipe.perform(Action::Reconnect).await?;
                    let check = pipe.inspect().await?;
                    if !check.pending
                        || check.facts.ssh_port != port
                        || check.agent_hash != before.agent_hash
                    {
                        return Err(Problem::Access);
                    }
                    self.verify_policy(&check.facts)?;
                    pipe.perform(Action::Commit { id: id.clone() }).await?;
                    self.restore_by = None;
                }
                Step::Agent => self.enroll(app, pipe).await?,
                Step::Finish => {
                    let report = pipe.inspect().await?;
                    self.reboot_required = Some(report.facts.reboot);
                    if report.pending {
                        return Err(Problem::Unknown);
                    }
                    self.verify_policy(&report.facts)?;
                    if profile.updates && !report.facts.updates_enabled {
                        return Err(Problem::Packages);
                    }
                    if profile.docker
                        && (report.facts.docker.is_empty() || report.facts.compose.is_empty())
                    {
                        return Err(Problem::Docker);
                    }
                    let active: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM servers
                            WHERE id=? AND digest=? AND updated>? AND offline IS NULL)",
                    )
                    .bind(&self.plan.server_id)
                    .bind(&report.agent_hash)
                    .bind(now() - 30_000)
                    .fetch_one(&app.db)
                    .await?;
                    if !report.facts.agent || !active {
                        return Err(Problem::Agent);
                    }
                    self.result = Some(report.facts);
                }
            }
            self.durations
                .insert(step, step_started.elapsed().as_millis() as u64);
            self.completed.push(step);
        }
        Ok(())
    }
    fn verify_policy(&self, f: &Facts) -> Outcome<()> {
        let profile = &self.plan.profile;
        if (profile.harden() && f.ssh_conflict)
            || (profile.disable_root && !f.root_disabled)
            || (profile.disable_password && !f.password_disabled)
        {
            return Err(Problem::Access);
        }
        if self.plan.profile.firewall
            && (!f.ufw
                || f.firewall_conflict
                || f.network_conflict
                || f.rules != self.plan.profile.rules
                || (!f.docker.is_empty() && !f.docker_guard))
        {
            return Err(Problem::Firewall);
        }
        Ok(())
    }

    async fn enroll(&mut self, app: &App, pipe: &mut Pipe) -> Outcome<()> {
        let mut invite = nodes::issue_for(app, self.plan.info.clone(), Some(&self.plan.id))
            .await
            .map_err(|_| Problem::Agent)?;
        let id = invite["id"].as_str().ok_or(Problem::Agent)?.to_owned();
        let serde_json::Value::String(token) = invite["token"].take() else {
            return Err(Problem::Agent);
        };
        let result = pipe
            .perform(Action::Agent {
                token: token.into(),
                sha256: app.installer.clone(),
            })
            .await;
        // An installer can fail after registration. Link the partial job to that node
        // so a retry cannot create a second one. Revoke any unused invitation.
        self.reconcile(app).await?;
        if self.plan.server_id.is_some() {
            self.save(app).await?;
        }
        result?;
        if self.plan.server_id.is_none() {
            return Err(Problem::Agent);
        }
        // Enrollment, historical samples and retries do not advance this
        // counter. Two distinct live reports prove the service keeps running.
        for _ in 0..30 {
            if sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM servers s JOIN agent_activity a ON a.server=s.id
                    WHERE s.id=? AND a.reports>=2 AND s.updated>s.since
                    AND s.updated>? AND s.offline IS NULL)",
            )
            .bind(&id)
            .bind(now() - 30_000)
            .fetch_one(&app.db)
            .await?
            {
                return Ok(());
            }
            sleep(Duration::from_secs(1)).await;
        }
        Err(Problem::Agent)
    }

    async fn reconcile(&mut self, app: &App) -> Outcome<()> {
        if self.plan.server_id.is_none() {
            sqlx::query("DELETE FROM invitations WHERE id=?")
                .bind(&self.plan.id)
                .execute(&app.db)
                .await?;
            self.plan.server_id = sqlx::query_scalar("SELECT id FROM servers WHERE id=?")
                .bind(&self.plan.id)
                .fetch_optional(&app.db)
                .await?;
        }
        Ok(())
    }

    async fn restore(&mut self, app: &App, pipe: &mut Pipe, before: &Inspection) {
        self.status = Status::Restoring;
        let _ = self.save(app).await;
        let id = self.plan.id.clone();
        let restored = pipe.perform(Action::Restore { id }).await.is_ok();
        // If the first connection was lost, the independent timer on the VPS
        // must finish before we can establish whether access came back.
        if !restored {
            let ms = (self.restore_by.unwrap_or_default() - now() + 5000).clamp(0, 245_000);
            sleep(Duration::from_millis(ms as u64)).await;
        }
        let verified = async {
            pipe.perform(Action::Reconnect).await?;
            let check = pipe.inspect().await?;
            let f = check.facts;
            if check.pending
                || check.access_hash != before.access_hash
                || check.agent_hash != before.agent_hash
                || f.ssh_port != self.plan.facts.ssh_port
                || f.password_disabled != before.facts.password_disabled
                || f.root_disabled != before.facts.root_disabled
                || f.ssh_conflict != before.facts.ssh_conflict
                || f.ufw != self.plan.facts.ufw
                || f.firewall_conflict != self.plan.facts.firewall_conflict
                || f.firewall_audit != before.facts.firewall_audit
                || f.docker_guard != self.plan.facts.docker_guard
                || f.rules != self.plan.facts.rules
            {
                return Err(Problem::Unknown);
            }
            Ok(f)
        }
        .await;
        if let Ok(f) = verified {
            self.problem = Some(Problem::Restored);
            self.restore_by = None;
            self.reboot_required = Some(f.reboot);
            self.result = Some(f);
        } else {
            self.problem = Some(Problem::Unknown);
        }
    }
}
