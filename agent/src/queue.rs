//! Durable, bounded outbox. Only timestamps and byte counts stay in memory.
//! Requests are sent without holding the queue lock.
use anyhow::{ensure, Result};
use engicloud_protocol::{Report, BODY_LIMIT, MAX_BATCH, RETENTION_MS};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const MAX_FILES: usize = RETENTION_MS as usize / crate::INTERVAL.as_millis() as usize;
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SAMPLE: usize = BODY_LIMIT - br#"{"samples":[]}"#.len();

pub struct Packet {
    pub times: Vec<i64>,
    pub body: Vec<u8>,
}

impl Packet {
    pub fn live(mut report: Report) -> Result<Self> {
        let time = report
            .sampled_at
            .ok_or_else(|| anyhow::anyhow!("missing sample time"))?;
        loop {
            let body = serde_json::to_vec(&report)?;
            if body.len() <= MAX_SAMPLE {
                return Ok(Self {
                    times: vec![time],
                    body,
                });
            }
            // Highly populated hosts can exceed the transport ceiling. Preserve
            // host totals, counted adapters and root filesystem first.
            if report
                .interfaces
                .last()
                .is_some_and(|n| n.counted != Some(true))
            {
                report.interfaces.pop();
            } else if report.drives.len() > 1 {
                report.drives.pop();
            } else {
                anyhow::bail!("sample exceeds API body limit");
            }
        }
    }
}

pub struct Queue {
    dir: PathBuf,
    lock: File,
    owner: String,
    files: BTreeMap<i64, u64>,
    bytes: u64,
}

fn unlink(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

impl Queue {
    pub fn open(state: &Path, api: &str, key: &str, now: i64) -> Result<Self> {
        let dir = state.join("queue");
        if !dir.exists() {
            fs::DirBuilder::new().mode(0o700).create(&dir)?;
        }
        let meta = dir.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.mode() & 0o077 == 0,
            "unprotected queue"
        );
        let lock = File::open(&dir)?;
        lock.try_lock()?;
        unlink(&dir.join(".writing"))?;
        // Never replay data across a new enrollment or a change of origin.
        let digest = Sha256::new()
            .chain_update(api)
            .chain_update([0])
            .chain_update(key)
            .finalize();
        let mut q = Self {
            dir,
            lock,
            owner: format!("{digest:x}"),
            files: BTreeMap::new(),
            bytes: 0,
        };
        for entry in fs::read_dir(&q.dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some((ts, owner)) = name
                .to_str()
                .and_then(|s| s.strip_suffix(".json")?.split_once('-'))
            else {
                continue;
            };
            let Ok(time) = ts.parse::<i64>() else {
                continue;
            };
            let m = entry.metadata()?;
            if owner != q.owner
                || ts != time.to_string()
                || time > now + 10_000
                || !m.is_file()
                || m.mode() & 0o077 != 0
                || m.len() > MAX_SAMPLE as u64
            {
                unlink(&entry.path())?;
                continue;
            }
            q.files.insert(time, m.len());
            q.bytes += m.len();
            q.expire(now, 0)?;
        }
        Ok(q)
    }

    fn path(&self, time: i64) -> PathBuf {
        self.dir.join(format!("{time}-{}.json", self.owner))
    }

    fn expire(&mut self, now: i64, incoming: u64) -> Result<()> {
        while let Some(&time) = self.files.keys().next() {
            if time > now - RETENTION_MS
                && self.files.len() + usize::from(incoming > 0) <= MAX_FILES
                && self.bytes + incoming <= MAX_BYTES
            {
                break;
            }
            self.remove(&[time])?;
        }
        Ok(())
    }

    pub fn remove(&mut self, times: &[i64]) -> Result<()> {
        for &time in times {
            if let Some(size) = self.files.get(&time) {
                unlink(&self.path(time))?;
                self.bytes -= size;
                self.files.remove(&time);
            }
        }
        Ok(())
    }

    pub fn save(&mut self, sample: &Packet) -> Result<()> {
        let time = sample.times[0];
        ensure!(!self.files.contains_key(&time), "duplicate sample time");
        let size = sample.body.len() as u64;
        self.expire(time, size)?;
        let tmp = self.dir.join(".writing");
        unlink(&tmp)?;
        let mut f = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(&sample.body)?;
        f.sync_all()?;
        fs::rename(&tmp, self.path(time))?;
        self.files.insert(time, size);
        self.bytes += size;
        self.lock.sync_all()?;
        Ok(())
    }

    pub fn has_before(&self, before: i64) -> bool {
        self.files
            .first_key_value()
            .is_some_and(|(&time, _)| time < before)
    }

    pub fn plan(&mut self, before: i64, now: i64, limit: usize) -> Result<BatchPlan> {
        self.expire(now, 0)?;
        let files = self
            .files
            .range(..before)
            .take(limit.min(MAX_BATCH))
            .map(|(&ts, &size)| (ts, self.path(ts), size))
            .collect();
        Ok(BatchPlan(files))
    }

    #[cfg(test)]
    pub fn batch(&mut self, before: i64, now: i64, limit: usize) -> Result<Option<Packet>> {
        let (packet, invalid) = self.plan(before, now, limit)?.read()?;
        self.remove(&invalid)?;
        Ok(packet)
    }
}

// Take a short snapshot of the index, then read and decode without the lock.
// A concurrent expiry can remove a planned file while the batch is in flight.
pub struct BatchPlan(Vec<(i64, PathBuf, u64)>);

impl BatchPlan {
    pub fn read(self) -> Result<(Option<Packet>, Vec<i64>)> {
        let mut packet = Packet {
            times: Vec::new(),
            body: br#"{"samples":["#.to_vec(),
        };
        let mut invalid = vec![];
        for (time, path, size) in self.0 {
            if packet.body.len() + size as usize + usize::from(!packet.times.is_empty()) + 2
                > BODY_LIMIT
            {
                break;
            }
            let file = match OpenOptions::new()
                .read(true)
                .custom_flags(nix::libc::O_NOFOLLOW)
                .open(path)
            {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    invalid.push(time);
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let mut bytes = Vec::with_capacity(size as usize);
            file.take(size + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 != size
                || !serde_json::from_slice::<Report>(&bytes)
                    .is_ok_and(|r| r.sampled_at == Some(time) && r.valid())
            {
                eprintln!("Skipping corrupt local sample.");
                invalid.push(time);
                continue;
            }
            if !packet.times.is_empty() {
                packet.body.push(b',');
            }
            packet.body.extend(bytes);
            packet.times.push(time);
        }
        packet.body.extend(b"]}");
        Ok(((!packet.times.is_empty()).then_some(packet), invalid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engicloud_protocol::{Drive, Interface, System, PROTOCOL};

    fn sample(time: i64, size: usize) -> Packet {
        Packet::live(Report {
            sampled_at: Some(time),
            protocol: Some(PROTOCOL),
            ram: 4.,
            cores: 2,
            model: "a".repeat(size),
            system: System {
                hostname: "test-host".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .unwrap()
    }

    #[test]
    fn protected_files_atomic_recovery_and_identity_isolation() {
        let state = tempfile::tempdir().unwrap();
        let open = |key| Queue::open(state.path(), "https://example.invalid", key, 1000);
        let key = "b".repeat(64);
        let mut q = open(&key).unwrap();
        assert!(open(&key).is_err());
        q.save(&sample(100, 5)).unwrap();
        q.save(&sample(200, 5)).unwrap();
        assert!(q.save(&sample(200, 5)).is_err());
        assert_eq!(q.path(100).metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(q.dir.metadata().unwrap().mode() & 0o777, 0o700);
        assert!(!fs::read_to_string(q.path(100)).unwrap().contains(&key));
        fs::write(q.dir.join(".writing"), "partial").unwrap();
        fs::write(q.path(100), "invalid").unwrap();
        drop(q);
        let mut q = open(&key).unwrap();
        assert!(!q.dir.join(".writing").exists());
        assert_eq!(q.batch(300, 1000, 32).unwrap().unwrap().times, vec![200]);
        drop(q);
        let empty = open("other").unwrap();
        assert!(empty.files.is_empty());
    }

    #[test]
    fn batch_and_storage_limits_evict_oldest_first() {
        let state = tempfile::tempdir().unwrap();
        let mut q = Queue::open(state.path(), "test", "key", 1000).unwrap();
        q.save(&sample(5, 70_000)).unwrap();
        q.save(&sample(6, 70_000)).unwrap();
        let packet = q.batch(7, 1000, 32).unwrap().unwrap();
        assert_eq!(packet.times, vec![5]);
        assert!(packet.body.len() <= BODY_LIMIT);
        // Simulate a full index without creating thousands of files.
        q.bytes = MAX_BYTES;
        q.expire(1000, 1).unwrap();
        assert_eq!(q.files.keys().copied().collect::<Vec<_>>(), vec![6]);
        q.bytes = q.files[&6];
        for t in 7..(MAX_FILES as i64 + 6) {
            q.files.insert(t, 1);
            q.bytes += 1;
        }
        q.expire(20_000, 1).unwrap();
        assert_eq!(q.files.first_key_value().unwrap().0, &7);
        assert_eq!(q.files.len(), MAX_FILES - 1);
    }

    #[test]
    fn expired_file_during_replay_does_not_discard_new_sample() {
        let state = tempfile::tempdir().unwrap();
        let mut q = Queue::open(state.path(), "test", "key", 1000).unwrap();
        q.save(&sample(5, 0)).unwrap();
        q.save(&sample(6, 0)).unwrap();
        let plan = q.plan(7, 1000, MAX_BATCH).unwrap();
        q.save(&sample(5 + RETENTION_MS, 0)).unwrap();
        let (packet, expired) = plan.read().unwrap();
        assert_eq!(packet.unwrap().times, vec![6]);
        assert_eq!(expired, vec![5]);
        assert!(q.files.contains_key(&(5 + RETENTION_MS)));
    }

    #[test]
    fn legacy_json_round_trip_omits_extensions() {
        let r = Report {
            interfaces: vec![Interface {
                name: "eth0".into(),
                ..Default::default()
            }],
            drives: vec![Drive {
                mount: "/".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let v = serde_json::to_value(&r).unwrap();
        assert!(v.get("sampledAt").is_none());
        assert!(v.get("extra").is_none());
        assert!(v["interfaces"][0].get("rx").is_none());
        assert!(v["drives"][0].get("ioAvailable").is_none());
        let old: Report = serde_json::from_value(v).unwrap();
        assert_eq!(old.boot_id, None);
        assert_eq!(old.drives[0].inodes_total, None);
        assert_eq!(old.interfaces[0].counted, None);
    }
}
