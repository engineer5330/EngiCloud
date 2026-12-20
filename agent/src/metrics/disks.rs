use super::{speed, text};
use engicloud_protocol::Drive;
use nix::sys::statvfs::statvfs;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

pub(super) struct Device {
    name: String,
    read: u64,
    write: u64,
    ops: u64,
}
pub(super) type Devices = HashMap<String, Device>;

pub(super) fn devices(data: &str) -> Devices {
    data.lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() < 11 {
                return None;
            }
            // /proc/diskstats always counts sectors of 512 bytes.
            let field = |i: usize| fields[i].parse::<u64>().ok();
            Some((
                format!("{}:{}", fields[0], fields[1]),
                Device {
                    name: fields[2].into(),
                    read: field(5)?.checked_mul(512)?,
                    write: field(9)?.checked_mul(512)?,
                    ops: field(3)?.checked_add(field(7)?)?,
                },
            ))
        })
        .collect()
}

fn collect_io(d: &mut Drive, old: Option<&Device>, new: Option<&Device>, secs: f64) {
    d.io_available = Some(false);
    let Some((a, b)) = old.zip(new).filter(|(a, b)| a.name == b.name) else {
        return;
    };
    if let (Some(read), Some(write), Some(ops)) = (
        speed(b.read, a.read, secs),
        speed(b.write, a.write, secs),
        b.ops.checked_sub(a.ops),
    ) {
        d.io_available = Some(true);
        d.read = read;
        d.write = write;
        d.iops = (ops as f64 / secs).round() as u64;
    }
}

fn collect_inodes(d: &mut Drive, total: u64, free: u64) {
    if total > 0 && free <= total {
        d.inodes_total = Some(total);
        d.inodes_free = Some(free);
        d.inodes_used = Some(total - free);
    }
}

fn unescape(path: &str) -> String {
    path.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

pub(super) fn drives(prev: &Devices, current: &Devices, secs: f64) -> Vec<Drive> {
    let mut seen = HashSet::new();
    let mut result = vec![];
    for line in text("/proc/self/mountinfo").lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let mut f = left.split_whitespace();
        let mut fields = right.split_whitespace();
        let (Some(id), Some(mount), Some(fs), Some(name)) =
            (f.nth(2), f.nth(1), fields.next(), fields.next())
        else {
            continue;
        };
        if seen.contains(id)
            || (mount != "/"
                && (!name.starts_with("/dev/")
                    || fs == "squashfs"
                    || mount.starts_with("/var/lib/docker/")))
        {
            continue;
        }
        let mount = unescape(mount);
        let Ok(stat) = statvfs(Path::new(&mount)) else {
            continue;
        };
        if stat.blocks() == 0 || stat.fragment_size() == 0 {
            continue;
        }
        // A bind mount or a systemd sandbox may expose the same volume many times.
        seen.insert(id);
        let factor = stat.fragment_size() as f64 / 1e9;
        let mut d = Drive {
            name: unescape(name.trim_start_matches("/dev/")),
            mount,
            fs: fs.into(),
            capacity: stat.blocks() as f64 * factor,
            used: stat.blocks().saturating_sub(stat.blocks_free()) as f64 * factor,
            ..Default::default()
        };
        collect_inodes(&mut d, stat.files(), stat.files_free());
        collect_io(&mut d, prev.get(id), current.get(id), secs);
        result.push(d);
        if result.len() >= 256 {
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_disk_and_reset_are_not_idle_io() {
        let a = devices("8 0 sda 10 0 100 0 10 0 50 0 0 0 0");
        let b = devices("8 0 sda 15 0 200 0 15 0 50 0 0 0 0\n8 1 sda1 1 0 2 0 10 0 20 0");
        let mut d = Drive::default();
        collect_io(&mut d, a.get("8:1"), b.get("8:1"), 5.);
        assert_eq!(d.io_available, Some(false));
        collect_io(&mut d, b.get("8:0"), a.get("8:0"), 5.);
        assert_eq!(d.io_available, Some(false));
        collect_io(&mut d, a.get("8:0"), b.get("8:0"), 5.);
        assert_eq!(d.io_available, Some(true));
        assert_eq!((d.read, d.write, d.iops), (0.01024, 0., 2));
        collect_inodes(&mut d, 0, 0);
        assert!(d.inodes_total.is_none());
        collect_inodes(&mut d, 100, 0);
        assert_eq!(d.inodes_used, Some(100));
        assert_eq!(d.inodes_free, Some(0));
        assert_eq!(unescape("/data\\040vol\\134"), "/data vol\\");
    }
}
