//! Exercise the rendered installer in a temporary filesystem without root,
//! external downloads or a live service manager.
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Fixture(TempDir);

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for name in [
            "bin",
            "run/systemd/system",
            "etc/systemd/system",
            "usr/local/bin",
        ] {
            fs::create_dir_all(dir.join(name)).unwrap();
        }
        script(&dir.join("bin/id"), "echo 0");
        script(
            &dir.join("bin/uname"),
            r#"if [ "$#" = 0 ]; then echo Linux; else echo "$ARCH"; fi"#,
        );
        script(
            &dir.join("bin/systemctl"),
            r#"
case "$1" in
  --version) echo systemd 250 ;;
  restart)
    if [ -e "$ROOT/fail" ]; then
      mv "$ROOT/fail" "$ROOT/failed"
      exit 1
    fi ;;
esac"#,
        );
        script(
            &dir.join("bin/curl"),
            r#"
while [ "$1" != "-o" ]; do
  case "$1" in https://*) echo "$1" > "$ROOT/url" ;; esac
  shift
done
cp "$ROOT/payload" "$2""#,
        );
        script(
            &dir.join("payload"),
            r#"
case "$1" in
  enroll) test ! -e "$3"; printf '%064d\n' 1 > "$3"; echo enroll >> "$ROOT/actions" ;;
  check) echo check >> "$ROOT/actions" ;;
  *) exit 1 ;;
esac"#,
        );
        let hash = format!(
            "{:x}",
            Sha256::digest(fs::read(dir.join("payload")).unwrap())
        );
        let mut install = include_str!("../install.sh")
            .replace("@ENGICLOUD_DOMAIN@", "example.invalid")
            .replace("@AMD64@", &hash)
            .replace("@ARM64@", &hash)
            .replace(
                "= 0:600",
                &format!("= {}:600", fs::metadata(dir).unwrap().uid()),
            );
        for root in ["/etc/", "/run/", "/usr/local/"] {
            install = install.replace(root, &format!("{}{root}", dir.display()));
        }
        script(&dir.join("install.sh"), &install);
        Self(tmp)
    }

    fn run(&self, arch: &str, upgrade: bool) -> Output {
        let dir = self.0.path();
        let mut cmd = Command::new("sh");
        cmd.arg(dir.join("install.sh"))
            .env_clear()
            .env("ROOT", dir)
            .env("ARCH", arch)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", dir.display()));
        if upgrade {
            cmd.arg("--upgrade");
        }
        let output = cmd.output().unwrap();
        for bytes in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains(&format!("{:064}", 1)));
        }
        output
    }
}

#[test]
fn both_architectures_and_explicit_upgrade_preserve_identity() {
    for (machine, artifact) in [("x86_64", "x86_64"), ("arm64", "aarch64")] {
        let f = Fixture::new();
        let dir = f.0.path();
        assert!(f.run(machine, false).status.success());
        let key = dir.join("etc/engicloud-agent/key");
        let identity = key.metadata().unwrap();
        assert_eq!(identity.mode() & 0o777, 0o600);
        assert!(fs::read_to_string(dir.join("url"))
            .unwrap()
            .trim_end()
            .ends_with(artifact));
        assert!(!f.run(machine, false).status.success());
        assert!(f.run(machine, true).status.success());
        assert_eq!(identity.ino(), key.metadata().unwrap().ino());
        assert_eq!(
            fs::read_to_string(dir.join("actions")).unwrap(),
            "enroll\ncheck\n"
        );
        assert_eq!(fs::read_to_string(&key).unwrap(), format!("{:064}\n", 1));
        fs::write(&key, "invalid").unwrap();
        assert!(!f.run(machine, true).status.success());
        assert_eq!(fs::read_to_string(&key).unwrap(), "invalid");
    }
}

#[test]
fn wrong_digest_conflicting_api_and_failed_restart_do_not_replace_service() {
    let f = Fixture::new();
    let dir = f.0.path();
    assert!(f.run("aarch64", false).status.success());
    let unit = dir.join("etc/systemd/system/engicloud-agent.service");
    let exe = dir.join("usr/local/bin/engicloud-agent");
    let old = fs::read_to_string(&unit)
        .unwrap()
        .replace("StateDirectory=engicloud-agent\n", "");
    fs::write(&exe, "previous").unwrap();
    fs::write(&unit, old.replace("example.invalid", "other.invalid")).unwrap();
    assert!(!f.run("aarch64", true).status.success());
    fs::write(&unit, &old).unwrap();
    fs::write(dir.join("fail"), "").unwrap();
    assert!(!f.run("aarch64", true).status.success());
    assert!(dir.join("failed").is_file());
    assert_eq!(fs::read_to_string(&unit).unwrap(), old);
    assert_eq!(fs::read_to_string(&exe).unwrap(), "previous");
    fs::write(dir.join("payload"), "wrong release").unwrap();
    assert!(!f.run("aarch64", true).status.success());
    assert_eq!(fs::read_to_string(&exe).unwrap(), "previous");
}
