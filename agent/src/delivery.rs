mod services;
use crate::{
    now,
    queue::{Packet, Queue},
};
use anyhow::{ensure, Context, Result};
use engicloud_protocol::{Compatibility, MAX_BATCH, PROTOCOL, SERVICES_HEADER};
use std::{
    io::Read,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub struct Core {
    pub client: ureq::Agent,
    pub api: String,
    pub key: String,
}

impl Core {
    pub fn check(&self) -> Result<()> {
        let response = self
            .client
            .get(&format!("{}/agent/protocol", self.api))
            .call()
            .map_err(|_| anyhow::anyhow!("Core protocol unavailable"))?;
        ensure!(response.status() == 200, "Core protocol unavailable");
        let data: Compatibility = serde_json::from_reader(response.into_reader().take(4096))
            .map_err(|_| anyhow::anyhow!("Invalid Core protocol response"))?;
        ensure!(data.protocol == PROTOCOL, "Incompatible Core protocol");
        let latest = version(&data.version).context("Invalid Core version")?;
        if Some(latest) > version(env!("CARGO_PKG_VERSION")) {
            eprintln!("Agent update available.");
        }
        Ok(())
    }

    fn post(&self, endpoint: &str, packet: &Packet, replay_pending: bool) -> (u16, Option<String>) {
        let mut request = self
            .client
            .post(&format!("{}/agent/{endpoint}", self.api))
            .set("X-EngiCloud-Agent", &self.key)
            .set("Content-Type", "application/json");
        if replay_pending {
            request = request.set("X-EngiCloud-Replay-Pending", "1");
        }
        match request.send_bytes(&packet.body) {
            Ok(r) => (r.status(), r.header(SERVICES_HEADER).map(str::to_owned)),
            Err(ureq::Error::Status(status, _)) => (status, None),
            Err(ureq::Error::Transport(_)) => (0, None),
        }
    }
}

fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let nums = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some(nums)
}

#[derive(Default)]
struct Backoff(u64);
impl Backoff {
    fn next(&mut self) -> Duration {
        self.0 = (self.0 * 2).clamp(5, 60);
        Duration::from_secs(self.0)
    }
}

struct Outbox {
    watch: services::Watch,
    queue: Queue,
    // A single replaceable slot. Previous samples survive in the outbox.
    latest: Option<Packet>,
    // Replay only strictly older samples after an acknowledged live report.
    before: i64,
}

impl Outbox {
    fn new(queue: Queue) -> Self {
        Self {
            queue,
            watch: Default::default(),
            latest: None,
            before: 0,
        }
    }
    fn stage(&mut self, packet: Packet) {
        if self.queue.save(&packet).is_err() {
            eprintln!("Could not persist sample. Attempting live delivery.");
        }
        self.latest = Some(packet);
    }

    fn complete(&mut self, packet: &Packet, live: bool, status: u16) -> Result<Action> {
        match status {
            204 => {
                self.queue.remove(&packet.times)?;
                if live {
                    self.before = packet.times[0];
                }
                Ok(Action::Done)
            }
            401 => Ok(Action::Stop),
            400 | 413 | 422 if packet.times.len() > 1 => Ok(Action::Split(packet.times.len() / 2)),
            400 | 413 | 422 => {
                eprintln!("Core rejected a sample. Check the system clock and agent version.");
                self.queue.remove(&packet.times)?;
                Ok(Action::Done)
            }
            426 => Ok(Action::Upgrade),
            _ => Ok(Action::Retry),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Action {
    Done,
    Stop,
    Split(usize),
    Upgrade,
    Retry,
}

type Shared = Arc<Mutex<Outbox>>;

fn send(core: &Core, outbox: &Shared, mut packet: Packet, live: bool) -> Action {
    let mut watch = if live {
        let mut watch = std::mem::take(&mut outbox.lock().unwrap().watch);
        watch.attach(&mut packet);
        Some(watch)
    } else {
        None
    };
    // Snapshot immediately before sending. Drop the lock before network I/O.
    let replay_pending = live && outbox.lock().unwrap().queue.has_before(packet.times[0]);
    let (status, selection) = core.post(
        if live { "report" } else { "batch" },
        &packet,
        replay_pending,
    );
    let mut out = outbox.lock().unwrap();
    if let Some(mut watch) = watch.take() {
        if status == 204 {
            watch.select(selection.as_deref());
        }
        out.watch = watch;
    }
    match out.complete(&packet, live, status) {
        Ok(Action::Stop) => {
            eprintln!("Agent key revoked. Stopping.");
            std::process::exit(77)
        }
        Ok(action) => action,
        Err(_) => {
            eprintln!("Could not remove local sample.");
            Action::Retry
        }
    }
}

fn read_backlog(outbox: &Shared, limit: usize) -> Result<Option<Packet>> {
    let plan = {
        let mut out = outbox.lock().unwrap();
        let before = out.before;
        out.queue.plan(before, now(), limit)?
    };
    let (packet, invalid) = plan.read()?;
    if !invalid.is_empty() {
        outbox.lock().unwrap().queue.remove(&invalid)?;
    }
    Ok(packet)
}

fn replay(core: Core, outbox: Shared) {
    let mut limit = MAX_BATCH;
    let mut backoff = Backoff::default();
    loop {
        thread::park();
        loop {
            let packet = match read_backlog(&outbox, limit) {
                Ok(Some(packet)) => packet,
                Ok(None) => break,
                Err(_) => {
                    eprintln!("Unable to read local queue.");
                    break;
                }
            };
            match send(&core, &outbox, packet, false) {
                Action::Done => {
                    limit = MAX_BATCH;
                    backoff = Backoff::default();
                }
                Action::Split(size) => limit = size,
                _ => {
                    // Requiring another live ACK also pauses catch-up while offline.
                    thread::sleep(backoff.next());
                    break;
                }
            }
            thread::sleep(Duration::from_millis(300));
        }
    }
}

fn stream(core: Core, outbox: Shared, replay: thread::Thread) {
    let mut probe = Instant::now();
    let mut retry = Backoff::default();
    loop {
        thread::park();
        if Instant::now() >= probe {
            if core.check().is_err() {
                eprintln!("Core unavailable or incompatible. Retaining samples.");
                thread::sleep(retry.next());
                continue;
            }
            probe = Instant::now() + Duration::from_secs(3600);
        }
        let packet = outbox.lock().unwrap().latest.take();
        let Some(packet) = packet else { continue };
        match send(&core, &outbox, packet, true) {
            Action::Done => {
                retry = Backoff::default();
                replay.unpark();
            }
            action => {
                if action == Action::Upgrade {
                    probe = Instant::now();
                }
                eprintln!("Could not submit metrics. Retrying with a fresh sample.");
                thread::sleep(retry.next());
            }
        }
    }
}

pub struct Delivery {
    outbox: Shared,
    live: JoinHandle<()>,
    replay: JoinHandle<()>,
}

impl Delivery {
    pub fn start(core: Core, queue: Queue) -> Self {
        let outbox = Arc::new(Mutex::new(Outbox::new(queue)));
        let backlog = outbox.clone();
        let secondary = core.clone();
        let replay = thread::spawn(move || replay(secondary, backlog));
        let wake = replay.thread().clone();
        let fresh = outbox.clone();
        let live = thread::spawn(move || stream(core, fresh, wake));
        Self {
            outbox,
            live,
            replay,
        }
    }
    pub fn submit(&self, packet: Packet) -> Result<()> {
        ensure!(
            !self.live.is_finished() && !self.replay.is_finished(),
            "delivery worker stopped"
        );
        self.outbox
            .lock()
            .ok()
            .context("outbox unavailable")?
            .stage(packet);
        self.live.thread().unpark();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engicloud_protocol::{Batch, Report, System, RETENTION_MS};
    use std::path::Path;

    fn open(path: &Path, at: i64) -> Outbox {
        Outbox::new(Queue::open(path, "https://core.invalid", "test", at).unwrap())
    }
    fn sample(time: i64) -> Packet {
        Packet::live(Report {
            protocol: Some(PROTOCOL),
            sampled_at: Some(time),
            cores: 1,
            ram: 1.,
            system: System {
                hostname: "test".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn offline_restart_lost_ack_and_concurrent_fresh_samples() {
        let dir = tempfile::tempdir().unwrap();
        let start = now() - 200_000;
        let mut out = open(dir.path(), start);
        for n in 0..34 {
            out.stage(sample(start + n * 5000));
        }
        let packet = out.latest.take().unwrap();
        assert_eq!(out.complete(&packet, true, 0).unwrap(), Action::Retry);
        drop(out);
        let mut out = open(dir.path(), start + 170_000);
        assert!(out.queue.batch(out.before, now(), 32).unwrap().is_none());
        let live = sample(start + 170_000);
        out.stage(live);
        let live = out.latest.take().unwrap();
        assert_eq!(out.complete(&live, true, 204).unwrap(), Action::Done);
        let batch = out.queue.batch(out.before, now(), 32).unwrap().unwrap();
        let parsed: Batch = serde_json::from_slice(&batch.body).unwrap();
        assert_eq!(parsed.samples.len(), 32);
        assert_eq!(parsed.samples[0].sampled_at, Some(start));
        for status in [0, 429, 503] {
            assert_eq!(out.complete(&batch, false, status).unwrap(), Action::Retry);
        }
        // A lost response repeats the same IDs; Core can safely deduplicate.
        let again = out.queue.batch(out.before, now(), 32).unwrap().unwrap();
        assert_eq!(again.body, batch.body);
        out.stage(sample(start + 175_000));
        let next = out.latest.take().unwrap();
        out.complete(&next, true, 204).unwrap();
        out.complete(&again, false, 204).unwrap();
        let last = out.queue.batch(out.before, now(), 32).unwrap().unwrap();
        assert_eq!(last.times, vec![start + 160_000, start + 165_000]);
        out.complete(&last, false, 204).unwrap();
        drop(out);
        assert!(open(dir.path(), now())
            .queue
            .batch(now(), now(), 32)
            .unwrap()
            .is_none());
    }

    #[test]
    fn loopback_connection_refused_then_live_replay_and_clear() {
        use nix::sys::socket::{
            bind, getsockname, listen, socket, AddressFamily, Backlog, SockFlag, SockType,
            SockaddrIn,
        };
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            os::fd::AsRawFd,
        };

        // Reserve one local port without listening until the first POST fails.
        let fd = socket(
            AddressFamily::Inet,
            SockType::Stream,
            SockFlag::empty(),
            None,
        )
        .unwrap();
        bind(fd.as_raw_fd(), &SockaddrIn::new(127, 0, 0, 1, 0)).unwrap();
        let addr: SockaddrIn = getsockname(fd.as_raw_fd()).unwrap();
        let core = Core {
            client: ureq::AgentBuilder::new()
                .try_proxy_from_env(false)
                .timeout(Duration::from_secs(3))
                .redirects(0)
                .build(),
            api: format!("http://{addr}"),
            key: "test".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let start = now() - 20_000;
        let out = Arc::new(Mutex::new(open(dir.path(), start)));
        let stage = |at| {
            let mut queue = out.lock().unwrap();
            queue.stage(sample(at));
            queue.latest.take().unwrap()
        };
        assert_eq!(send(&core, &out, stage(start), true), Action::Retry);

        listen(&fd, Backlog::new(4).unwrap()).unwrap();
        let listener = TcpListener::from(fd);
        let shared = out.clone();
        let server = thread::spawn(move || {
            for (endpoint, pending, at) in [
                ("report", true, start + 5000),
                ("batch", false, start),
                ("report", false, start + 10000),
                ("report", false, start + 15000),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert!(line.starts_with(&format!("POST /agent/{endpoint} ")));
                let mut flag = None;
                let mut bytes = 0;
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line.trim().is_empty() {
                        break;
                    }
                    let (name, v) = line.split_once(':').unwrap();
                    if name.eq_ignore_ascii_case("X-EngiCloud-Replay-Pending") {
                        assert!(flag.replace(v.trim().to_owned()).is_none());
                    } else if name.eq_ignore_ascii_case("Content-Length") {
                        bytes = v.trim().parse().unwrap();
                    }
                }
                assert_eq!(flag.as_deref(), pending.then_some("1"));
                let mut body = vec![0; bytes];
                reader.read_exact(&mut body).unwrap();
                let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let report = if endpoint == "batch" {
                    &value["samples"][0]
                } else {
                    &value
                };
                assert_eq!(report["sampledAt"].as_i64(), Some(at));
                assert!(shared.try_lock().is_ok());
                stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .unwrap();
            }
        });
        assert_eq!(send(&core, &out, stage(start + 5000), true), Action::Done);
        let replay = read_backlog(&out, MAX_BATCH).unwrap().unwrap();
        assert_eq!(send(&core, &out, replay, false), Action::Done);
        // A newer queued report must not mark the previous one as backlogged.
        let next = stage(start + 10000);
        let newer = stage(start + 15000);
        assert_eq!(send(&core, &out, next, true), Action::Done);
        assert_eq!(send(&core, &out, newer, true), Action::Done);
        server.join().unwrap();
        assert!(!out.lock().unwrap().queue.has_before(now()));
    }

    #[test]
    fn only_rejected_singleton_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let at = now();
        let mut out = open(dir.path(), at);
        for t in [at - 3, at - 2, at - 1] {
            out.stage(sample(t));
        }
        let all = out.queue.batch(at, at, 32).unwrap().unwrap();
        assert_eq!(out.complete(&all, false, 401).unwrap(), Action::Stop);
        assert_eq!(out.complete(&all, false, 426).unwrap(), Action::Upgrade);
        assert_eq!(out.complete(&all, false, 400).unwrap(), Action::Split(1));
        let first = out.queue.batch(at, at, 1).unwrap().unwrap();
        out.complete(&first, false, 400).unwrap();
        let good = out.queue.batch(at, at, 32).unwrap().unwrap();
        assert_eq!(good.times, vec![at - 2, at - 1]);
        assert!(out
            .queue
            .batch(at, at + RETENTION_MS, 32)
            .unwrap()
            .is_none());
    }

    #[test]
    fn retries_are_bounded_and_versions_are_numeric() {
        let mut delay = Backoff::default();
        assert_eq!(
            (0..6).map(|_| delay.next().as_secs()).collect::<Vec<_>>(),
            vec![5, 10, 20, 40, 60, 60]
        );
        assert!(version("0.10.0") > version("0.9.19"));
        assert!(version("0.3.1.bad").is_none());
    }
}
