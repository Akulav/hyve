//! Shared application state: data folders, settings, the instance registry, the live runtime of each
//! server, background tasks and change notifications for the UI.

use anyhow::{Context, Result};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{mpsc, watch};

pub const APP_NAME: &str = "Hyve";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const USER_AGENT: &str = concat!("Hyve/", env!("CARGO_PKG_VERSION"), " (+https://github.com/Akulav/hyve)");
/// Default Hytale server port (UDP, QUIC).
pub const DEFAULT_GAME_PORT: u16 = 5520;
/// Default Minecraft (Java Edition) server port (TCP).
pub const DEFAULT_MC_PORT: u16 = 25565;
/// Default port of the orchestrator's own web UI.
pub const DEFAULT_WEB_PORT: u16 = 7520;
/// Lines of console output kept in memory per instance.
pub const LOG_CAP: usize = 2000;
/// Longest console line kept (bytes).
pub const LOG_LINE_MAX: usize = 4096;
/// Telemetry samples kept per instance (one every 2 s: 3 minutes).
pub const HISTORY_CAP: usize = 90;

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..8].to_string()
}

pub fn new_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

// ---------------------------------------------------------------------------------------------
// Folders
// ---------------------------------------------------------------------------------------------

/// Everything the orchestrator writes lives under one data folder.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    pub instances: PathBuf,
    pub versions: PathBuf,
    pub backups: PathBuf,
    pub tools: PathBuf,
    pub java: PathBuf,
    pub logs: PathBuf,
    pub tmp: PathBuf,
    pub updates: PathBuf,
    /// Minecraft downloads: vanilla server jars by version (`minecraft/vanilla/<version>/server.jar`).
    pub minecraft: PathBuf,
}

impl Paths {
    pub fn new(root: PathBuf) -> Self {
        Self {
            minecraft: root.join("minecraft"),
            instances: root.join("instances"),
            versions: root.join("versions"),
            backups: root.join("backups"),
            tools: root.join("tools"),
            java: root.join("java"),
            logs: root.join("logs"),
            tmp: root.join("tmp"),
            updates: root.join("updates"),
            root,
        }
    }

    /// The per-user location: `%LOCALAPPDATA%\Hyve\data`, `~/.local/share/Hyve/data`,
    /// `~/Library/Application Support/Hyve/data`. Used only when the program's own folder can't hold
    /// the data (a read-only folder, a build from source).
    pub fn user_root() -> PathBuf {
        dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP_NAME).join("data")
    }

    /// Where the data goes by default: a `data` folder next to the program, i.e. in the folder chosen
    /// at install time. Returns the folder and a note for the log (a fallback).
    pub fn default_root() -> (PathBuf, Option<String>) {
        let fallback = Self::user_root();
        match std::env::current_exe() {
            Ok(exe) => Self::choose_root(&exe, fallback),
            Err(_) => (fallback, None),
        }
    }

    /// `default_root` for a given program path and per-user folder (testable).
    pub fn choose_root(exe: &Path, fallback: PathBuf) -> (PathBuf, Option<String>) {
        if crate::updater::self_built(exe) {
            return (fallback, None);
        }
        let Some(dir) = exe.parent().map(Path::to_path_buf) else { return (fallback, None) };
        let here = dir.join("data");
        if here.is_dir() || here == fallback {
            return (here, None);
        }
        if !writable(&dir) {
            return (fallback.clone(), Some(format!("{} is read-only: data stays in {}", dir.display(), fallback.display())));
        }
        (here, None)
    }

    pub fn create_all(&self) -> Result<()> {
        for d in [&self.root, &self.instances, &self.versions, &self.backups, &self.tools, &self.java, &self.logs, &self.tmp] {
            std::fs::create_dir_all(d).with_context(|| format!("cannot create {}", d.display()))?;
        }
        Ok(())
    }

    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.instances.join(id)
    }

    /// The Hytale server's working directory (universe/, mods/, config.json, ...).
    pub fn server_dir(&self, id: &str) -> PathBuf {
        self.instance_dir(id).join("server")
    }

    pub fn backup_dir(&self, id: &str) -> PathBuf {
        self.backups.join(id)
    }

    fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    fn registry_file(&self) -> PathBuf {
        self.root.join("instances.json")
    }
}

/// Copy a file or a whole folder tree.
fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Move a folder: a rename on the same drive; across drives (`C:` → `D:`) it is copied and then the
/// original is deleted. A failed copy removes the partial copy and leaves the original as it was.
pub fn move_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    if std::fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    if let Err(e) = copy_tree(src, dst) {
        let _ = std::fs::remove_dir_all(dst);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(src);
    Ok(())
}

/// Can we create files in `dir`?
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".hyve-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

// ---------------------------------------------------------------------------------------------
// Settings & instance registry (persisted as JSON)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Path to a Java 25 `java` executable; empty = automatic (managed Java, JAVA_HOME, PATH).
    pub java_path: String,
    /// Port of the web UI.
    pub web_port: u16,
    /// Desktop mode: also accept connections from other computers (headless always does).
    pub lan_access: bool,
    /// The desktop window's private link (`?token=`), honoured only from this computer.
    pub web_token: String,
    /// Web panel password (Argon2 PHC hash); empty until someone sets one.
    pub web_password: String,
    /// One-time code that lets the first visitor choose the password (printed in the log; empty once used).
    pub web_setup_code: String,
    /// Look for a new Hyve release on GitHub at start and every 6 hours.
    pub check_updates: bool,
    /// Override the console patterns that detect players joining / leaving (regex, group 1 = name).
    pub join_pattern: String,
    pub leave_pattern: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            java_path: String::new(),
            web_port: DEFAULT_WEB_PORT,
            lan_access: false,
            web_token: new_token(),
            web_password: String::new(),
            web_setup_code: String::new(),
            check_updates: true,
            join_pattern: String::new(),
            leave_pattern: String::new(),
        }
    }
}

/// Which game an instance runs. Instances from before Minecraft support have no `game` field: Hytale.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    #[default]
    Hytale,
    Minecraft,
}

impl Game {
    pub fn label(self) -> &'static str {
        match self {
            Game::Hytale => "Hytale",
            Game::Minecraft => "Minecraft",
        }
    }
    pub fn default_port(self) -> u16 {
        match self {
            Game::Hytale => DEFAULT_GAME_PORT,
            Game::Minecraft => DEFAULT_MC_PORT,
        }
    }
    /// Hytale talks QUIC over UDP, Minecraft Java plain TCP.
    pub fn protocol(self) -> &'static str {
        match self {
            Game::Hytale => "UDP",
            Game::Minecraft => "TCP",
        }
    }
}

/// Minecraft server software.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Loader {
    #[default]
    Vanilla,
    Fabric,
    Quilt,
    Forge,
    NeoForge,
}

impl Loader {
    pub const ALL: [Loader; 5] = [Loader::Vanilla, Loader::Fabric, Loader::Quilt, Loader::Forge, Loader::NeoForge];
    pub fn label(self) -> &'static str {
        match self {
            Loader::Vanilla => "Vanilla",
            Loader::Fabric => "Fabric",
            Loader::Quilt => "Quilt",
            Loader::Forge => "Forge",
            Loader::NeoForge => "NeoForge",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Loader::Vanilla => "vanilla",
            Loader::Fabric => "fabric",
            Loader::Quilt => "quilt",
            Loader::Forge => "forge",
            Loader::NeoForge => "neoforge",
        }
    }
    pub fn from_key(k: &str) -> Loader {
        Loader::ALL.into_iter().find(|l| l.key() == k).unwrap_or_default()
    }
    pub fn has_mods(self) -> bool {
        self != Loader::Vanilla
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InstanceConfig {
    pub id: String,
    pub name: String,
    pub game: Game,
    /// Hytale: server version from the local version cache (`versions/<version>`).
    /// Minecraft: the game version (`1.21.4`, `26.3`, a snapshot id).
    pub version: String,
    /// Minecraft: server software and its version (empty for vanilla).
    pub loader: Loader,
    pub loader_version: String,
    /// Minecraft: the Java major version Mojang lists for the game version (0 = unknown).
    pub java_major: u32,
    /// Minecraft: what follows the JVM options to launch the installed server (`-jar server.jar`,
    /// `@libraries/…/win_args.txt`). Empty until the install task is done.
    pub launch: Vec<String>,
    /// This server's own `java` (blank = automatic).
    pub java_path: String,
    /// Channel used by "Update": `release` or `pre-release`.
    pub patchline: String,
    /// UDP port (QUIC) the server binds to on 0.0.0.0.
    pub port: u16,
    pub min_memory_mb: u32,
    pub max_memory_mb: u32,
    /// `--auth-mode offline` (LAN tests without Hytale authentication).
    pub offline_auth: bool,
    /// Use the shipped ahead-of-time cache (`-XX:AOTCache=HytaleServer.aot`) for faster boots.
    pub use_aot: bool,
    pub disable_sentry: bool,
    /// Restart automatically when the server crashes (not after a normal stop).
    pub auto_restart: bool,
    /// How long the last start took until the server said it was ready (ms): the start bar's estimate.
    pub last_start_ms: u64,
    /// Tune the garbage collector and heap to this computer (`sizing::tuned_jvm_flags`).
    pub auto_tune: bool,
    pub jvm_args: String,
    pub server_args: String,
    /// Players made operator through the orchestrator.
    pub operators: Vec<String>,
    pub created_at: i64,
}

impl Default for InstanceConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            game: Game::Hytale,
            version: String::new(),
            loader: Loader::Vanilla,
            loader_version: String::new(),
            java_major: 0,
            launch: Vec::new(),
            java_path: String::new(),
            patchline: "release".into(),
            port: DEFAULT_GAME_PORT,
            min_memory_mb: 2048,
            max_memory_mb: 4096,
            offline_auth: false,
            use_aot: true,
            disable_sentry: false,
            auto_restart: false,
            last_start_ms: 0,
            auto_tune: true,
            jvm_args: String::new(),
            server_args: String::new(),
            operators: Vec::new(),
            created_at: 0,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Live state
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Default)]
pub enum Status {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Stopped => "Stopped",
            Status::Starting => "Starting",
            Status::Running => "Running",
            Status::Stopping => "Stopping",
            Status::Crashed => "Crashed",
        }
    }
    pub fn css(self) -> &'static str {
        match self {
            Status::Stopped => "stopped",
            Status::Starting | Status::Stopping => "busy",
            Status::Running => "running",
            Status::Crashed => "crashed",
        }
    }
    pub fn is_active(self) -> bool {
        matches!(self, Status::Starting | Status::Running | Status::Stopping)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LogKind {
    Out,
    Err,
    /// a line written by the orchestrator itself (start, stop, commands)
    System,
    /// a command typed by the user
    Input,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LogLine {
    pub seq: u64,
    pub kind: LogKind,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Sample {
    pub at: i64,
    /// share of the whole machine (0-100)
    pub cpu: f32,
    pub ram_mb: u64,
    pub players: usize,
}

/// What a running (or recently stopped) server looks like right now.
#[derive(Default)]
pub struct Runtime {
    pub status: Status,
    pub pid: Option<u32>,
    pub started_at: Option<i64>,
    pub stdin: Option<mpsc::UnboundedSender<String>>,
    pub kill: Option<mpsc::UnboundedSender<()>>,
    pub stop_requested: bool,
    pub log: VecDeque<LogLine>,
    pub log_seq: u64,
    pub players: BTreeSet<String>,
    pub cpu: f32,
    pub ram_mb: u64,
    pub history: VecDeque<Sample>,
    /// device-login link printed by `/auth login device`
    pub auth_url: Option<String>,
    pub auth_code: Option<String>,
    pub needs_auth: bool,
    /// a device sign-in was started in this run (automatically or by the button)
    pub auth_requested: bool,
    /// the sign-in page was opened in the browser (desktop mode)
    pub auth_opened: bool,
    pub last_exit: Option<i32>,
    pub crash_times: Vec<i64>,
}

impl Runtime {
    pub fn push_log(&mut self, kind: LogKind, text: impl Into<String>) {
        self.log_seq += 1;
        let mut text = text.into();
        // a server can print enormous lines (stack dumps, JSON): keep the start of each
        if text.len() > LOG_LINE_MAX {
            let mut cut = LOG_LINE_MAX;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push_str(" …");
        }
        self.log.push_back(LogLine { seq: self.log_seq, kind, text });
        while self.log.len() > LOG_CAP {
            self.log.pop_front();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum TaskStatus {
    Running,
    Done,
    Failed,
}

/// A Hytale device sign-in waiting for the user: open `url` (it already carries the code) and approve.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LoginPrompt {
    pub url: String,
    pub code: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Task {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    /// 0..1 when known
    pub progress: Option<f32>,
    pub message: String,
    pub log: Vec<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    /// instance the task belongs to (if any)
    pub instance: Option<String>,
    /// the task waits for a Hytale sign-in (the downloader's device code)
    pub login: Option<LoginPrompt>,
    /// the part of the bar the current step fills: a step's own 0..1 progress is mapped into it, so a
    /// task of several steps (back up, download, install, start) fills one bar from start to end
    #[serde(skip)]
    pub range: (f32, f32),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct HostStats {
    pub cpu: f32,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub cpus: usize,
    /// (cpu %, ram %, players online across all servers)
    pub history: VecDeque<(f32, f32, f32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct JavaInfo {
    pub path: String,
    pub version: String,
    pub major: u32,
    pub error: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Desktop,
    Headless,
}

pub struct AppState {
    pub paths: Paths,
    pub settings: RwLock<Settings>,
    pub instances: RwLock<Vec<InstanceConfig>>,
    pub runtimes: RwLock<HashMap<String, Runtime>>,
    pub tasks: RwLock<Vec<Task>>,
    pub host: RwLock<HostStats>,
    pub java: RwLock<JavaInfo>,
    pub updates: RwLock<crate::updater::UpdateInfo>,
    pub http: reqwest::Client,
    /// main multi-threaded runtime (UI sessions run on their own small runtimes)
    pub rt: tokio::runtime::Handle,
    pub mode: Mode,
    /// how to reach the web UI, e.g. http://127.0.0.1:7520/ (plus the LAN address when it listens there)
    pub urls: RwLock<Vec<String>>,
    /// signed-in browsers (see `auth`)
    pub sessions: RwLock<Vec<crate::auth::Session>>,
    /// this network's public IP (for the "copy public address" button)
    pub public_ip: RwLock<Option<String>>,
    /// Minecraft versions and loader versions (fetched when the UI needs them)
    pub mc_catalog: RwLock<crate::minecraft::Catalog>,
    /// Linux: this program runs from outside its install location (offer to install / update)
    pub install_offer: RwLock<Option<crate::selfinstall::Offer>>,
    changes: watch::Sender<u64>,
    pub quitting: AtomicBool,
    pub quit: tokio::sync::Notify,
    /// When disk-heavy work last ended (a server stopped, a task finished), ms; 0 = nothing pending.
    /// The telemetry thread releases the file cache a minute later, once nothing runs.
    pub io_settled_at: std::sync::atomic::AtomicI64,
}

pub type Shared = Arc<AppState>;

impl AppState {
    pub fn load(paths: Paths, mode: Mode, rt: tokio::runtime::Handle) -> Result<Shared> {
        paths.create_all()?;
        let mut settings: Settings = load_or_keep(&paths.settings_file());
        if settings.web_token.len() < 32 {
            settings.web_token = new_token();
        }
        let instances: Vec<InstanceConfig> = load_or_keep(&paths.registry_file());
        let sessions = crate::auth::load_sessions(&paths.root);
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(std::time::Duration::from_secs(20))
            // a server that stops answering mid-response fails the request instead of hanging its task
            .read_timeout(std::time::Duration::from_secs(60))
            .build()?;
        let (changes, _) = watch::channel(0u64);
        let state = Arc::new(Self {
            paths,
            settings: RwLock::new(settings),
            instances: RwLock::new(instances),
            runtimes: RwLock::new(HashMap::new()),
            tasks: RwLock::new(Vec::new()),
            host: RwLock::new(HostStats::default()),
            java: RwLock::new(JavaInfo::default()),
            updates: RwLock::new(Default::default()),
            http,
            rt,
            mode,
            urls: RwLock::new(Vec::new()),
            sessions: RwLock::new(sessions),
            public_ip: RwLock::new(None),
            mc_catalog: RwLock::new(Default::default()),
            install_offer: RwLock::new(None),
            changes,
            quitting: AtomicBool::new(false),
            quit: tokio::sync::Notify::new(),
            io_settled_at: std::sync::atomic::AtomicI64::new(0),
        });
        state.save_settings()?;
        Ok(state)
    }

    /// Tells every open UI that something changed.
    pub fn notify(&self) {
        self.changes.send_modify(|v| *v = v.wrapping_add(1));
    }

    /// Open panels (each LiveView page subscribes to changes).
    pub fn watchers(&self) -> usize {
        self.changes.receiver_count()
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub fn save_settings(&self) -> Result<()> {
        // the snapshot is taken under the save lock: the last file written always holds the newest state
        let _g = SAVES.lock();
        let s = self.settings.read().clone();
        write_json_locked(&self.paths.settings_file(), &s)
    }

    pub fn save_instances(&self) -> Result<()> {
        let _g = SAVES.lock();
        let list = self.instances.read().clone();
        write_json_locked(&self.paths.registry_file(), &list)
    }

    pub fn instance(&self, id: &str) -> Option<InstanceConfig> {
        self.instances.read().iter().find(|i| i.id == id).cloned()
    }

    pub fn update_instance(&self, id: &str, f: impl FnOnce(&mut InstanceConfig)) -> Result<()> {
        {
            let mut list = self.instances.write();
            let inst = list.iter_mut().find(|i| i.id == id).ok_or_else(|| anyhow::anyhow!("instance not found"))?;
            f(inst);
        }
        self.save_instances()?;
        self.notify();
        Ok(())
    }

    pub fn status(&self, id: &str) -> Status {
        self.runtimes.read().get(id).map(|r| r.status).unwrap_or_default()
    }

    pub fn with_runtime<T>(&self, id: &str, f: impl FnOnce(&mut Runtime) -> T) -> T {
        let mut map = self.runtimes.write();
        f(map.entry(id.to_string()).or_default())
    }

    pub fn system_log(&self, id: &str, text: impl Into<String>) {
        let text = text.into();
        crate::logln(&format!("[{id}] {text}"));
        self.with_runtime(id, |r| r.push_log(LogKind::System, text));
        self.notify();
    }

    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::Relaxed)
    }

    /// Asks the program to end (window closed, Ctrl+C, update installed). Servers are stopped first.
    pub fn request_quit(&self) {
        self.quitting.store(true, Ordering::Relaxed);
        self.quit.notify_waiters();
        self.quit.notify_one();
    }

    // --- tasks -----------------------------------------------------------------------------------

    pub fn task_start(&self, title: impl Into<String>, instance: Option<&str>) -> String {
        let id = new_id();
        let mut tasks = self.tasks.write();
        tasks.insert(
            0,
            Task {
                id: id.clone(),
                title: title.into(),
                status: TaskStatus::Running,
                progress: None,
                message: "Starting…".into(),
                log: Vec::new(),
                started_at: now_ms(),
                ended_at: None,
                instance: instance.map(str::to_string),
                login: None,
                range: (0.0, 1.0),
            },
        );
        // keep the 40 newest, but never forget a task that is still running (it guards its instance)
        let mut kept = 0;
        tasks.retain(|t| {
            kept += 1;
            kept <= 40 || t.status == TaskStatus::Running
        });
        drop(tasks);
        self.notify();
        id
    }

    /// Sets a task's message and/or the progress (0..1) of its current step. The bar only moves forward,
    /// and the UI is only told when something visible changed (a zip of thousands of files reports often).
    pub fn task_update(&self, id: &str, message: Option<&str>, progress: Option<f32>) {
        let mut changed = false;
        if let Some(t) = self.tasks.write().iter_mut().find(|t| t.id == id) {
            if let Some(m) = message
                && t.message != m
            {
                t.message = m.to_string();
                changed = true;
            }
            if let Some(p) = progress {
                let (lo, hi) = t.range;
                let v = lo + (hi - lo) * p.clamp(0.0, 1.0);
                let cur = t.progress.unwrap_or(-1.0);
                if v > cur + 0.002 || (v >= hi && v > cur) {
                    t.progress = Some(v);
                    changed = true;
                }
            }
        }
        if changed {
            self.notify();
        }
    }

    /// Forgets the tasks that ended (the Tasks page's "Clear finished").
    pub fn clear_finished_tasks(&self) {
        self.tasks.write().retain(|t| t.ended_at.is_none());
        self.notify();
    }

    /// The part of the bar a task's current step fills (see [`Task::range`]).
    pub fn task_range(&self, id: &str) -> (f32, f32) {
        self.tasks.read().iter().find(|t| t.id == id).map(|t| t.range).unwrap_or((0.0, 1.0))
    }

    /// Starts a step that fills `a..b` (0..1) of `outer` - the range the caller was given, from
    /// [`task_range`](Self::task_range) - with a message. The bar jumps to the step's start.
    pub fn task_step(&self, id: &str, outer: (f32, f32), a: f32, b: f32, message: &str) {
        let (lo, hi) = outer;
        let range = (lo + (hi - lo) * a, lo + (hi - lo) * b);
        if let Some(t) = self.tasks.write().iter_mut().find(|t| t.id == id) {
            t.range = range;
        }
        self.task_update(id, Some(message), Some(0.0));
    }

    pub fn task_log(&self, id: &str, line: impl Into<String>) {
        let line = line.into();
        if let Some(t) = self.tasks.write().iter_mut().find(|t| t.id == id) {
            t.log.push(line);
            if t.log.len() > 400 {
                t.log.remove(0);
            }
        }
        self.notify();
    }

    /// Shows (Some) or clears (None) a sign-in prompt on a task.
    pub fn task_login(&self, id: &str, login: Option<LoginPrompt>) {
        if let Some(t) = self.tasks.write().iter_mut().find(|t| t.id == id) {
            t.login = login;
        }
        self.notify();
    }

    /// Disk-heavy work just ended: the file cache it left can be released once Hyve is idle.
    pub fn io_settled(&self) {
        self.io_settled_at.store(now_ms(), Ordering::Relaxed);
    }

    pub fn task_finish(&self, id: &str, result: &Result<String>) {
        self.io_settled();
        if let Some(t) = self.tasks.write().iter_mut().find(|t| t.id == id) {
            t.ended_at = Some(now_ms());
            t.login = None;
            match result {
                Ok(msg) => {
                    t.status = TaskStatus::Done;
                    t.progress = Some(1.0);
                    t.message = msg.clone();
                }
                Err(e) => {
                    t.status = TaskStatus::Failed;
                    t.message = format!("{e:#}");
                }
            }
            crate::logln(&format!("[task] {}: {}", t.title, t.message));
        }
        self.notify();
    }

    pub fn running_task_for(&self, instance: &str) -> Option<Task> {
        self.tasks.read().iter().find(|t| t.status == TaskStatus::Running && t.instance.as_deref() == Some(instance)).cloned()
    }
}

/// Runs `job` as a background task shown in the UI's task list.
pub fn spawn_task<F, Fut>(state: &Shared, title: impl Into<String>, instance: Option<&str>, job: F) -> String
where
    F: FnOnce(Shared, String) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<String>> + Send + 'static,
{
    let id = state.task_start(title, instance);
    let (st, tid) = (state.clone(), id.clone());
    state.rt.spawn(async move {
        // run on its own so a panic ends the task as failed instead of leaving it "running" for ever
        let result = match tokio::spawn(job(st.clone(), tid.clone())).await {
            Ok(r) => r,
            Err(e) => Err(anyhow::anyhow!("the task stopped unexpectedly ({e})")),
        };
        st.task_finish(&tid, &result);
    });
    id
}

// ---------------------------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------------------------

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Reads a JSON file, or the default when it is missing. A file that exists but can't be read (damaged,
/// or written by a newer version) is first copied to `<name>.broken-<time>`, because the next save would
/// otherwise replace it with the empty default and lose it for good.
pub fn load_or_keep<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    let Ok(text) = std::fs::read_to_string(path) else {
        if path.exists() {
            crate::logln(&format!("cannot read {}: starting empty", path.display()));
        }
        return T::default();
    };
    match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            let mut keep = path.as_os_str().to_owned();
            keep.push(format!(".broken-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            let copied = std::fs::copy(path, &keep).is_ok();
            crate::logln(&format!(
                "{} is damaged ({e}){}",
                path.display(),
                if copied { format!(" - kept a copy as {}", PathBuf::from(&keep).display()) } else { String::new() }
            ));
            T::default()
        }
    }
}

/// Writes atomically (temp file + rename) so a crash never leaves half a file.
/// One JSON save at a time: two at once would write the same `.tmp` file together and could swap a mix of
/// both in.
static SAVES: parking_lot::Mutex<()> = parking_lot::const_mutex(());

/// Writes `value` as JSON: to `<file>.tmp`, flushed to disk, then swapped in (never a half-written file,
/// not even after a power cut).
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let _g = SAVES.lock();
    write_json_locked(path, value)
}

/// `write_json` of a snapshot taken under the save lock (shared state saved from several threads: the
/// newest snapshot is always the one that ends up in the file).
pub fn save_snapshot<T: Serialize>(path: &Path, snapshot: impl FnOnce() -> T) -> Result<()> {
    let _g = SAVES.lock();
    write_json_locked(path, &snapshot())
}

fn write_json_locked<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    write_private(&tmp, &serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

/// Writes a file only its owner can read on Linux (settings, sign-in sessions and account tokens live in
/// these files). Windows: the per-user data folder's permissions already apply.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{bytes} B") } else { format!("{v:.1} {}", UNITS[i]) }
}

pub fn human_duration(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    let (d, h, m, sec) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60, s % 60);
    if d > 0 {
        format!("{d}d {h}h {m}m")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {sec}s")
    } else {
        format!("{sec}s")
    }
}

pub fn fmt_time(ms: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_millis_opt(ms).single().map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_steps_fill_one_bar_forward() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let root = std::env::temp_dir().join(format!("hyve-steps-{}", new_id()));
        let st = AppState::load(Paths::new(root.clone()), Mode::Headless, rt.handle().clone()).unwrap();
        let t = st.task_start("Update", None);
        let p = |st: &AppState| st.tasks.read()[0].progress.unwrap_or(-1.0);
        st.task_step(&t, (0.0, 1.0), 0.6, 1.0, "Updating…");
        let whole = st.task_range(&t);
        st.task_step(&t, whole, 0.0, 0.5, "Backing up…"); // 60 %..80 %
        st.task_update(&t, None, Some(0.5));
        assert!((p(&st) - 0.7).abs() < 1e-4);
        st.task_update(&t, None, Some(0.1)); // never backwards
        assert!((p(&st) - 0.7).abs() < 1e-4);
        st.task_step(&t, whole, 0.5, 1.0, "Installing…");
        st.task_update(&t, None, Some(1.0));
        assert!((p(&st) - 1.0).abs() < 1e-4);
        assert_eq!(st.tasks.read()[0].message, "Installing…");
        drop(st);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn formats_sizes_and_durations() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
        assert_eq!(human_duration(59_000), "59s");
        assert_eq!(human_duration(61_000), "1m 1s");
        assert_eq!(human_duration(3_726_000), "1h 2m");
        assert_eq!(human_duration(90_000_000), "1d 1h 0m");
    }

    #[test]
    fn settings_fill_missing_fields() {
        let s: Settings = serde_json::from_str(r#"{"web_port": 9000}"#).unwrap();
        assert_eq!(s.web_port, 9000);
        assert!(s.check_updates);
        let i: InstanceConfig = serde_json::from_str(r#"{"id": "a", "name": "x"}"#).unwrap();
        assert_eq!(i.port, DEFAULT_GAME_PORT);
        assert_eq!(i.patchline, "release");
        // instances from before Minecraft support are Hytale servers
        assert_eq!(i.game, Game::Hytale);
        let m: InstanceConfig = serde_json::from_str(r#"{"id": "b", "game": "minecraft", "loader": "neoforge"}"#).unwrap();
        assert_eq!((m.game, m.loader), (Game::Minecraft, Loader::NeoForge));
        assert_eq!(serde_json::to_value(Loader::NeoForge).unwrap(), "neoforge");
        assert_eq!(Loader::from_key("quilt"), Loader::Quilt);
    }

    #[test]
    fn data_lives_next_to_the_installed_program() {
        let t = std::env::temp_dir().join(format!("hyo-root-{}", new_id()));
        let app = t.join("Games").join("Hyve");
        let per_user = t.join("LocalAppData").join("Hyve").join("data");
        std::fs::create_dir_all(&app).unwrap();
        let exe = app.join("hyve.exe");
        std::fs::write(&exe, b"").unwrap();

        // data next to the program, and a per-user folder is never touched
        std::fs::create_dir_all(per_user.join("instances")).unwrap();
        assert_eq!(Paths::choose_root(&exe, per_user.clone()), (app.join("data"), None));
        assert!(per_user.join("instances").is_dir());

        // a build from source uses the per-user folder
        let dev = t.join("repo").join("target").join("debug").join("hyve.exe");
        assert_eq!(Paths::choose_root(&dev, per_user.clone()).0, per_user);
        let _ = std::fs::remove_dir_all(t);
    }

    #[test]
    fn json_roundtrip_is_atomic() {
        let dir = std::env::temp_dir().join(format!("hyo-json-{}", new_id()));
        let f = dir.join("a.json");
        write_json(&f, &vec![1, 2, 3]).unwrap();
        let back: Vec<i32> = read_json(&f).unwrap();
        assert_eq!(back, vec![1, 2, 3]);
        assert!(!f.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn damaged_registry_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("hyo-broken-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("instances.json");
        assert!(load_or_keep::<Vec<InstanceConfig>>(&f).is_empty());
        std::fs::write(&f, b"[{\"id\": \"a\", \"game\": \"bedrock\"}]").unwrap();
        assert!(load_or_keep::<Vec<InstanceConfig>>(&f).is_empty());
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("instances.json.broken-")).collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(kept[0].path()).unwrap(), std::fs::read(&f).unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
