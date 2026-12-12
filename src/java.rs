//! Java for the servers: Hytale needs Java 25 - found as the setting, the managed copy in `data/java`,
//! JAVA_HOME or PATH. Minecraft servers need the Java of their version (`data/java-<major>` for others).
//! Eclipse Temurin is installed from the Adoptium API.

use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::state::{InstanceConfig, JavaInfo, Loader, Shared};

pub const REQUIRED_MAJOR: u32 = 25;

fn exe_name() -> &'static str {
    if cfg!(windows) { "java.exe" } else { "java" }
}

/// Candidate `java` executables, best first.
fn candidates(state: &Shared) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let configured = state.settings.read().java_path.trim().to_string();
    if !configured.is_empty() {
        out.push(PathBuf::from(configured));
        return out; // an explicit choice is not second-guessed
    }
    if let Some(managed) = find_java_in(&state.paths.java) {
        out.push(managed);
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        out.push(Path::new(&home).join("bin").join(exe_name()));
    }
    out.push(PathBuf::from(exe_name()));
    // Javas installed the usual ways that aren't on PATH (newest-looking first)
    out.extend(installed_javas());
    out
}

/// Folders where Java installers and package managers put their JDKs/JREs.
fn install_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let home = dirs::home_dir();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                for vendor in ["Eclipse Adoptium", "Java", "Microsoft", "Zulu", "Amazon Corretto", "BellSoft", "Semeru", "Programs\\Eclipse Adoptium"] {
                    roots.push(base.join(vendor));
                }
            }
        }
        if let Some(h) = &home {
            roots.push(h.join("scoop").join("apps"));
        }
    } else {
        roots.push(PathBuf::from("/usr/lib/jvm"));
        roots.push(PathBuf::from("/opt/java"));
        roots.push(PathBuf::from("/opt"));
    }
    if let Some(h) = &home {
        roots.push(h.join(".sdkman/candidates/java"));
        roots.push(h.join(".jdks")); // IntelliJ downloads
    }
    roots
}

/// `bin/java` of every JDK/JRE in [`install_roots`] (one folder per Java, up to three levels deep,
/// e.g. `…/jdk-25/Contents/Home/bin`), sorted so higher version-looking names come first.
fn installed_javas() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in install_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            let dir = e.path();
            if !dir.is_dir() {
                continue;
            }
            for sub in [dir.clone(), dir.join("current"), dir.join("Contents").join("Home"), dir.join("libexec").join("openjdk.jdk").join("Contents").join("Home")] {
                let java = sub.join("bin").join(exe_name());
                if java.is_file() && !found.contains(&java) {
                    found.push(java);
                    break;
                }
            }
        }
    }
    // "jdk-25.0.1" before "jdk-21": compare the first number in the folder names, newest first
    let key = |p: &PathBuf| {
        p.components()
            .rev()
            .filter_map(|c| c.as_os_str().to_str())
            .find_map(|s| s.split(|c: char| !c.is_ascii_digit()).find(|n| !n.is_empty()).and_then(|n| n.parse::<u32>().ok()))
            .unwrap_or(0)
    };
    found.sort_by_key(|p| std::cmp::Reverse(key(p)));
    found
}

/// Finds `bin/java` below `dir` (a Temurin archive extracts to `jdk-25…/bin` or `…/Contents/Home/bin`).
pub fn find_java_in(dir: &Path) -> Option<PathBuf> {
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let candidate = d.join("bin").join(exe_name());
        if candidate.is_file() {
            return Some(candidate);
        }
        if depth < 4
            && let Ok(rd) = std::fs::read_dir(&d)
        {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    stack.push((e.path(), depth + 1));
                }
            }
        }
    }
    None
}

/// `openjdk version "25.0.1" 2025-10-21 LTS` -> 25 ; `java version "1.8.0_391"` -> 8
pub fn parse_major(version_output: &str) -> Option<u32> {
    let re = regex::Regex::new(r#"version "([0-9]+)(?:\.([0-9]+))?"#).ok()?;
    let c = re.captures(version_output)?;
    let first: u32 = c.get(1)?.as_str().parse().ok()?;
    if first == 1 { c.get(2).and_then(|m| m.as_str().parse().ok()) } else { Some(first) }
}

/// `java -version` results, kept per file and its modification time: starting a server shouldn't
/// re-run every Java on the machine each time.
type ProbeCache = parking_lot::Mutex<std::collections::HashMap<PathBuf, (Option<std::time::SystemTime>, String, u32)>>;

async fn probe(path: &Path) -> Result<(String, u32)> {
    static CACHE: std::sync::OnceLock<ProbeCache> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    // bare "java" (PATH) can change underneath us: only real files are cached
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if mtime.is_some()
        && let Some((t, v, m)) = cache.lock().get(path)
        && *t == mtime
    {
        return Ok((v.clone(), *m));
    }
    let (version, major) = probe_uncached(path).await?;
    if mtime.is_some() {
        cache.lock().insert(path.to_path_buf(), (mtime, version.clone(), major));
    }
    Ok((version, major))
}

async fn probe_uncached(path: &Path) -> Result<(String, u32)> {
    let mut cmd = std::process::Command::new(path);
    cmd.arg("-version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    crate::process::no_window(&mut cmd);
    let out = tokio::process::Command::from(cmd).output().await.with_context(|| format!("cannot run {}", path.display()))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
    let first = text.lines().next().unwrap_or_default().trim().to_string();
    let major = parse_major(&text).ok_or_else(|| anyhow!("unexpected `java -version` output: {first}"))?;
    Ok((first, major))
}

/// Re-detects Java and stores the result in the state (shown in Settings and before a start).
pub async fn detect(state: &Shared) -> JavaInfo {
    let mut info = JavaInfo::default();
    let mut errors = Vec::new();
    for c in candidates(state) {
        match probe(&c).await {
            Ok((version, major)) if major >= REQUIRED_MAJOR => {
                info = JavaInfo { path: c.display().to_string(), version, major, error: String::new() };
                break;
            }
            Ok((version, major)) => {
                errors.push(format!("{} is Java {major} ({version})", c.display()));
                if info.path.is_empty() {
                    info = JavaInfo { path: c.display().to_string(), version, major, error: String::new() };
                }
            }
            Err(e) => errors.push(format!("{e:#}")),
        }
    }
    if info.major < REQUIRED_MAJOR {
        info.error = if errors.is_empty() {
            format!("Java {REQUIRED_MAJOR} was not found")
        } else {
            format!("Java {REQUIRED_MAJOR} or newer is required. {}", errors.join("; "))
        };
    }
    *state.java.write() = info.clone();
    state.notify();
    info
}

/// The `java` to start servers with, or a readable error.
pub async fn require(state: &Shared) -> Result<PathBuf> {
    let info = detect(state).await;
    if info.major >= REQUIRED_MAJOR && !info.path.is_empty() {
        Ok(PathBuf::from(info.path))
    } else {
        bail!("{} - install it in Settings → Java (one click) or set its path", info.error)
    }
}

/// The JRE package in an Adoptium `assets/latest` answer: its download link and SHA-256 (lowercase).
fn temurin_package(assets: &serde_json::Value, ext: &str) -> Option<(String, String)> {
    assets.as_array()?.iter().find_map(|a| {
        let p = &a["binary"]["package"];
        let (link, sum, name) = (p["link"].as_str()?, p["checksum"].as_str()?, p["name"].as_str()?);
        let ok = a["binary"]["image_type"].as_str() == Some("jre") && name.ends_with(&format!(".{ext}")) && link.starts_with("https://") && sum.len() == 64;
        ok.then(|| (link.to_string(), sum.to_ascii_lowercase()))
    })
}

fn adoptium_os_arch() -> Result<(&'static str, &'static str, &'static str)> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        bail!("no Temurin build for this system")
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        bail!("no Temurin build for this processor")
    };
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    Ok((os, arch, ext))
}

/// A Java found on this computer, for the per-server picker.
#[derive(Clone, Debug, PartialEq)]
pub struct FoundJava {
    pub path: String,
    pub major: u32,
    /// "Hyve's own", "JAVA_HOME" or the vendor folder it was found in
    pub source: String,
}

/// Every Java Hyve can find (its own copies, JAVA_HOME, PATH, the usual install folders), each once,
/// newest version first. `java -version` results are cached, so this is cheap after the first call.
pub async fn list_all(state: &Shared) -> Vec<FoundJava> {
    let mut paths: Vec<(PathBuf, String)> = Vec::new();
    let mut own = vec![state.paths.java.clone()];
    if let Ok(rd) = std::fs::read_dir(&state.paths.root) {
        own.extend(rd.flatten().map(|e| e.path()).filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("java-"))));
    }
    for d in own {
        if let Some(j) = find_java_in(&d) {
            paths.push((j, "Hyve's own".into()));
        }
    }
    if let Ok(home) = std::env::var("JAVA_HOME") {
        paths.push((Path::new(&home).join("bin").join(exe_name()), "JAVA_HOME".into()));
    }
    for j in installed_javas() {
        let vendor = install_roots().into_iter().find(|r| j.starts_with(r)).and_then(|r| r.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_default();
        paths.push((j, vendor));
    }
    let mut out: Vec<FoundJava> = Vec::new();
    for (p, source) in paths {
        let canon = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        let path = p.display().to_string();
        if out.iter().any(|f| std::fs::canonicalize(&f.path).unwrap_or_else(|_| PathBuf::from(&f.path)) == canon) {
            continue;
        }
        if let Ok((_, major)) = probe(&p).await {
            out.push(FoundJava { path, major, source });
        }
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.major));
    out
}

/// Where Hyve keeps its own Temurin of a major version: `data/java` (25, Hytale's) or `data/java-<major>`.
pub fn managed_dir(state: &Shared, major: u32) -> PathBuf {
    if major == REQUIRED_MAJOR { state.paths.java.clone() } else { state.paths.root.join(format!("java-{major}")) }
}

/// Minecraft servers on Forge / NeoForge, and very old versions, want exactly the Java their version was
/// made for; vanilla, Fabric and Quilt run fine on anything newer.
fn exact_major(inst: &InstanceConfig) -> Option<u32> {
    let m = inst.java_major;
    (m > 0 && (matches!(inst.loader, Loader::Forge | Loader::NeoForge) || m < 17)).then_some(m)
}

pub enum McJava {
    Ready(PathBuf),
    /// Java `n` is needed and not installed
    Missing(u32),
}

/// The `java` for a Minecraft server: its own setting, else a Java of the right version (Hyve's own
/// copy of that version, the global setting, JAVA_HOME, PATH).
pub async fn pick_minecraft(state: &Shared, inst: &InstanceConfig) -> McJava {
    if !inst.java_path.trim().is_empty() {
        return McJava::Ready(PathBuf::from(inst.java_path.trim()));
    }
    let need = inst.java_major.max(8);
    let exact = exact_major(inst);
    let mut list = vec![];
    if let Some(m) = find_java_in(&managed_dir(state, need)) {
        list.push(m);
    }
    list.extend(candidates(state));
    for c in list {
        if let Ok((_, major)) = probe(&c).await
            && (major == need || (exact.is_none() && major >= need))
        {
            return McJava::Ready(c);
        }
    }
    // the newest supported Java for versions that run on anything newer
    McJava::Missing(exact.unwrap_or(need.max(REQUIRED_MAJOR)))
}

/// `pick_minecraft`, installing the missing Java first (inside a task).
pub async fn ensure_for_minecraft(state: &Shared, task: &str, inst: &InstanceConfig) -> Result<PathBuf> {
    match pick_minecraft(state, inst).await {
        McJava::Ready(p) => Ok(p),
        McJava::Missing(major) => {
            state.task_update(task, Some(&format!("Installing Java {major} for this server…")), None);
            install_major(state, task, major).await?;
            state.task_update(task, None, Some(1.0));
            match pick_minecraft(state, inst).await {
                McJava::Ready(p) => Ok(p),
                McJava::Missing(m) => bail!("Java {m} was installed but does not run"),
            }
        }
    }
}

/// Downloads Eclipse Temurin 25 (JRE) into `data/java` and selects it.
pub async fn install_temurin(state: Shared, task: String) -> Result<String> {
    install_major(&state, &task, REQUIRED_MAJOR).await?;
    let java = find_java_in(&state.paths.java).ok_or_else(|| anyhow!("the download has no bin/java"))?;
    // the managed copy is picked automatically when no explicit path is set
    let info = detect(&state).await;
    if info.major < REQUIRED_MAJOR {
        bail!("installed {} but it does not run: {}", java.display(), info.error);
    }
    Ok(format!("Java ready: {}", info.version))
}

/// Task: installs Temurin `major` (for a Minecraft server that needs it).
pub async fn install_major_task(state: Shared, task: String, major: u32) -> Result<String> {
    install_major(&state, &task, major).await?;
    Ok(format!("Java {major} is installed"))
}

/// Downloads Eclipse Temurin `major` (JRE) into `managed_dir(major)`.
pub async fn install_major(state: &Shared, task: &str, major: u32) -> Result<PathBuf> {
    let whole = state.task_range(task);
    state.task_step(task, whole, 0.0, 0.03, &format!("Looking up Java {major}…"));
    let (os, arch, ext) = adoptium_os_arch()?;
    let meta = format!("https://api.adoptium.net/v3/assets/latest/{major}/hotspot?os={os}&architecture={arch}&image_type=jre&vendor=eclipse");
    let assets: serde_json::Value = state.http.get(&meta).send().await?.error_for_status()?.json().await.context("Adoptium's answer is not readable")?;
    let (url, sha256) = temurin_package(&assets, ext).ok_or_else(|| anyhow!("Adoptium has no Temurin {major} JRE for {os}/{arch}"))?;
    state.task_log(task, format!("Downloading Temurin {major} JRE from {url}"));
    let archive = state.paths.tmp.join(format!("temurin-{major}.{ext}"));
    state.task_step(task, whole, 0.03, 0.8, &format!("Downloading Java {major}…"));
    crate::download::to_file(state, task, &url, &archive).await?;
    state.task_step(task, whole, 0.8, 0.85, "Verifying the checksum…");
    let a1 = archive.clone();
    let actual = tokio::task::spawn_blocking(move || crate::updater::sha256_file(&a1)).await??;
    if actual != sha256 {
        let _ = std::fs::remove_file(&archive);
        bail!("the Java download doesn't match Adoptium's checksum - try again");
    }
    state.task_step(task, whole, 0.85, 1.0, "Extracting…");
    let target = managed_dir(state, major);
    let a2 = archive.clone();
    let (st, t) = (state.clone(), task.to_string());
    tokio::task::spawn_blocking(move || -> Result<()> {
        if target.exists() {
            std::fs::remove_dir_all(&target)?;
        }
        std::fs::create_dir_all(&target)?;
        if a2.extension().is_some_and(|e| e == "zip") {
            crate::archive::extract_zip(&a2, &target, |p| st.task_update(&t, None, Some(p)))
        } else {
            let f = std::fs::File::open(&a2)?;
            tar::Archive::new(flate2::read::GzDecoder::new(f)).unpack(&target)?;
            Ok(())
        }
    })
    .await??;
    let _ = std::fs::remove_file(&archive);
    find_java_in(&managed_dir(state, major)).ok_or_else(|| anyhow!("the download has no bin/java"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_jre_package_with_its_checksum() {
        let sum = "A".repeat(64);
        let v = serde_json::json!([
            {"binary": {"image_type": "jdk", "package": {"link": "https://x/jdk.zip", "checksum": sum, "name": "jdk.zip"}}},
            {"binary": {"image_type": "jre", "package": {"link": "https://x/jre.zip", "checksum": sum, "name": "jre.zip"}}}
        ]);
        assert_eq!(temurin_package(&v, "zip"), Some(("https://x/jre.zip".into(), "a".repeat(64))));
        assert_eq!(temurin_package(&v, "tar.gz"), None);
        assert_eq!(temurin_package(&serde_json::json!({}), "zip"), None);
    }

    #[test]
    fn parses_java_versions() {
        assert_eq!(parse_major("openjdk version \"25.0.1\" 2025-10-21 LTS\nOpenJDK Runtime"), Some(25));
        assert_eq!(parse_major("java version \"1.8.0_391\""), Some(8));
        assert_eq!(parse_major("openjdk version \"21\" 2023-09-19"), Some(21));
        assert_eq!(parse_major("nonsense"), None);
    }

    #[test]
    fn finds_java_in_nested_folders() {
        let dir = std::env::temp_dir().join(format!("hyo-java-{}", crate::state::new_id()));
        let bin = dir.join("jdk-25.0.1+8-jre").join("Contents").join("Home").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(exe_name()), b"").unwrap();
        assert_eq!(find_java_in(&dir), Some(bin.join(exe_name())));
        let _ = std::fs::remove_dir_all(dir);
    }
}
