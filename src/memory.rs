//! Linux: what the service's memory is made of, and handing the file cache back once Hyve is idle.
//!
//! systemd (and AutoNode, which shows its `MemoryCurrent`) counts everything charged to the service's
//! cgroup: Hyve's own memory, the Java servers while they run, and the **file cache** of every file they
//! read or wrote (worlds saved on stop, logs, jars, the Java runtime, Hytale's 3.3 GB `Assets.zip`). The
//! cache stays charged after a server stops, so each start / stop made an idle Hyve look bigger. After
//! the last server stops (and tasks end), Hyve writes the data folder's pending changes to disk, tells the
//! kernel it may drop those pages, asks the cgroup to reclaim the rest of its cache (when the kernel lets
//! it), and logs the breakdown before and after.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

/// The parts of the service's memory that matter here (bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// The whole service (cgroup `memory.current`).
    pub service: u64,
    /// Program memory of every process in the service (Hyve, and Java while it runs).
    pub anon: u64,
    /// File cache charged to the service.
    pub file: u64,
    /// Files in RAM-backed folders (`/tmp` on tmpfs, `/dev/shm`): only deleting them frees this.
    pub shmem: u64,
}

/// The cgroup v2 path in `/proc/self/cgroup` (`0::/system.slice/hyve.service`).
pub fn parse_cgroup_path(text: &str) -> Option<String> {
    text.lines().find_map(|l| l.strip_prefix("0::")).map(|p| p.trim().to_string()).filter(|p| p.starts_with('/'))
}

/// `anon`, `file` and `shmem` from a cgroup's `memory.stat`.
pub fn parse_stat(text: &str, service: u64) -> Usage {
    let mut u = Usage { service, ..Default::default() };
    for l in text.lines() {
        let mut it = l.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next().and_then(|v| v.parse::<u64>().ok())) else { continue };
        match k {
            "anon" => u.anon = v,
            "file" => u.file = v,
            "shmem" => u.shmem = v,
            _ => {}
        }
    }
    u
}

/// A cgroup memory limit file's value (`memory.max` / `memory.high`): bytes, or None for "max".
pub fn parse_limit(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().filter(|&b| b > 0 && b < 1 << 60) // larger = "no limit"
}

/// The RAM Hyve's servers can really use, in MB: the machine's (`machine_mb`), or less when the
/// service or its container is capped (systemd's `MemoryMax` / `MemoryHigh`, an LXC / Docker limit).
/// The heap sizing, the "fits in RAM" check and the panel use this.
pub fn usable_ram_mb(machine_mb: u64) -> u64 {
    match cgroup_limit_bytes() {
        Some(b) if machine_mb == 0 => b / (1024 * 1024),
        Some(b) => machine_mb.min(b / (1024 * 1024)),
        None => machine_mb,
    }
}

#[cfg(target_os = "linux")]
fn cgroup_limit_bytes() -> Option<u64> {
    linux::limit()
}

#[cfg(not(target_os = "linux"))]
fn cgroup_limit_bytes() -> Option<u64> {
    None
}

fn mb(b: u64) -> String {
    format!("{} MB", b / (1024 * 1024))
}

/// "service 626 MB → 41 MB (file cache 580 MB → 3 MB, programs 36 MB, tmp files 0 MB)".
pub fn describe(before: Usage, after: Usage) -> String {
    let mut s = format!(
        "service memory {} → {} (file cache {} → {}, programs {}, files in RAM folders {})",
        mb(before.service),
        mb(after.service),
        mb(before.file),
        mb(after.file),
        mb(after.anon),
        mb(after.shmem)
    );
    if after.shmem > 64 * 1024 * 1024 {
        s.push_str(" - files in /tmp or /dev/shm hold memory until they are deleted");
    }
    s
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::path::{Path, PathBuf};

    fn cgroup_dir() -> Option<PathBuf> {
        let path = parse_cgroup_path(&std::fs::read_to_string("/proc/self/cgroup").ok()?)?;
        let dir = PathBuf::from(format!("/sys/fs/cgroup{path}"));
        dir.join("memory.stat").is_file().then_some(dir)
    }

    /// The tightest `memory.max` / `memory.high` from Hyve's cgroup up to the root (a container's own
    /// limit sits on its root cgroup, seen as `/sys/fs/cgroup` inside it).
    pub fn limit() -> Option<u64> {
        let path = parse_cgroup_path(&std::fs::read_to_string("/proc/self/cgroup").ok()?)?;
        let root = Path::new("/sys/fs/cgroup");
        let mut dir = root.join(path.trim_start_matches('/'));
        let mut best: Option<u64> = None;
        loop {
            for f in ["memory.max", "memory.high"] {
                if let Some(b) = std::fs::read_to_string(dir.join(f)).ok().as_deref().and_then(parse_limit) {
                    best = Some(best.map_or(b, |x| x.min(b)));
                }
            }
            if dir == root || !dir.pop() || !dir.starts_with(root) {
                break;
            }
        }
        best
    }

    pub fn usage() -> Option<Usage> {
        let dir = cgroup_dir()?;
        let service = std::fs::read_to_string(dir.join("memory.current")).ok()?.trim().parse().ok()?;
        Some(parse_stat(&std::fs::read_to_string(dir.join("memory.stat")).ok()?, service))
    }

    /// Asks the kernel to drop up to `bytes` of the service's cache (`memory.reclaim`, Linux 5.19+; needs
    /// write access to the cgroup, which a root service has). Program memory is left alone where the kernel
    /// supports `swappiness=0`; without it, nothing but Hyve's few MB could be swapped (no server runs).
    /// Returns what happened, for the log.
    fn reclaim(bytes: u64) -> String {
        let Some(dir) = cgroup_dir() else { return "no cgroup found".into() };
        let file = dir.join("memory.reclaim");
        if !file.exists() {
            return "the kernel has no memory.reclaim (Linux 5.19+)".into();
        }
        let mut res = std::fs::write(&file, format!("{bytes} swappiness=0"));
        if matches!(&res, Err(e) if e.raw_os_error() == Some(libc::EINVAL)) {
            res = std::fs::write(&file, bytes.to_string()); // kernels before 6.x take no swappiness=
        }
        match res {
            Ok(()) => "reclaim ok".into(),
            // asked for all of it; EAGAIN = the kernel freed what it could, but not everything
            Err(e) if e.raw_os_error() == Some(libc::EAGAIN) => "reclaim partial".into(),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => "reclaim not allowed (the service isn't root)".into(),
            Err(e) => format!("reclaim failed: {e}"),
        }
    }

    /// Hyve's own resident memory.
    pub fn own_rss() -> u64 {
        let pages: u64 = std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| s.split_whitespace().nth(1)?.parse().ok()).unwrap_or(0);
        // SAFETY: sysconf has no preconditions
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
        pages * page
    }

    pub fn release(root: &Path) -> String {
        let before = usage();
        let (files, _) = crate::archive::release_file_cache(root);
        let reclaimed = match usage() {
            Some(u) if u.file > 16 * 1024 * 1024 => reclaim(u.file),
            Some(_) => "little cache left".into(),
            None => "no cgroup memory files".into(),
        };
        let rss = mb(own_rss());
        match (before, usage()) {
            (Some(b), Some(a)) => format!("idle: released the file cache ({files} files in the data folder, {reclaimed}); {}; Hyve itself {rss}", describe(b, a)),
            _ => format!("idle: released the file cache of {files} files in the data folder ({reclaimed}); Hyve itself {rss}"),
        }
    }
}

/// Hands the file cache back (Linux; see the module notes). Returns the line for the log.
#[cfg(target_os = "linux")]
pub fn release_idle_cache(root: &std::path::Path) -> Option<String> {
    Some(linux::release(root))
}

/// Windows doesn't charge the file cache to a program: nothing to do.
#[cfg(not(target_os = "linux"))]
pub fn release_idle_cache(_root: &std::path::Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_memory_limits() {
        assert_eq!(parse_limit("max
"), None);
        assert_eq!(parse_limit("17179869184
"), Some(17_179_869_184));
        assert_eq!(parse_limit("0"), None);
        assert_eq!(parse_limit("9223372036854771712"), None); // "no limit" on cgroup v1
    }

    #[test]
    fn reads_the_cgroup_and_its_memory() {
        assert_eq!(parse_cgroup_path("0::/system.slice/autonode-hyve.service\n").as_deref(), Some("/system.slice/autonode-hyve.service"));
        assert_eq!(parse_cgroup_path("12:memory:/x\n"), None);
        let u = parse_stat("anon 37748736\nfile 608174080\nkernel 1000\nshmem 0\nfile_mapped 5\n", 650_000_000);
        assert_eq!(u, Usage { service: 650_000_000, anon: 37_748_736, file: 608_174_080, shmem: 0 });
        let after = Usage { service: 40 << 20, anon: 36 << 20, file: 3 << 20, shmem: 0 };
        let line = describe(u, after);
        assert!(line.contains("619 MB → 40 MB") && line.contains("file cache 580 MB → 3 MB") && line.contains("programs 36 MB"), "{line}");
        assert!(describe(u, Usage { shmem: 200 << 20, ..after }).contains("/tmp"));
    }
}
