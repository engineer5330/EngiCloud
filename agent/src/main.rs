mod delivery;
mod metrics;
mod queue;

use anyhow::{ensure, Context, Result};
use delivery::{Core, Delivery};
use metrics::{sample, Counters};
use queue::{Packet, Queue};
use std::{
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const INTERVAL: Duration = Duration::from_secs(5);

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn credential(s: &str) -> Result<&str> {
    let s = s.trim();
    ensure!(
        s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid credential"
    );
    Ok(s)
}

fn enroll(core: &Core, output: &str) -> Result<()> {
    core.check()?;
    let mut ticket = String::new();
    io::stdin().read_line(&mut ticket)?;
    let token = credential(&ticket)?;
    let prev = Counters::read()?;
    thread::sleep(Duration::from_secs(1));
    let packet = Packet::live(sample(&prev, &Counters::read()?)?)?;
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(output)?;
    let response = core
        .client
        .post(&format!("{}/agent/enroll", core.api))
        .set("X-EngiCloud-Agent", token)
        .set("Content-Type", "application/json")
        .send_bytes(&packet.body)
        .map_err(|_| anyhow::anyhow!("enrollment failed"))?;
    ensure!(response.status() == 200, "enrollment refused");
    let data: serde_json::Value = serde_json::from_reader(response.into_reader().take(4096))
        .map_err(|_| anyhow::anyhow!("invalid enrollment reply"))?;
    let key = credential(data["key"].as_str().context("missing agent key")?)?;
    writeln!(file, "{key}")?;
    file.sync_all()?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next().context("expected check, enroll or run")?;
    if mode == "--version" {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let api = args.next().context("missing HTTPS API URL")?;
    ensure!(
        api.starts_with("https://") && !api.contains(['?', '#', '@']),
        "expected HTTPS API"
    );
    let mut core = Core {
        api,
        client: ureq::AgentBuilder::new()
            .https_only(true)
            .timeout(Duration::from_secs(12))
            .redirects(0)
            .build(),
        key: String::new(),
    };
    match mode.as_str() {
        "check" => return core.check(),
        "enroll" => return enroll(&core, &args.next().context("missing new key path")?),
        "run" => (),
        _ => anyhow::bail!("expected check, enroll or run"),
    }
    let path = PathBuf::from(env::var("CREDENTIALS_DIRECTORY")?).join("key");
    core.key = credential(&fs::read_to_string(path)?)?.to_owned();
    let state = PathBuf::from(env::var("STATE_DIRECTORY")?);
    let queue = Queue::open(&state, &core.api, &core.key, now())?;
    let delivery = Delivery::start(core, queue);
    let mut prev = Counters::read()?;
    let mut next = Instant::now();
    loop {
        next += INTERVAL;
        thread::sleep(next.saturating_duration_since(Instant::now()));
        match Counters::read() {
            Ok(current) => {
                let packet = sample(&prev, &current).and_then(Packet::live);
                prev = current;
                match packet {
                    Ok(packet) => delivery.submit(packet)?,
                    Err(_) => eprintln!("Could not collect a complete sample."),
                }
            }
            Err(_) => eprintln!("Could not read Linux counters."),
        }
        if next.elapsed() >= INTERVAL {
            next = Instant::now()
        }
    }
}

#[test]
fn accepts_only_exact_keys() {
    assert!(credential(&"a".repeat(64)).is_ok());
    assert!(credential("abc").is_err());
    assert!(credential(&"x".repeat(64)).is_err());
}
