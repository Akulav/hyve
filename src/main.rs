//! Hyve - run and manage Hytale and Minecraft servers from one place. Made by Akulav.
//!
//! One program, two faces: with a display it opens a desktop window (native on Windows, a browser
//! app window on Linux); without one (a Linux server over SSH, `--headless`) it serves the same UI on a
//! local web server and prints where to open it.

#![cfg_attr(all(windows, feature = "desktop", not(debug_assertions)), windows_subsystem = "windows")]

mod account;
mod actions;
mod archive;
mod auth;
mod backup;
mod browser;
#[cfg(native_window)]
mod desktop;
mod download;
mod instance;
mod java;
mod login;
mod memory;
mod mcprops;
mod minecraft;
mod net;
mod process;
mod selfinstall;
mod sizing;
mod state;
mod telemetry;
mod ui;
mod updater;
mod versions;
mod web;

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::OnceLock;

use state::{AppState, Mode, Paths, Shared, VERSION};

const HELP: &str = "Hyve - run and manage Hytale and Minecraft servers. Made by Akulav.

Usage: hyve [options]

  --headless          serve the web UI only (default when there is no display)
  --desktop           open the desktop window even if no display was detected
  --port <n>          web UI port (default 7520, or the one in Settings)
  --host <ip>         address the web UI listens on (headless default 0.0.0.0, desktop 127.0.0.1)
  --data-dir <path>   where instances, versions and backups live
  --print-url         print the web UI addresses (and the setup code while no password is set) and quit
  --reset-password    forget the web panel password and sign every browser out (stop Hyve first)
  --install           Linux: install this program for your user, then quit
  --install-dir <path>  with --install: the install folder (the program and all its data go there)
  --uninstall         Linux: remove the installed program (add --delete-data to remove the data too)
  --version           print the version and quit
  --help              this text
";

#[derive(Debug, Default, PartialEq)]
struct Args {
    headless: bool,
    desktop: bool,
    port: Option<u16>,
    host: Option<IpAddr>,
    data_dir: Option<PathBuf>,
    print_url: bool,
    reset_password: bool,
    install: bool,
    install_dir: Option<PathBuf>,
    uninstall: bool,
    delete_data: bool,
    version: bool,
    help: bool,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--headless" => a.headless = true,
            "--desktop" => a.desktop = true,
            "--port" => a.port = Some(value("--port")?.parse().map_err(|_| "--port needs a number".to_string())?),
            "--host" => a.host = Some(value("--host")?.parse().map_err(|_| "--host needs an IP address".to_string())?),
            "--data-dir" => a.data_dir = Some(PathBuf::from(value("--data-dir")?)),
            "--print-url" => a.print_url = true,
            "--reset-password" => a.reset_password = true,
            "--install" => a.install = true,
            "--install-dir" => a.install_dir = Some(PathBuf::from(value("--install-dir")?)),
            "--uninstall" => a.uninstall = true,
            "--delete-data" => a.delete_data = true,
            "--version" | "-V" => a.version = true,
            "--help" | "-h" => a.help = true,
            "--after-update" => {}
            other => return Err(format!("unknown option {other} (see --help)")),
        }
    }
    Ok(a)
}

/// Fills what the command line left open from the environment: `HYVE_PORT` / `HYVE_HOST` /
/// `HYVE_DATA_DIR` always, and in headless mode also the plain `PORT` / `HOST` / `DATA_DIR` that hosts like
/// AutoNode, systemd units or containers hand a web app. Command-line flags win.
fn apply_env(a: &mut Args, mode: Mode, env: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    let get = |name: &str| {
        env(&format!("HYVE_{name}"))
            .or_else(|| if mode == Mode::Headless { env(name) } else { None })
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    if a.port.is_none()
        && let Some(v) = get("PORT")
    {
        a.port = Some(v.parse().map_err(|_| format!("PORT / HYVE_PORT must be a port number, not {v:?}"))?);
    }
    if a.host.is_none()
        && let Some(v) = get("HOST")
    {
        a.host = Some(v.parse().map_err(|_| format!("HOST / HYVE_HOST must be an IP address, not {v:?}"))?);
    }
    if a.data_dir.is_none() {
        a.data_dir = get("DATA_DIR").map(PathBuf::from);
    }
    Ok(())
}

/// Is there a screen to open a window on?
fn has_display() -> bool {
    if cfg!(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd")) {
        ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|x| !x.is_empty()))
    } else {
        true
    }
}

fn pick_mode(args: &Args) -> Mode {
    if args.headless || args.print_url || args.reset_password || args.install || args.uninstall {
        Mode::Headless
    } else if args.desktop || has_display() {
        Mode::Desktop
    } else {
        Mode::Headless
    }
}

// --- log file -------------------------------------------------------------------------------------

/// The log file, its folder and how big it is. Hyve can run for months (a headless server): the file
/// is rotated whenever it passes `LOG_MAX`, keeping one previous file.
struct LogFile {
    file: Option<std::fs::File>,
    dir: std::path::PathBuf,
    size: u64,
}

const LOG_MAX: u64 = 5 * 1024 * 1024;

static LOG: OnceLock<parking_lot::Mutex<LogFile>> = OnceLock::new();

fn open_log(dir: &std::path::Path) -> (Option<std::fs::File>, u64) {
    let path = dir.join("hyve.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX) {
        let _ = std::fs::rename(&path, dir.join("hyve.old.log"));
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok();
    let size = file.as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len()).unwrap_or(0);
    (file, size)
}

fn init_log(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    let (file, size) = open_log(dir);
    let _ = LOG.set(parking_lot::Mutex::new(LogFile { file, dir: dir.to_path_buf(), size }));
}

/// Writes a line to the log file (and stderr).
pub fn logln(msg: &str) {
    let line = format!("{} {msg}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    eprintln!("{line}");
    if let Some(m) = LOG.get() {
        let mut log = m.lock();
        if log.size > LOG_MAX {
            log.file = None; // closed before the rename (Windows can't rename an open file)
            let (file, size) = open_log(&log.dir.clone());
            (log.file, log.size) = (file, size);
        }
        if let Some(f) = log.file.as_mut()
            && writeln!(f, "{line}").is_ok()
        {
            log.size += line.len() as u64 + 1;
        }
    }
}

/// A release build for Windows has no console; reuse the one it was started from (if any) so
/// `--headless`, `--version` and `--print-url` can print.
fn attach_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn urls_for(host: IpAddr, port: u16) -> Vec<String> {
    let mut out = vec![format!("http://127.0.0.1:{port}/")];
    if host.is_unspecified() {
        if let Some(ip) = net::lan_ip() {
            out.push(format!("http://{ip}:{port}/"));
        }
    } else if !host.is_loopback() {
        out = vec![format!("http://{host}:{port}/")];
    }
    out
}

fn banner(state: &Shared, host: IpAddr) {
    let urls = state.urls.read().clone();
    let line = "─".repeat(68);
    println!("
 {line}");
    println!("  Hyve {VERSION} · Made by Akulav");
    println!("  Headless mode: the web UI is served here instead of a window.");
    println!(" {line}");
    for (i, u) in urls.iter().enumerate() {
        println!("  {}  {u}", if i == 0 { "Local:  " } else { "Network:" });
    }
    if host.is_loopback() {
        // only this computer can connect: a reverse proxy (AutoNode, nginx, Caddy…) publishes the panel
        println!("  Behind a proxy (AutoNode, nginx…): open your site's address.");
    }
    println!(" {line}");
    match auth::setup_code(state) {
        Some(code) => {
            println!("  First visit: choose a password with this setup code:  {code}");
            println!(" {line}");
        }
        None => println!("  Sign in with the panel's password (forgot it? hyve --reset-password)."),
    }
    println!("  Data:     {}", state.paths.root.display());
    println!("  Press Ctrl+C to quit (running servers are stopped cleanly).");
    println!(" {line}
");
    let _ = std::io::stdout().flush();
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut args = match parse_args(&raw) {
        Ok(a) => a,
        Err(e) => {
            attach_console();
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let mode = pick_mode(&args);
    if args.help || args.version || mode == Mode::Headless {
        attach_console();
    }
    if let Err(e) = apply_env(&mut args, mode, |k| std::env::var(k).ok()) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    if args.help {
        print!("{HELP}");
        return;
    }
    if args.version {
        println!("hyve {VERSION}");
        return;
    }
    if args.install || args.uninstall {
        let r = if args.install { selfinstall::install_cli(args.install_dir.clone()) } else { selfinstall::uninstall_cli(args.delete_data) };
        match r {
            Ok(msg) => println!("{msg}"),
            Err(e) => {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
        }
        return;
    }

    let (root, data_note) = match args.data_dir.clone() {
        Some(d) => (d, None),
        None => Paths::default_root(),
    };
    if args.reset_password {
        match auth::reset_password_files(&root) {
            Ok(code) => println!(
                "The web panel password is gone and every browser is signed out.
Start Hyve and choose a new password with the setup code {code}"
            ),
            Err(e) => {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    let paths = Paths::new(root);
    init_log(&paths.logs);
    if let Some(note) = data_note {
        logln(&format!("data folder: {note}"));
    }
    // right after an update the old copy may still be stopping its servers: wait for it
    let wait = if raw.iter().any(|a| a == "--after-update") { 90 } else { 3 };
    if let Err(e) = lock_data_folder(&paths.root, std::time::Duration::from_secs(wait)) {
        logln(&format!("cannot start: {e:#}"));
        std::process::exit(1);
    }
    clear_tmp(&paths.tmp, &paths.backups);
    tune_allocator();
    // Hyve mostly waits (servers, sockets, timers): a few workers are plenty, and every idle thread costs memory
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).clamp(2, 4);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(workers)
        .max_blocking_threads(32)
        .thread_keep_alive(std::time::Duration::from_secs(5))
        .thread_name("hyve")
        .build()
        .expect("tokio runtime");
    let state = match AppState::load(paths, mode, runtime.handle().clone()) {
        Ok(s) => s,
        Err(e) => {
            logln(&format!("cannot start: {e:#}"));
            std::process::exit(1);
        }
    };
    let (port, host) = {
        let s = state.settings.read();
        let host = args.host.unwrap_or(match mode {
            Mode::Headless => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            Mode::Desktop if s.lan_access => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            Mode::Desktop => IpAddr::V4(Ipv4Addr::LOCALHOST),
        });
        (args.port.unwrap_or(s.web_port), host)
    };
    let token = state.settings.read().web_token.clone();
    if args.print_url {
        for u in urls_for(host, port) {
            println!("{u}");
        }
        if let Some(code) = auth::setup_code(&state) {
            println!("setup code: {code}");
        }
        return;
    }

    logln(&format!("Hyve {VERSION} starting ({mode:?}), data in {}", state.paths.root.display()));
    updater::cleanup(&state);
    let addr = match runtime.block_on(web::serve(state.clone(), host, port)) {
        Ok(a) => a,
        Err(e) => {
            logln(&format!("cannot start the web server: {e:#}"));
            std::process::exit(1);
        }
    };
    *state.urls.write() = urls_for(host, addr.port());
    if let Some(code) = auth::setup_code(&state) {
        logln(&format!("web panel setup code (choose the password with it): {code}"));
    }
    logln(&format!("web UI on {addr}"));

    telemetry::spawn(state.clone());
    updater::spawn_background(state.clone());
    account::spawn_keepalive(state.clone());
    net::spawn_public_ip(state.clone());
    {
        let st = state.clone();
        runtime.spawn(async move {
            java::detect(&st).await;
        });
    }

    if mode == Mode::Desktop {
        // Linux copies run from Downloads offer to install themselves (dashboard banner)
        let st = state.clone();
        runtime.spawn_blocking(move || {
            *st.install_offer.write() = selfinstall::check();
            st.notify();
        });
    }

    let url = format!("http://127.0.0.1:{}/?token={token}", addr.port());
    match mode {
        #[cfg(native_window)]
        Mode::Desktop => {
            // the runtime keeps running on its worker threads while the window owns the main thread
            let _guard = runtime.enter();
            desktop::run(state, url);
        }
        _ => {
            if mode == Mode::Desktop {
                browser::open(&state, &url);
            } else {
                banner(&state, host);
            }
            runtime.block_on(async {
                let st = state.clone();
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = st.quit.notified() => {}
                    _ = terminate() => {}
                }
                st.quitting.store(true, std::sync::atomic::Ordering::Relaxed);
                println!("Stopping servers…");
                process::stop_all(&st).await;
            });
            logln("bye");
        }
    }
}

/// One Hyve per data folder: two would both write the same settings and instances, and start the same
/// servers twice. The lock is held until the program ends (the OS releases it even after a crash).
fn lock_data_folder(root: &std::path::Path, wait: std::time::Duration) -> anyhow::Result<()> {
    std::fs::create_dir_all(root)?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(root.join("hyve.lock"))?;
    let until = std::time::Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => {
                std::mem::forget(file); // keep it locked for the rest of the run
                return Ok(());
            }
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(250)),
            Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!("another Hyve is already running with the data folder {}", root.display()),
            Err(std::fs::TryLockError::Error(e)) => {
                // a file system without locks: carry on as before rather than refuse to start
                logln(&format!("data folder lock unavailable ({e}) - make sure only one Hyve uses {}", root.display()));
                return Ok(());
            }
        }
    }
}

/// `data/tmp` only holds work in progress (downloads, extractions, upload pieces): whatever is there at start
/// was left by a run that ended in the middle (a crash, a power cut) and can be several GB.
/// Removes what an interrupted run left: everything in `data/tmp`, and half-written backups
/// (`<backups>/<server>/*.zip.part`: a backup that was running when Hyve was closed).
fn clear_tmp(tmp: &std::path::Path, backups: &std::path::Path) {
    let mut freed = 0usize;
    for e in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let p = e.path();
        let gone = if e.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        freed += usize::from(gone.is_ok());
    }
    for dir in std::fs::read_dir(backups).into_iter().flatten().flatten() {
        for e in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            if e.file_name().to_string_lossy().ends_with(".part") && e.file_type().is_ok_and(|t| t.is_file()) {
                freed += usize::from(std::fs::remove_file(e.path()).is_ok());
            }
        }
    }
    if freed > 0 {
        logln(&format!("removed {freed} leftover temporary item(s) from an earlier run"));
    }
}

#[cfg(unix)]
async fn terminate() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut s) => {
            s.recv().await;
        }
        Err(_) => std::future::pending::<()>().await,
    }
}

#[cfg(not(unix))]
async fn terminate() {
    std::future::pending::<()>().await
}

/// glibc gives every thread that allocates its own 64 MB arena and keeps freed memory: two arenas are plenty
/// for Hyve, and [`trim_memory`] hands what is free back to the system.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_allocator() {
    // SAFETY: plain libc calls before any other thread exists
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn tune_allocator() {}

/// Returns freed heap memory to the system (glibc keeps it otherwise). Called by the telemetry thread.
pub fn trim_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim is thread-safe
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn parses_command_line() {
        let a = parse_args(&s(&["--headless", "--port", "9000", "--host", "0.0.0.0", "--data-dir", "/srv/hyo"])).unwrap();
        assert!(a.headless);
        assert_eq!(a.port, Some(9000));
        assert_eq!(a.host, Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));
        assert_eq!(a.data_dir, Some(PathBuf::from("/srv/hyo")));
        assert!(parse_args(&s(&["--port"])).is_err());
        assert!(parse_args(&s(&["--bogus"])).is_err());
        assert_eq!(parse_args(&s(&["--after-update"])).unwrap(), Args::default());
        let u = parse_args(&s(&["--uninstall", "--delete-data"])).unwrap();
        assert!(u.uninstall && u.delete_data && !u.install);
    }

    #[test]
    fn environment_fills_what_flags_leave_open() {
        let env = |k: &str| match k {
            "PORT" => Some("4012".to_string()),
            "HOST" => Some("127.0.0.1".to_string()),
            "DATA_DIR" => Some("/var/lib/autonode/data/hyve".to_string()),
            _ => None,
        };
        // AutoNode-style variables in headless mode
        let mut a = Args::default();
        apply_env(&mut a, Mode::Headless, env).unwrap();
        assert_eq!(a.port, Some(4012));
        assert_eq!(a.host, Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert_eq!(a.data_dir, Some(PathBuf::from("/var/lib/autonode/data/hyve")));
        // a desktop session ignores a stray PORT / DATA_DIR from the shell
        let mut a = Args::default();
        apply_env(&mut a, Mode::Desktop, env).unwrap();
        assert_eq!(a, Args::default());
        // flags win, HYVE_* beats the plain names and also works on the desktop
        let mut a = Args { port: Some(9000), ..Default::default() };
        apply_env(&mut a, Mode::Desktop, |k| (k == "HYVE_PORT" || k == "HYVE_DATA_DIR").then(|| "8000".to_string())).unwrap();
        assert_eq!(a.port, Some(9000));
        assert_eq!(a.data_dir, Some(PathBuf::from("8000")));
        assert!(apply_env(&mut Args::default(), Mode::Headless, |k| (k == "PORT").then(|| "http".to_string())).is_err());
    }

    #[test]
    fn headless_flag_wins() {
        let a = Args { headless: true, desktop: true, ..Default::default() };
        assert_eq!(pick_mode(&a), Mode::Headless);
        assert_eq!(pick_mode(&Args { install: true, desktop: true, ..Default::default() }), Mode::Headless);
        assert_eq!(pick_mode(&Args { desktop: true, ..Default::default() }), Mode::Desktop);
    }

    #[test]
    fn urls_are_plain_addresses() {
        let u = urls_for(IpAddr::V4(Ipv4Addr::LOCALHOST), 7520);
        assert_eq!(u, vec!["http://127.0.0.1:7520/".to_string()]);
        let u = urls_for(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 80);
        assert_eq!(u, vec!["http://10.0.0.5:80/".to_string()]);
    }
}
