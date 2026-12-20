use super::{firewall::Mode, model::*, ssh, worker::Action};
use std::{env, fs, path::PathBuf, process::Command};

// Run only against a disposable local Ubuntu VM created for this test. This
// deliberately exercises the SSH transport below the public address filter.
#[tokio::test]
#[ignore = "requires a disposable Lima guest, changes packages and firewall"]
async fn disposable_ubuntu() {
    let home = PathBuf::from(env::var("LIMA_HOME").unwrap());
    let vm = env::var("ENGICLOUD_TEST_VM").unwrap();
    assert!(matches!(vm.as_str(), "noble" | "jammy"));
    let dir = home.join(&vm);
    let config = fs::read_to_string(dir.join("ssh.config")).unwrap();
    let field = |s: &str| {
        config
            .lines()
            .find_map(|line| line.trim().strip_prefix(s))
            .unwrap()
            .to_owned()
    };
    assert_eq!(field("Hostname "), "127.0.0.1");
    let password_test = env::var("ENGICLOUD_TEST_PASSWORD_PORT").ok();
    let target = Target {
        ip: "127.0.0.1".parse().unwrap(),
        port: password_test
            .clone()
            .unwrap_or_else(|| field("Port "))
            .parse()
            .unwrap(),
        user: field("User "),
    };
    assert!(target.validate().is_err());
    let access = if password_test.is_some() {
        let mut line = zeroize::Zeroizing::<String>::default();
        std::io::stdin().read_line(&mut line).unwrap();
        assert!(!line.trim().is_empty());
        Access {
            method: Method::Password,
            secret: line.trim().to_string().into(),
            sudo_password: line.trim().to_string().into(),
        }
    } else {
        Access {
            method: Method::Key,
            secret: fs::read_to_string(home.join("_config/user"))
                .unwrap()
                .into(),
            sudo_password: Default::default(),
        }
    };
    let expected = Command::new("ssh-keygen")
        .arg("-lf")
        .arg(dir.join("ssh.known_hosts"))
        .output()
        .unwrap();
    let fp = ssh::fingerprint(&target).await.unwrap();
    assert_eq!(
        String::from_utf8(expected.stdout)
            .unwrap()
            .split_whitespace()
            .nth(1),
        Some(fp.as_str())
    );
    assert!(matches!(
        ssh::Session::login(&target, "invalid", &access).await,
        Err(Problem::HostChanged)
    ));
    let login = || ssh::Session::login(&target, &fp, &access);
    let mut client = login().await.unwrap();
    let report = |v| {
        let data: Inspection = serde_json::from_value(v).unwrap();
        data.facts.validate().unwrap();
        assert_eq!(
            data.facts.release,
            if vm == "noble" { "24.04" } else { "22.04" }
        );
        println!(
            "{} pending={}",
            serde_json::to_string(&data.facts).unwrap(),
            data.pending
        );
        data
    };
    let inspect = Action::Inspect;
    let mut state = report(client.run(&target, &access, &inspect).await.unwrap());
    if password_test.is_some() {
        assert_eq!(state.facts.ssh_port, 2202);
        // The isolated test daemon has a different port and policy from
        // ssh.service. Never attribute that service's restrictions to it.
        assert!(state.facts.ssh_conflict && !state.facts.password_disabled);
        let without_sudo = Access {
            method: Method::Password,
            secret: access.secret.clone(),
            sudo_password: Default::default(),
        };
        assert!(matches!(
            client.run(&target, &without_sudo, &inspect).await,
            Err(Problem::Privileges)
        ));
        let wrong_sudo = Access {
            method: Method::Password,
            secret: access.secret.clone(),
            sudo_password: crate::secret().into(),
        };
        assert!(matches!(
            timeout(
                Duration::from_secs(15),
                client.run(&target, &wrong_sudo, &inspect)
            )
            .await,
            Ok(Err(Problem::Privileges))
        ));
        login()
            .await
            .unwrap()
            .run(&target, &access, &Action::Reconnect)
            .await
            .unwrap();
        return;
    }
    let id = crate::secret()[..24].to_string();
    let steps = env::var("ENGICLOUD_TEST_STEPS").unwrap_or_default();
    let mode = match env::var("ENGICLOUD_TEST_FIREWALL_MODE").as_deref() {
        Ok("merge") => Mode::Merge,
        Ok("replace") | Err(_) => Mode::Replace,
        _ => panic!("invalid test mode"),
    };
    let original = state.clone();
    for step in steps.split_whitespace() {
        println!("Checking {step}");
        let action = match step {
            "updates" => Action::Updates,
            "docker" => Action::Docker,
            "arm" => Action::Arm {
                id: id.clone(),
                firewall: true,
                mode,
                proof: state.firewall_hash.clone(),
                hardening: steps.split_whitespace().any(|s| s == "hardening"),
                listeners: state.facts.listeners.clone(),
            },
            "firewall" | "edit" => Action::Firewall {
                id: id.clone(),
                port: state.facts.ssh_port,
                mode,
                rules: if step == "edit" {
                    vec![]
                } else {
                    vec![
                        Rule {
                            port: 18443,
                            protocol: Transport::Tcp,
                            source: "any".into(),
                        },
                        Rule {
                            port: 15444,
                            protocol: Transport::Udp,
                            source: "192.0.2.0/24".into(),
                        },
                    ]
                },
            },
            "hardening" => Action::Hardening {
                id: id.clone(),
                password: true,
                root: true,
            },
            "verify" => {
                client = login().await.unwrap();
                Action::Reconnect
            }
            "commit" => Action::Commit { id: id.clone() },
            "restore" => Action::Restore { id: id.clone() },
            other => panic!("invalid test step: {other}"),
        };
        client.run(&target, &access, &action).await.unwrap();
        state = report(client.run(&target, &access, &inspect).await.unwrap());
        let f = &state.facts;
        match step {
            "docker" => assert!(!f.docker.is_empty() && !f.compose.is_empty()),
            "updates" => assert!(f.updates_enabled),
            "hardening" => assert!(!f.ssh_conflict && f.password_disabled && f.root_disabled),
            "firewall" | "edit" => assert!(
                f.ufw
                    && !f.firewall_conflict
                    && (f.docker.is_empty() || f.docker_guard)
                    && f.rules.len() == if step == "edit" { 0 } else { 2 }
            ),
            "arm" => assert!(state.pending),
            "restore" => {
                assert!(!state.pending);
                assert_eq!(state.facts.firewall_audit, original.facts.firewall_audit);
                assert_eq!(state.facts.ufw, original.facts.ufw);
                assert_eq!(state.access_hash, original.access_hash);
            }
            "commit" => assert!(!state.pending),
            _ => {}
        }
    }
}

use super::{
    worker::{Hello, Pipe},
    KeyCheck, Manager, Pending, Stage,
};
use crate::{digest, now, secret, tests::call, App, Report};
use serde_json::{json, Value};
use tokio::{
    net::UnixListener,
    time::{sleep, timeout, Duration},
};

fn target() -> Target {
    Target {
        ip: "192.0.2.140".parse().unwrap(),
        port: 2202,
        user: "ubuntu".into(),
    }
}

fn example() -> Inspection {
    Inspection {
        facts: Facts {
            release: "24.04".into(),
            arch: "amd64".into(),
            ssh_port: 22,
            ssh_conflict: false,
            password_disabled: false,
            root_disabled: false,
            updates_enabled: false,
            update_conflict: false,
            listeners: vec![],
            reboot: false,
            ufw: false,
            rules: vec![],
            docker: String::new(),
            compose: String::new(),
            published: vec![],
            docker_guard: false,
            firewall_conflict: false,
            firewall_audit: Default::default(),
            package_conflict: false,
            network_conflict: false,
            agent: false,
        },
        pending: false,
        agent_hash: String::new(),
        state_hash: secret(),
        firewall_hash: secret(),
        access_hash: secret(),
    }
}

fn profile() -> Profile {
    Profile {
        updates: true,
        docker: true,
        firewall: true,
        rules: vec![Rule {
            port: 443,
            protocol: Transport::Tcp,
            source: "any".into(),
        }],
        ..Default::default()
    }
}

#[test]
fn only_explicit_safe_targets_and_rules() {
    let mut original = example();
    let next = original.clone();
    original.facts.listeners.push(Listener {
        port: 51820,
        protocol: Transport::Udp,
    });
    assert!(next.fits_plan(&original));
    assert!(!original.fits_plan(&next));
    for ip in [
        "0.0.0.0",
        "127.0.0.1",
        "10.0.0.9",
        "172.31.255.255",
        "169.254.169.254",
        "192.168.1.1",
        "100.100.100.200",
        "198.18.0.2",
        "192.0.2.1",
        "203.0.113.1",
        "224.0.0.1",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "64:ff9b::1",
        "fe80::1",
        "fd00::1",
        "2001:db8::1",
        "2002:7f00:1::",
        "ff02::1",
        "3fff::1",
    ] {
        let t = Target {
            ip: ip.parse().unwrap(),
            ..target()
        };
        assert_eq!(t.validate(), Err(Problem::Invalid), "{ip}");
    }
    for host in [
        "localhost",
        "vps.example.org",
        "127.1",
        "0x7f000001",
        "fe80::1%eth0",
    ] {
        assert!(
            serde_json::from_value::<Target>(json!({"ip":host,"port":22,"user":"root"})).is_err()
        );
    }
    let mut p = profile();
    for source in [
        "bad",
        "anywhere",
        "0.0.0.0/0",
        "::/0",
        "::ffff:192.0.2.1",
        "192.0.2.3/24",
        "192.0.2.0/33",
        "2001:db8::1/64",
        "2001:db8::/129",
        "192.0.2.1\n",
        "0.0.0.0",
    ] {
        p.rules[0].source = source.into();
        assert_eq!(
            p.validate(&target(), Method::Key),
            Err(Problem::Invalid),
            "{source}"
        );
    }
    for source in [
        "192.0.2.0/24",
        "192.0.2.1",
        "2001:db8::/64",
        "2001:db8::1",
        "any",
    ] {
        p.rules[0].source = source.into();
        p.validate(&target(), Method::Password).unwrap();
    }
    for port in [0, 2375, 2376] {
        p.rules[0].port = port;
        assert_eq!(p.validate(&target(), Method::Key), Err(Problem::Invalid));
    }
    p.rules[0].port = 22;
    assert_eq!(example().facts.issues(&p), vec![Problem::PortConflict]);
    p.rules[0].protocol = Transport::Udp;
    assert!(example().facts.issues(&p).is_empty());
    p.rules[0].source = "2001:db8::/64".into();
    p.rules.push(Rule {
        source: "2001:db8:0::1".into(),
        ..p.rules[0].clone()
    });
    assert_eq!(p.validate(&target(), Method::Key), Err(Problem::Invalid));
    p.rules[1].source = "192.0.2.1".into();
    p.validate(&target(), Method::Key).unwrap();
    p.disable_password = true;
    let mut custom = example();
    custom.facts.ssh_conflict = true;
    assert_eq!(custom.facts.issues(&p), vec![Problem::SshConflict]);
    assert!(custom.facts.issues(&profile()).is_empty());
    assert_eq!(
        p.validate(&target(), Method::Password),
        Err(Problem::Invalid)
    );
    assert_eq!(
        p.validate(
            &Target {
                user: "root".into(),
                ..target()
            },
            Method::Key
        ),
        Err(Problem::Invalid)
    );
    p.validate(&target(), Method::Key).unwrap();
    assert!(!valid_templates(&json!([{"name":"unsafe","profile":p}])));
    assert!(!valid_templates(
        &json!([{"name":"unsafe","secret":secret(),"profile":profile()}])
    ));
    assert!(valid_templates(
        &json!([{"name":"web","profile":profile()}])
    ));
}

struct Fixture {
    dir: tempfile::TempDir,
    app: App,
    listener: UnixListener,
    owner: String,
    password: String,
    fingerprint: String,
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("worker");
        let listener = UnixListener::bind(&path).unwrap();
        let mut app = App::open(dir.path().into(), secret()).await.unwrap();
        app.provision = Manager::new(Some(path));
        let password = secret();
        let auth = call(
            &app,
            "POST",
            "login",
            "",
            json!({"code":fs::read_to_string(&app.setup).unwrap(),
                 "email":"test@example.org","password":password}),
            200,
        )
        .await;
        Self {
            dir,
            app,
            listener,
            password,
            owner: auth["session"].as_str().unwrap().to_owned(),
            fingerprint: format!("SHA256:{}", secret()),
        }
    }

    // Seed the result of a host-key check without making outbound connections.
    // Documentation addresses are deliberately rejected by both production gates.
    async fn challenge(&self) -> Value {
        let id = secret()[..24].to_owned();
        let target = target();
        let previous = super::pin(&self.app, &target.addr().to_string())
            .await
            .unwrap();
        self.app
            .provision
            .store(
                id.clone(),
                Pending {
                    session: digest(&self.owner),
                    expires: now() + 180000,
                    stage: Stage::Key(KeyCheck {
                        checked_at: now(),
                        target,
                        previous,
                        fingerprint: self.fingerprint.clone(),
                    }),
                },
                self.app.provision.revision(),
            )
            .await
            .unwrap();
        json!({"id":id, "fingerprint":self.fingerprint,"access":{"method":"password","secret":secret(),
            "sudoPassword":secret()},"info":{"name":"ec-vps","country":"GB","city":"London"},"profile":profile()})
    }

    async fn preview(&self, request: &Value, facts: &Inspection) -> (Value, Pipe) {
        let client = call(
            &self.app,
            "POST",
            "setup/preview",
            &self.owner,
            request.clone(),
            200,
        );
        let worker = async {
            let (mut pipe, hello) = loop {
                let mut pipe = Pipe(self.listener.accept().await.unwrap().0);
                // GET /setup checks the socket without opening an SSH session.
                match pipe.read::<Hello>().await {
                    Ok(hello) => break (pipe, hello),
                    Err(Problem::Interrupted) => continue,
                    _ => panic!("unexpected SSH request"),
                }
            };
            let Hello::Open {
                access,
                fingerprint,
                ..
            } = hello
            else {
                panic!("expected SSH login")
            };
            assert_eq!(fingerprint, self.fingerprint);
            assert!(request["access"]["secret"] == access.secret.as_str());
            pipe.send(&Ok::<_, Problem>(())).await.unwrap();
            assert!(matches!(
                pipe.read::<Action>().await.unwrap(),
                Action::Inspect
            ));
            pipe.send(&Ok::<_, Problem>(facts)).await.unwrap();
            pipe
        };
        let (plan, pipe) = timeout(Duration::from_secs(5), async {
            tokio::join!(client, worker)
        })
        .await
        .unwrap();
        assert!(!plan.to_string().contains(&facts.state_hash));
        assert!(!plan.to_string().contains(&facts.access_hash));
        (plan, pipe)
    }

    async fn apply(&self, plan: &Value, status: u16) -> Value {
        call(
            &self.app,
            "POST",
            &format!("setup/{}/apply", plan["id"].as_str().unwrap()),
            &self.owner,
            Value::Null,
            status,
        )
        .await
    }

    async fn finished(&self, plan: &Value) -> Value {
        timeout(Duration::from_secs(5), async {
            loop {
                let history = call(&self.app, "GET", "setup", &self.owner, Value::Null, 200).await;
                let job = history["jobs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|j| j["plan"]["id"] == plan["id"])
                    .unwrap();
                if job["status"] == "done" || job["status"] == "failed" {
                    return job.clone();
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn owner_checks_and_session_bound_plans() {
    let f = Fixture::new().await;
    let app = &f.app;
    call(app, "GET", "setup", "", Value::Null, 401).await;
    let bad = call(
        app,
        "POST",
        "setup/key",
        &f.owner,
        json!({"target":target(),"password":f.password}),
        400,
    )
    .await;
    assert_eq!(bad, json!({"error":"invalid"}));
    let malformed = call(
        app,
        "POST",
        "setup/preview",
        &f.owner,
        json!({"id":f.password,"access":{"method":f.password}}),
        400,
    )
    .await;
    assert_eq!(malformed, json!({"error":"invalid"}));
    let mut request = f.challenge().await;
    assert!(matches!(
        app.provision
            .take(request["id"].as_str().unwrap(), "other")
            .await,
        Err(Problem::Expired)
    ));
    request["fingerprint"] = json!("different");
    call(app, "POST", "setup/preview", &f.owner, request.clone(), 409).await;
    call(app, "POST", "setup/preview", &f.owner, request, 410).await;
    let mut blocked = example();
    blocked.facts.firewall_conflict = true;
    blocked.facts.agent = true;
    let (plan, _) = f.preview(&f.challenge().await, &blocked).await;
    assert_eq!(plan["issues"], json!(["firewallConflict", "agentConflict"]));
    f.apply(&plan, 410).await;
    let (plan, _) = f.preview(&f.challenge().await, &example()).await;
    call(
        app,
        "DELETE",
        &format!("setup/{}", plan["id"].as_str().unwrap()),
        &f.owner,
        Value::Null,
        204,
    )
    .await;
    f.apply(&plan, 410).await;
    let (plan, _) = f.preview(&f.challenge().await, &example()).await;
    call(
        app,
        "PUT",
        "password",
        &f.owner,
        json!({"password":secret(),"currentPassword":secret()}),
        403,
    )
    .await;
    *app.login.lock().await = 0;
    call(
        app,
        "PUT",
        "password",
        &f.owner,
        json!({"password":secret(),"currentPassword":f.password}),
        204,
    )
    .await;
    f.apply(&plan, 410).await;
    let (plan, _) = f.preview(&f.challenge().await, &example()).await;
    call(app, "POST", "logout", &f.owner, Value::Null, 204).await;
    assert!(app.provision.pending.lock().await.is_empty());
    f.apply(&plan, 401).await;
}

async fn receive(pipe: &mut Pipe) -> Action {
    timeout(Duration::from_secs(3), pipe.read())
        .await
        .unwrap()
        .unwrap()
}

async fn ok(pipe: &mut Pipe) {
    pipe.send(&Ok::<_, Problem>(json!({}))).await.unwrap();
}

async fn inspected(pipe: &mut Pipe, state: &Inspection) {
    assert!(matches!(receive(pipe).await, Action::Inspect));
    pipe.send(&Ok::<_, Problem>(state)).await.unwrap();
}

#[tokio::test]
async fn approved_job_registers_exactly_once_and_leaves_no_credentials() {
    let f = Fixture::new().await;
    let app = &f.app;
    let mut state = example();
    let request = f.challenge().await;
    let (plan, mut pipe) = f.preview(&request, &state).await;
    let (other, _) = f.preview(&f.challenge().await, &state).await;
    assert_eq!(
        plan["steps"],
        json!(["check", "updates", "docker", "firewall", "verify", "agent", "finish"])
    );
    assert_eq!(f.apply(&plan, 200).await["status"], "running");
    f.apply(&plan, 410).await;
    f.apply(&other, 429).await;
    call(
        app,
        "POST",
        "enrollments",
        &f.owner,
        request["info"].clone(),
        409,
    )
    .await;
    inspected(&mut pipe, &state).await;
    assert!(matches!(receive(&mut pipe).await, Action::Updates));
    state.facts.updates_enabled = true;
    state.facts.reboot = true;
    ok(&mut pipe).await;
    inspected(&mut pipe, &state).await;
    assert!(matches!(receive(&mut pipe).await, Action::Docker));
    state.facts.docker = "29".into();
    state.facts.compose = "5".into();
    ok(&mut pipe).await;
    assert!(matches!(
        receive(&mut pipe).await,
        Action::Arm {
            firewall: true,
            hardening: false,
            ..
        }
    ));
    state.pending = true;
    ok(&mut pipe).await;
    let Action::Firewall { rules, port, .. } = receive(&mut pipe).await else {
        panic!("missing firewall")
    };
    assert_eq!(port, 22); // external and internal ports differ
    assert_eq!(rules, profile().rules);
    state.facts.ufw = true;
    state.facts.docker_guard = true;
    state.facts.rules = rules;
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
    ok(&mut pipe).await;
    inspected(&mut pipe, &state).await;
    assert!(matches!(receive(&mut pipe).await, Action::Commit { .. }));
    state.pending = false;
    ok(&mut pipe).await;
    let Action::Agent { token, sha256 } = receive(&mut pipe).await else {
        panic!("missing enrollment")
    };
    assert_eq!(sha256, app.installer);
    let mut report = Report {
        ram: 4.,
        cores: 2,
        uptime: 50000,
        ..Default::default()
    };
    report.system.hostname = "example".into();
    report.protocol = Some(engicloud_protocol::PROTOCOL);
    report.sampled_at = Some(now() - 15_000);
    let enrolled = call(app, "POST", "agent/enroll", &token, json!(report), 200).await;
    assert_eq!(enrolled["id"], plan["id"]);
    let id = enrolled["id"].as_str().unwrap();
    // The installer has registered the agent, but has not returned to Core yet.
    let registering = f.server().await;
    assert_eq!(registering["status"], "maintenance");
    assert_eq!(registering["maintenance"], false);
    assert_eq!(registering["setupMaintenance"], true);
    call(
        app,
        "DELETE",
        &format!("servers/{id}"),
        &f.owner,
        Value::Null,
        409,
    )
    .await;
    let key = enrolled["key"].as_str().unwrap();
    sqlx::query("UPDATE servers SET updated=updated-60000,since=since-60000")
        .execute(&app.db)
        .await
        .unwrap();
    report.sampled_at = Some(now() - 10_000);
    call(app, "POST", "agent/report", key, json!(report), 204).await;
    // Neither a duplicate nor a historical delivery can confirm the service.
    call(app, "POST", "agent/report", key, json!(report), 204).await;
    let mut past = report.clone();
    past.sampled_at = Some(now() - 20_000);
    call(
        app,
        "POST",
        "agent/batch",
        key,
        json!({"samples":[past]}),
        204,
    )
    .await;
    state.facts.agent = true;
    state.agent_hash = digest(key);
    ok(&mut pipe).await;
    assert!(timeout(Duration::from_millis(200), pipe.read::<Action>())
        .await
        .is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT reports FROM agent_activity WHERE server=?")
            .bind(id)
            .fetch_one(&app.db)
            .await
            .unwrap(),
        1
    );
    sqlx::query("UPDATE servers SET updated=updated-5000")
        .execute(&app.db)
        .await
        .unwrap();
    report.sampled_at = Some(now());
    call(app, "POST", "agent/report", key, json!(report), 204).await;
    inspected(&mut pipe, &state).await;
    let job = f.finished(&plan).await;
    assert_eq!(job["status"], "done");
    assert_eq!(f.server().await["status"], "online");
    assert_eq!(f.server().await["setupMaintenance"], false);
    assert_eq!(job["plan"]["serverId"], id);
    assert_eq!(job["completed"], plan["steps"]);
    assert_eq!(job["rebootRequired"], true);
    assert!(job["durations"]["agent"].as_u64().unwrap() >= 200);
    for step in plan["steps"].as_array().unwrap() {
        assert!(job["durations"][step.as_str().unwrap()].is_u64());
    }
    assert_eq!(job["result"], json!(state.facts));
    let mut again = f.challenge().await;
    again["serverId"] = json!(id);
    again["info"] = Value::Null;
    let (existing, _) = f.preview(&again, &state).await;
    assert_eq!(
        existing["steps"],
        json!(["check", "updates", "firewall", "verify", "finish"])
    );
    let stats = call(
        app,
        "GET",
        &format!("setup?server={id}"),
        &f.owner,
        Value::Null,
        200,
    )
    .await;
    assert_eq!(stats["jobs"], json!([job]));
    let data = stats.to_string();
    let files: Vec<_> = fs::read_dir(f.dir.path())
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| fs::read(e.path()).unwrap())
        .collect();
    for s in [
        request["access"]["secret"].as_str().unwrap(),
        request["access"]["sudoPassword"].as_str().unwrap(),
        &token,
        key,
        &f.password,
        &f.owner,
        &state.state_hash,
        &state.access_hash,
    ] {
        assert!(!data.contains(s));
        assert!(!files
            .iter()
            .any(|b| b.windows(s.len()).any(|w| w == s.as_bytes())));
    }
    assert!(!data.contains(&state.agent_hash));
    call(
        app,
        "DELETE",
        &format!("servers/{id}"),
        &f.owner,
        Value::Null,
        204,
    )
    .await;
    assert_eq!(
        call(app, "GET", "setup", &f.owner, Value::Null, 200).await["jobs"],
        json!([])
    );
}

impl Fixture {
    async fn server(&self) -> Value {
        call(&self.app, "GET", "state", &self.owner, Value::Null, 200).await["servers"][0].clone()
    }

    async fn open_events(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT type FROM events WHERE ended IS NULL ORDER BY type")
            .fetch_all(&self.app.db)
            .await
            .unwrap()
    }

    async fn existing_plan(&self, id: &str, state: &Inspection) -> (Value, Pipe) {
        let mut req = self.challenge().await;
        req["serverId"] = json!(id);
        req["info"] = Value::Null;
        req["profile"] = json!(Profile {
            firewall: true,
            ..Default::default()
        });
        self.preview(&req, state).await
    }
}

#[tokio::test]
async fn maintenance_tracks_running_and_restoring_until_terminal_state() {
    let f = Fixture::new().await;
    let app = &f.app;
    // Retain the pre-0.3.1 owner's warning-only policy for this lifecycle.
    sqlx::query("UPDATE owner SET settings='{}'")
        .execute(&app.db)
        .await
        .unwrap();
    let ticket = call(
        app,
        "POST",
        "enrollments",
        &f.owner,
        json!({"name":"node","country":"GB","city":"London"}),
        200,
    )
    .await;
    let mut report = Report {
        ram: 4.,
        cores: 2,
        uptime: 50000,
        cpu: 99.,
        ..Default::default()
    };
    report.system.hostname = "example".into();
    let node = call(
        app,
        "POST",
        "agent/enroll",
        ticket["token"].as_str().unwrap(),
        json!(report),
        200,
    )
    .await;
    let id = node["id"].as_str().unwrap();
    let key = node["key"].as_str().unwrap();
    let mut state = example();
    state.agent_hash = digest(key);
    state.facts.agent = true;
    let age = || sqlx::query("UPDATE servers SET updated=updated-60000").execute(&app.db);
    age().await.unwrap();
    call(app, "POST", "agent/report", key, json!(report), 204).await;
    let (plan, mut pipe) = f.existing_plan(id, &state).await;
    assert_eq!(f.server().await["status"], "warning");
    assert_eq!(f.open_events().await, ["cpu"]);
    f.apply(&plan, 200).await;
    assert_eq!(f.server().await["status"], "maintenance");
    assert!(f.open_events().await.is_empty());
    age().await.unwrap();
    report.cpu = 97.;
    call(app, "POST", "agent/report", key, json!(report), 204).await;
    let snapshot = call(app, "GET", "state", &f.owner, Value::Null, 200).await;
    assert_eq!(snapshot["metrics"][0]["cpu"], 97.);
    assert!(f.open_events().await.is_empty());
    inspected(&mut pipe, &state).await;
    assert!(matches!(receive(&mut pipe).await, Action::Arm { .. }));
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Firewall { .. }));
    pipe.send(&Err::<(), Problem>(Problem::Firewall))
        .await
        .unwrap();
    assert!(matches!(receive(&mut pipe).await, Action::Restore { .. }));
    age().await.unwrap();
    crate::nodes::sweep(app, false).await.unwrap();
    assert_eq!(f.server().await["status"], "maintenance");
    assert!(f.open_events().await.is_empty());
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
    ok(&mut pipe).await;
    inspected(&mut pipe, &state).await;
    let failed = f.finished(&plan).await;
    assert_eq!(failed["problem"], "restored");
    assert_eq!(failed["cause"], "firewall");
    assert!(failed["durations"]["firewall"].is_u64());
    assert_eq!(f.server().await["status"], "offline");
    for _ in 0..2 {
        crate::nodes::sweep(app, false).await.unwrap();
    }
    assert_eq!(f.open_events().await, ["offline"]);
    call(app, "POST", "agent/report", key, json!(report), 204).await;
    assert_eq!(f.open_events().await, ["cpu"]);

    // Keep the manual preference, including changes made while setup runs.
    let path = format!("servers/{id}");
    for (before, during) in [(true, true), (true, false), (false, true)] {
        let mut config = f.server().await;
        config["maintenance"] = json!(before);
        call(app, "PUT", &path, &f.owner, config, 204).await;
        let (plan, mut pipe) = f.existing_plan(id, &state).await;
        f.apply(&plan, 200).await;
        let mut config = f.server().await;
        assert_eq!(config["maintenance"], before);
        assert_eq!(config["setupMaintenance"], true);
        config["maintenance"] = json!(during);
        call(app, "PUT", &path, &f.owner, config, 204).await;
        assert_eq!(f.server().await["status"], "maintenance");
        let mut changed = state.clone();
        changed.state_hash = secret();
        inspected(&mut pipe, &changed).await;
        assert_eq!(f.finished(&plan).await["problem"], "changed");
        let server = f.server().await;
        assert_eq!(server["maintenance"], during);
        assert_eq!(server["setupMaintenance"], false);
        assert_eq!(
            server["status"],
            if during { "maintenance" } else { "online" }
        );
    }
    let mut config = f.server().await;
    config["maintenance"] = json!(false);
    call(app, "PUT", &path, &f.owner, config, 204).await;
    sqlx::query("UPDATE setup_jobs SET active=1 WHERE id=?")
        .bind(plan["id"].as_str().unwrap())
        .execute(&app.db)
        .await
        .unwrap();
    assert_eq!(f.server().await["status"], "maintenance");
    super::recover(app).await.unwrap();
    assert_eq!(f.server().await["status"], "online");
}

#[tokio::test]
async fn second_login_cannot_commit_unverified_ssh_restrictions() {
    let f = Fixture::new().await;
    let mut request = f.challenge().await;
    request["access"]["method"] = json!("key");
    request["profile"] = json!(Profile {
        disable_password: true,
        disable_root: true,
        ..Default::default()
    });
    let mut state = example();
    let (plan, mut pipe) = f.preview(&request, &state).await;
    f.apply(&plan, 200).await;
    inspected(&mut pipe, &state).await;
    assert!(matches!(
        receive(&mut pipe).await,
        Action::Arm {
            firewall: false,
            hardening: true,
            ..
        }
    ));
    ok(&mut pipe).await;
    assert!(matches!(
        receive(&mut pipe).await,
        Action::Hardening {
            password: true,
            root: true,
            ..
        }
    ));
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
    ok(&mut pipe).await;
    state.pending = true;
    state.facts.root_disabled = true;
    // Login worked but password authentication is still enabled.
    inspected(&mut pipe, &state).await;
    assert!(matches!(receive(&mut pipe).await, Action::Restore { .. }));
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
    ok(&mut pipe).await;
    state.pending = false;
    state.facts.root_disabled = false;
    inspected(&mut pipe, &state).await;
    let result = f.finished(&plan).await;
    assert_eq!(result["problem"], "restored");
    assert_eq!(result["cause"], "access");
    assert_eq!(result["current"], "verify");
    assert_eq!(result["result"]["rootDisabled"], false);
}

#[tokio::test]
async fn changed_state_rollback_verification_and_crash_recovery() {
    let f = Fixture::new().await;
    let mut state = example();
    let mut request = f.challenge().await;
    request["profile"] = json!(Profile {
        firewall: true,
        ..Default::default()
    });
    let (plan, mut pipe) = f.preview(&request, &state).await;
    f.apply(&plan, 200).await;
    state.state_hash = secret();
    inspected(&mut pipe, &state).await;
    let failed = f.finished(&plan).await;
    assert_eq!(failed["problem"], "changed");
    assert_eq!(failed["completed"], json!([]));
    assert!(failed["durations"]["check"].is_u64());
    for restored in [true, false] {
        request["id"] = f.challenge().await["id"].clone();
        let (plan, mut pipe) = f.preview(&request, &state).await;
        f.apply(&plan, 200).await;
        inspected(&mut pipe, &state).await;
        assert!(matches!(receive(&mut pipe).await, Action::Arm { .. }));
        ok(&mut pipe).await;
        assert!(matches!(receive(&mut pipe).await, Action::Firewall { .. }));
        ok(&mut pipe).await;
        assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
        pipe.send(&Err::<(), Problem>(Problem::Access))
            .await
            .unwrap();
        assert!(matches!(receive(&mut pipe).await, Action::Restore { .. }));
        ok(&mut pipe).await;
        assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
        ok(&mut pipe).await;
        state.pending = !restored;
        inspected(&mut pipe, &state).await;
        let result = f.finished(&plan).await;
        assert_eq!(
            result["problem"],
            if restored { "restored" } else { "unknown" }
        );
        assert_eq!(result["result"].is_object(), restored);
        assert_eq!(result["cause"], "access");
        assert_eq!(result["current"], "verify");
        assert!(result["durations"]["verify"].is_u64());
    }
    let app = &f.app;
    sqlx::query("UPDATE setup_jobs SET active=1 WHERE id=?")
        .bind(failed["plan"]["id"].as_str().unwrap())
        .execute(&app.db)
        .await
        .unwrap();
    let invitation = crate::nodes::issue_for(
        app,
        serde_json::from_value(request["info"].clone()).unwrap(),
        failed["plan"]["id"].as_str(),
    )
    .await
    .unwrap();
    super::recover(app).await.unwrap();
    assert_eq!(f.finished(&failed["plan"]).await["problem"], "interrupted");
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM invitations WHERE id=?)")
            .bind(invitation["id"].as_str().unwrap())
            .fetch_one(&app.db)
            .await
            .unwrap()
    );
}

fn existing_firewall() -> Inspection {
    let mut state = example();
    state.facts.ufw = true;
    state.facts.firewall_conflict = true;
    state.facts.firewall_audit = serde_json::from_value(json!({
        "reasons":["existingUfw"],"inherited":false,
        "entries":[{"family":4,"action":"deny","direction":"in","protocol":"tcp",
            "ports":"8080,8500:8600","source":"192.0.2.0/24","destination":"any",
            "scoped":false,"kernel":false}]
    }))
    .unwrap();
    state
}

#[test]
fn firewall_choices_do_not_weaken_existing_restrictions() {
    use super::firewall::{Choice, Reason};
    let mut state = existing_firewall();
    let facts = &mut state.facts;
    let mut p = profile();
    p.docker = false;
    let choice = |mode, p: &Profile, f: &Facts| Choice::new(mode, f, p, &[]);
    for (port, source, blocked) in [
        (443, "any", false),
        (8080, "any", true),
        (8600, "192.0.2.3", true),
        (8500, "198.51.100.0/24", false),
        (8080, "2001:db8::/64", false),
    ] {
        p.rules[0].port = port;
        p.rules[0].source = source.to_string();
        assert_eq!(
            choice(Mode::Merge, &p, facts)
                .issues
                .contains(&Problem::MergeConflict),
            blocked
        );
        assert!(choice(Mode::Replace, &p, facts).issues.is_empty());
    }
    for reason in [
        Reason::Firewalld,
        Reason::Nftables,
        Reason::NftTables,
        Reason::InputChain,
        Reason::InvalidPolicy,
        Reason::CustomUfw,
        Reason::KernelChanged,
        Reason::Incomplete,
    ] {
        facts.firewall_audit.reasons = vec![reason];
        for mode in [Mode::Merge, Mode::Replace] {
            assert!(choice(mode, &p, facts)
                .issues
                .contains(&Problem::FirewallConflict));
        }
        let keep = choice(Mode::Preserve, &p, facts);
        assert!(keep.issues.is_empty() && keep.rules.is_empty());
        assert!(!keep.steps.contains(&Step::Firewall));
    }
    assert!(facts.validate().is_ok());
    facts.firewall_audit.entries[0].ports = "80;unexpected".into();
    assert_eq!(facts.validate(), Err(Problem::Unsupported));
    facts.firewall_audit.entries[0].ports = "80".into();
    facts.firewall_audit.entries[0].source = "not an IP".into();
    assert_eq!(facts.validate(), Err(Problem::Unsupported));
    let mut current = example();
    current.facts.rules = profile().rules;
    let mut no_ports = profile();
    no_ports.rules.clear();
    assert_eq!(
        choice(Mode::Merge, &no_ports, &current.facts).rules,
        profile().rules
    );
    assert!(choice(Mode::Replace, &no_ports, &current.facts)
        .rules
        .is_empty());
}

#[tokio::test]
async fn firewall_approval_is_bound_to_a_preview_and_explicit_for_replacement() {
    let f = Fixture::new().await;
    let mut state = existing_firewall();
    let request = |mut request: Value| {
        request["profile"] = json!(Profile {
            updates: false,
            docker: false,
            ..profile()
        });
        request
    };
    let route = |plan: &Value| format!("setup/{}/apply", plan["id"].as_str().unwrap());
    for invalid in [
        Value::Null,
        json!({"mode":"replace"}),
        json!({"mode":"preserve","confirmReplace":true}),
        json!({"mode":"merge","rules":[]}),
        json!({"mode":"invalid"}),
    ] {
        let (plan, _) = f.preview(&request(f.challenge().await), &state).await;
        assert_eq!(plan["firewallMode"], "preserve");
        assert_eq!(plan["choices"].as_array().unwrap().len(), 3);
        assert!(!plan.to_string().contains(&state.firewall_hash));
        call(&f.app, "POST", &route(&plan), &f.owner, invalid, 400).await;
        f.apply(&plan, 410).await;
    }
    for mode in ["preserve", "merge", "replace"] {
        let (plan, mut pipe) = f.preview(&request(f.challenge().await), &state).await;
        let job = call(
            &f.app,
            "POST",
            &route(&plan),
            &f.owner,
            json!({"mode":mode,"confirmReplace":mode=="replace"}),
            200,
        )
        .await;
        assert!(job["plan"].get("choices").is_none());
        assert_eq!(job["plan"]["firewallMode"], mode);
        let steps = &job["plan"]["steps"];
        inspected(&mut pipe, &state).await;
        if mode == "preserve" {
            assert_eq!(*steps, json!(["check", "agent", "finish"]));
            assert!(matches!(receive(&mut pipe).await, Action::Agent { .. }));
        } else {
            assert_eq!(
                *steps,
                json!(["check", "firewall", "verify", "agent", "finish"])
            );
            let Action::Arm {
                mode: actual,
                proof,
                ..
            } = receive(&mut pipe).await
            else {
                panic!()
            };
            assert_eq!(json!(actual), mode);
            assert_eq!(proof, state.firewall_hash);
        }
        pipe.send(&Err::<(), Problem>(Problem::Changed))
            .await
            .unwrap();
        drop(pipe);
        assert_eq!(f.finished(&plan).await["status"], "failed");
    }
    state
        .facts
        .firewall_audit
        .reasons
        .push(super::firewall::Reason::Firewalld);
    let (plan, _) = f.preview(&request(f.challenge().await), &state).await;
    let blocked = call(
        &f.app,
        "POST",
        &route(&plan),
        &f.owner,
        json!({"mode":"replace","confirmReplace":true}),
        400,
    )
    .await;
    assert_eq!(blocked["error"], "firewallConflict");
}

#[tokio::test]
async fn failed_operations_keep_their_step_and_require_a_fresh_plan() {
    let f = Fixture::new().await;
    let state = example();
    for (step, problem) in [
        (Step::Updates, Problem::Packages),
        (Step::Docker, Problem::Docker),
        (Step::Hardening, Problem::Access),
        (Step::Agent, Problem::Agent),
    ] {
        let mut req = f.challenge().await;
        req["profile"] = json!(Profile {
            updates: step == Step::Updates,
            docker: step == Step::Docker,
            disable_root: step == Step::Hardening,
            ..Default::default()
        });
        if step == Step::Hardening {
            req["access"]["method"] = json!("key");
        }
        let (plan, mut pipe) = f.preview(&req, &state).await;
        let (stale, _pending) = f.preview(&f.challenge().await, &state).await;
        f.apply(&plan, 200).await;
        inspected(&mut pipe, &state).await;
        if step == Step::Hardening {
            assert!(matches!(
                receive(&mut pipe).await,
                Action::Arm {
                    hardening: true,
                    ..
                }
            ));
            ok(&mut pipe).await;
        }
        assert!(matches!(
            (step, receive(&mut pipe).await),
            (Step::Updates, Action::Updates)
                | (Step::Docker, Action::Docker)
                | (Step::Hardening, Action::Hardening { .. })
                | (Step::Agent, Action::Agent { .. })
        ));
        pipe.send(&Err::<(), _>(problem)).await.unwrap();
        if step == Step::Hardening {
            assert!(matches!(receive(&mut pipe).await, Action::Restore { .. }));
            ok(&mut pipe).await;
            assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
            pipe.send(&Err::<(), _>(Problem::Unreachable))
                .await
                .unwrap();
        } else {
            inspected(&mut pipe, &state).await;
        }
        let failed = f.finished(&plan).await;
        assert_eq!(failed["status"], "failed");
        assert_eq!(failed["current"], json!(step));
        assert_eq!(failed["completed"], json!(["check"]));
        assert!(failed["durations"][json!(step).as_str().unwrap()].is_u64());
        if step == Step::Hardening {
            assert_eq!(failed["problem"], "unknown");
            assert_eq!(failed["cause"], "access");
            assert!(!failed["restoreBy"].is_null());
            assert!(failed["result"].is_null());
        } else {
            assert_eq!(failed["problem"], json!(problem));
        }
        f.apply(&plan, 410).await;
        f.apply(&stale, 410).await;
        call(&f.app, "POST", "setup/preview", &f.owner, req, 410).await;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM invitations")
                .fetch_one(&f.app.db)
                .await
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn finish_requires_the_enrolled_agent_and_recovery_preserves_unknown_access() {
    let f = Fixture::new().await;
    let invite = call(
        &f.app,
        "POST",
        "enrollments",
        &f.owner,
        json!({"name":"node","country":"GB","city":"London"}),
        200,
    )
    .await;
    let mut report = Report {
        ram: 4.,
        cores: 2,
        ..Default::default()
    };
    report.system.hostname = "node".to_owned();
    let node = call(
        &f.app,
        "POST",
        "agent/enroll",
        invite["token"].as_str().unwrap(),
        json!(report),
        200,
    )
    .await;
    let mut state = example();
    state.facts.agent = true;
    state.agent_hash = digest(node["key"].as_str().unwrap());

    for correct in [false, true] {
        let mut req = f.challenge().await;
        req["info"] = Value::Null;
        req["serverId"] = node["id"].clone();
        req["profile"] = json!(Profile::default());
        let (plan, mut pipe) = f.preview(&req, &state).await;
        assert_eq!(plan["steps"], json!(["check", "finish"]));
        f.apply(&plan, 200).await;
        inspected(&mut pipe, &state).await;
        let mut final_state = state.clone();
        if !correct {
            final_state.agent_hash = secret();
        }
        inspected(&mut pipe, &final_state).await;
        if !correct {
            inspected(&mut pipe, &final_state).await;
        }
        let result = f.finished(&plan).await;
        assert_eq!(result["current"], "finish");
        assert!(result["durations"]["finish"].is_u64());
        if correct {
            assert_eq!(result["status"], "done");
        } else {
            assert_eq!(result["status"], "failed");
            assert_eq!(result["problem"], "agent");
        }
    }

    // Older pending jobs had no per-step timing or reboot fields. A crash
    // while rollback was pending cannot be taken as proof of restoration.
    let mut req = f.challenge().await;
    req["info"] = Value::Null;
    req["serverId"] = node["id"].clone();
    req["profile"] = json!(Profile {
        firewall: true,
        ..Default::default()
    });
    let (plan, mut pipe) = f.preview(&req, &state).await;
    f.apply(&plan, 200).await;
    inspected(&mut pipe, &state).await;
    assert!(matches!(receive(&mut pipe).await, Action::Arm { .. }));
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Firewall { .. }));
    // Exercise startup on a separate disposable database so the original
    // execution cannot race with recovery or attest to a successful restore.
    let dir = tempfile::tempdir().unwrap();
    let copy = App::open(dir.path().into(), secret()).await.unwrap();
    let id = plan["id"].as_str().unwrap();
    let pending: String = sqlx::query_scalar(
        "SELECT json_remove(report,'$.durations','$.rebootRequired') FROM setup_jobs WHERE id=?",
    )
    .bind(id)
    .fetch_one(&f.app.db)
    .await
    .unwrap();
    sqlx::query("INSERT INTO setup_jobs VALUES(?,'host','node',?,1,?3,?3,?4)")
        .bind(id)
        .bind(node["id"].as_str().unwrap())
        .bind(now())
        .bind(pending)
        .execute(&copy.db)
        .await
        .unwrap();
    super::recover(&copy).await.unwrap();
    let recovered: String = sqlx::query_scalar("SELECT report FROM setup_jobs WHERE active=0")
        .fetch_one(&copy.db)
        .await
        .unwrap();
    let job: Value = serde_json::from_str(&recovered).unwrap();
    assert_eq!(job["problem"], "unknown");
    assert_eq!(job["cause"], "interrupted");
    assert_eq!(job["current"], "firewall");
    assert!(job["result"].is_null());
    pipe.send(&Err::<(), _>(Problem::Firewall)).await.unwrap();
    assert!(matches!(receive(&mut pipe).await, Action::Restore { .. }));
    ok(&mut pipe).await;
    assert!(matches!(receive(&mut pipe).await, Action::Reconnect));
    ok(&mut pipe).await;
    inspected(&mut pipe, &state).await;
    assert_eq!(f.finished(&plan).await["problem"], "restored");
}
