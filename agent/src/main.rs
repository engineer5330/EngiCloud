mod metrics;

use anyhow::{ensure, Context, Result};
use metrics::{sample, Counters};
use std::{
    env, fs, io,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(5);
fn credential(s: &str) -> Result<&str> {
    let s = s.trim();
    ensure!(
        s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid credential"
    );
    Ok(s)
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next().context("expected enroll or run")?;
    let api = args.next().context("missing HTTPS API URL")?;
    ensure!(
        api.starts_with("https://") && !api.contains(['?', '#', '@']),
        "expected HTTPS API"
    );
    let client = ureq::AgentBuilder::new()
        .https_only(true)
        .timeout(Duration::from_secs(12))
        .redirects(0)
        .build();
    let mut prev = Counters::read()?;
    if mode == "enroll" {
        let mut ticket = String::new();
        io::stdin().read_line(&mut ticket)?;
        let token = credential(&ticket)?;
        thread::sleep(Duration::from_secs(1));
        let report = sample(&prev, &Counters::read()?)?;
        let response = client
            .post(&format!("{api}/agent/enroll"))
            .set("X-EngiCloud-Agent", token)
            .send_json(&report)?;
        ensure!(response.status() == 200, "enrollment refused");
        let data: serde_json::Value = response.into_json()?;
        println!(
            "{}",
            credential(data["key"].as_str().context("missing agent key")?)?
        );
        return Ok(());
    }
    ensure!(mode == "run", "expected enroll or run");
    let path = PathBuf::from(env::var("CREDENTIALS_DIRECTORY")?).join("key");
    let key = fs::read_to_string(path)?;
    let send = client
        .post(&format!("{api}/agent/report"))
        .set("X-EngiCloud-Agent", credential(&key)?);
    let mut next = Instant::now();
    loop {
        next += INTERVAL;
        thread::sleep(next.saturating_duration_since(Instant::now()));
        let current = Counters::read()?;
        let report = sample(&prev, &current)?;
        prev = current;
        match send.clone().send_json(&report) {
            Ok(r) if r.status() == 204 => {}
            Err(ureq::Error::Status(401, _)) => {
                eprintln!("Agent key revoked. Stopping.");
                std::process::exit(77)
            }
            _ => eprintln!("Could not submit metrics. Retrying on next interval."),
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
