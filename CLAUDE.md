# CLAUDE.md – Hyve

Hyve (made by **Akulav**) runs and manages Hytale and Minecraft (Java Edition: vanilla, Fabric, Quilt, Forge,
NeoForge) dedicated servers on **Windows x64 and Linux x64** (macOS support was removed in 0.13.0 at the owner's
request: don't bring it back). Pure Rust: tokio + axum
backend, Dioxus 0.7 **LiveView** UI (components rendered on the server, shown over a WebSocket), a wry/tao desktop
window on Windows (a Chromium-family `--app` browser window on Linux) that just displays that UI, and a
headless mode that serves it as a web panel. Dev machine: Windows 11. The GitHub repo is `Akulav/hyve` (earlier
names `hytale-server-orchestrator` / `hytale-minecraft-server-orchestrator`; GitHub redirects them, which installed
copies before 0.7 still use). Support for upgrading from the pre-0.4 HyOrchestrator name was removed in 0.7.0: don't bring it back.

## Always: bump the version, prove it works, commit
The owner wants every change set to ship as a release. For **every** change (feature, fix, cleanup):
1. Note it under `## [Unreleased]` in `CHANGELOG.md`, then run `scripts\bump-version.ps1` with `patch`
   (fixes / cleanup), `minor` (anything user-visible added) or `major` (only when asked). It updates `Cargo.toml`,
   `Cargo.lock`, `installer/hyve.iss` and turns `[Unreleased]` into the version.
   Not optional, don't ask.
2. Verify before saying it is done, and report each result honestly (paste failures):
   - `cargo clippy --all-targets -- -D warnings` **and** `cargo clippy --all-targets --no-default-features -- -D warnings`
   - `cargo test`
   - UI changes: run `target\debug\hyve.exe --headless --data-dir <scratch> --port 7600 --host 127.0.0.1`,
     open the printed address in the browser pane, choose a password with the printed setup code and exercise the change. A fake `HytaleServer.jar`
     (a tiny Java main that prints `Hytale Server Booted!`, `Adding player 'X'`, echoes stdin and exits on `/stop`)
     is enough to test start/stop/console/players/backups without real Hytale files.
   - `installer/` changed: compile it (`%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe installer\hyve.iss`).
   - workflow changed: the YAML must parse.
3. Commit as `vX.Y.Z: <short summary>` and give the user the ready-to-run git commands. Pushing the commit and the
   `vX.Y.Z` tag (the tag publishes the release) stays the user's call.

## Build & run
- `cargo build` (default feature `desktop` = native window on Windows; `cfg(native_window)` from build.rs) /
  `cargo build --no-default-features` (no native window: desktop mode uses `browser.rs` like Linux always does).
  `run.bat` builds release + setup into `dist\` and launches.
- git is not on PATH: use GitHub Desktop's `%LOCALAPPDATA%\GitHubDesktop\app-*\resources\app\git\cmd\git.exe`.
- `assets/` (style.css, app.js, logo.svg, icon.png, fonts/*.woff2) are **embedded at compile time**: rebuild after editing them.
- Icons: `scripts\make-icons.ps1` draws `assets/icon.png`, `icon.ico` (System.Drawing).
- Linux never links GTK/WebKit (wry/tao are `cfg(windows)` deps): one Linux binary for desktops
  and servers. Linux-only code (`cfg(target_os = "linux")` in process.rs / selfinstall.rs / main.rs, `cfg(unix)` in
  updater.rs / selfinstall.rs) can't be linked here, but it can be clippy-checked: point
  `CC_x86_64_unknown_linux_gnu` / `AR_x86_64_unknown_linux_gnu` at a stub that only creates the `-o` / `.a` file and run
  `cargo clippy --target x86_64-unknown-linux-gnu --all-targets -- -D warnings` (check never links).

## Releases
- The convention shared by every Akulav app (docs/RELEASING.md). `.github/workflows/ci.yml`: `version`
  (`bash .github/scripts/version.sh`: version file = newest CHANGELOG release), `checks` (setup script has the same
  version, clippy desktop + headless, tests, setup compiles) on ubuntu-22.04 / windows; for a `v*` tag also build
  Windows (setup) and Linux (one binary, checked to not link GTK/WebKit). Pushing the tag `vX.Y.Z` runs `release.yml`:
  ci.yml again → checksums (also the source archives) → release (notes = the version's CHANGELOG section).
  Tag only a commit whose version files say X.Y.Z (the workflow refuses anything else).
- **Exactly 2 binaries per release, one per OS, the same file for install and update** (owner's rule, like
  fast-file-recovery): `hyve-X.Y.Z-windows-x64-setup.exe`, `hyve-X.Y.Z-linux-x64`, plus
  `hyve-X.Y.Z-SHA256SUMS.txt`. Installed
  copies read these names (`updater::asset_name`): keep them. No .dmg, no `-headless` build, no legacy-name copies,
  except while `OLD_NAMES` in release.yml is on: copies up to 1.3.2 can only update from the pre-1.4.0 names.
  The updater only downloads from `https://github.com/Akulav/hyve/releases/download/…` (`updater::from_our_releases`).
- Linux installs itself (`selfinstall.rs`): run from outside the install, desktop mode shows a dashboard
  banner with an **install folder** field (Install / Update an older install / Just run it); `--install
  [--install-dir <folder>]`, `--uninstall [--delete-data]` in a terminal. The folder is remembered in
  `<config dir>/Hyve/install-dir`. `<folder>/hyve` (default `~/.local/share/Hyve`) + `~/.local/bin/hyve` link
  + `.desktop` + hicolor icon. Installed data =
  `<folder>/data` (owner's rule, like akulav-mc-launcher: **everything in the install folder**); data next to a
  "just run" copy moves along.
- Web sign-in (`auth.rs`, since 0.11): password (Argon2id) + `hyve_session` cookie sessions (`sessions.json`, hashes only); the
  first visitor sets the password with the setup code from the log. `?token=` is only the desktop window's private
  link, honoured from loopback without proxy headers. Never print `web_token`.
- Inno Setup (`installer/hyve.iss`): per user, folder page + desktop-icon task, `UsePreviousAppDir` so
  updates find the old folder. **Never change the AppId GUID.** Update mode: `/SILENT … /LAUNCH=1 /DIR=<dir>`.

## Layout
```
src/
  main.rs       CLI (--headless/--desktop/--port/--host/--data-dir/--print-url), mode detection, log file (rotated at 5 MB),
                start-up (data-folder lock `hyve.lock`: one Hyve per data folder, 90 s wait after an update; clears data/tmp), headless banner
  state.rs      AppState (Paths, Settings, InstanceConfig registry, per-instance Runtime, tasks, host stats), JSON persistence
                (one save at a time under `SAVES`, snapshot taken under the lock: `save_snapshot`; fsync before rename)
  web.rs        axum router: sign-in pages, session auth, LiveView WebSocket, assets, mod uploads, /api/status
  auth.rs       panel password (Argon2), setup code, cookie sessions, --reset-password
  desktop.rs    tao + wry window on http://127.0.0.1:<port> (Windows only); close = stop servers + quit
  browser.rs    Linux desktop mode: Chrome/Chromium/Edge/Brave --app window on its own profile (closing it quits), else default browser
  selfinstall.rs  Linux self-install / update of an installed copy / --install / --uninstall
  ui/           Dioxus components: mod.rs (App, sidebar, toasts, run_job), dashboard, instance (tabs), minecraft (worlds, properties, software), create, versions, settings (+About), widgets
                (instance.rs `Activity`: the bar under a server's header - running task, Starting estimate from
                `InstanceConfig::last_start_ms`, Stopping, then the result; hooks go before any early return)
  process.rs    java command line (Hytale / Minecraft launch), spawn (std Command → tokio), console pump + parsing (players, auth link, ready), stop/kill/restart, op
  minecraft.rs  Minecraft: catalog (Mojang/Fabric/Quilt/Forge/NeoForge metadata), install per loader, launch args (run.sh/run.bat parsing), worlds, backup items, EULA
  mcprops.rs    server.properties read/write in place (Java escapes) + the editor's field schema
  instance.rs   create/delete, version files copy, worlds (seed configs), mods
  versions.rs   version cache, Hytale Downloader CLI (the only source: zip/folder import was removed in 1.3.0, the launcher
                import in 0.13.5 - servers move in as a backup import + Restore)
  backup.rs     world + mods zips, restore (safety backup first; replaces only the zip's top-level items), import
                (layout detection; uploads arrive in 16 MiB pieces at /api/instances/{id}/backups/import, written one at a
                time; a repeated piece gets 409 + `have` and app.js resumes from there, retrying a piece 5 times)
  actions.rs    background tasks: 1-click update (deletes the cached version it leaves if unused), version switch, backup/restore/import, downloads, Java install
                (progress: each task has a `range` of the bar; `state.task_step(task, outer, a, b, msg)` starts a step
                filling a..b of `outer` (read with `task_range` at the step's start), `task_update(.., Some(p))` maps
                a step's own 0..1 into it and never moves back - nested helpers like backup::create just report 0..1)
  java.rs       Java detection (setting, managed copies, JAVA_HOME, PATH, then vendor/package-manager folders; `java -version` cached per file), Temurin install (Adoptium API)
  sizing.rs     RAM-aware default heap, over-commit warning, GC auto-tuning (`tuned_jvm_flags`: tuned G1, or generational
                ZGC on Java 21+ / 8+ cores / 6+ GB Minecraft heaps; Hytale stays G1 for its AOT cache; the user's JVM
                options win; tuned: Max RAM = whole budget, `heap_in_budget` keeps 1/8 (512 MB-1.5 GB) for the JVM +
                MaxDirectMemorySize, Linux servers get MALLOC_ARENA_MAX=2; `-Xms`=`-Xmx` + AlwaysPreTouch only when heap + JVM overhead fit, `heap_fits`; RAM =
                min(machine, cgroup/container limit) via `memory::usable_ram_mb`)
  account.rs    Hytale account: device-code sign-in once (client hytale-server), refresh-token rotation (saved
                under a lock), game session per server start → HYTALE_SERVER_SESSION/IDENTITY_TOKEN + --owner-uuid
  login.rs      parses sign-in prompts (downloader + server console) for the LoginCard; auto-open in desktop mode
  net.rs        LAN IP, public IP (api.ipify.org, every 30 min) for the Connect panel's Copy buttons
  telemetry.rs  2 s sampler (sysinfo): machine + per-server CPU/RAM/players history; idle (no panel, no server) = no
                sampling; on Linux it also returns freed heap to the OS (`malloc_trim`; glibc arenas capped at 2) and, a minute
                15 s after a server stop / task end with nothing running, `memory.rs` flushes + drops the data
                folder's file cache (fdatasync + posix_fadvise DONTNEED), writes the cgroup's `memory.reclaim`, and
                logs the cgroup breakdown (systemd's MemoryCurrent, shown by AutoNode, counts file cache)
  updater.rs    GitHub releases check, SHA-256 verified install, Windows setup / Unix swap + relaunch
  archive.rs    zip extract/pack, tree copy; download.rs HTTP download with task progress
assets/         style.css (dark theme in the tokens shared by Akulav's apps, from auto-node's app.css: tokens in the first :root, spacing scale in the second), app.js (drag & drop uploads, connection hint), logo.svg, icons,
                fonts/ (Geist + Geist Mono woff2 from auto-node, OFL; embedded with include_bytes, served at /assets/fonts/*)
installer/      hyve.iss
scripts/        bump-version.ps1, make-icons.ps1
```

## Hytale facts (from the official Hytale Server Manual)
- Java 25. Files: `Server/HytaleServer.jar` (+ `HytaleServer.aot`) and `Assets.zip` (~3.3 GB). Launch:
  `java -XX:AOTCache=HytaleServer.aot -jar HytaleServer.jar --assets Assets.zip --bind 0.0.0.0:5520`.
- QUIC over **UDP**, default port 5520. `--auth-mode offline`, `--disable-sentry`, `--backup*` options exist.
- Downloader CLI (Windows/Linux only): `https://downloader.hytale.com/hytale-downloader.zip`, flags `-patchline`,
  `-print-version`, `-download-path`, `-skip-update-check`; credentials kept next to it (`data/tools/hytale-downloader`).
- First server start needs `/auth login device` (link `accounts.hytale.com/device?user_code=…`).
- Real downloader output (checked 2026-11): `Please visit the following URL to authenticate:` /
  `https://oauth.accounts.hytale.com/oauth2/device/verify?user_code=XXXX` / `Authorization code: XXXX`, then it
  continues by itself; credentials in `.hytale-downloader-credentials.json` next to it. Archive contains
  `hytale-downloader-linux-amd64`, `hytale-downloader-windows-amd64.exe`, `QUICKSTART.md`.
- Sign-in prompts are parsed by `login.rs` (downloader + server): `LoginCard` in the UI, auto-open in desktop mode,
  servers auto-start `/auth login device` once per run when they report being unauthenticated and send
  `/auth persistence Encrypted` after success. Output is read with `process::read_segments` (splits on `\r` too).
- Working dir holds `universe/worlds/<name>/config.json` (`"Seed"`), `mods/`, `config.json`, `permissions.json`,
  `whitelist.json`, `bans.json`. Config files are rewritten by a running server: edit them only while stopped.
- Console commands take a leading `/` (`/op add <name>`, `/op remove`, `/stop`). We set `HYTALE_DISABLE_UPDATES=1`.
- Player join/leave lines are matched by heuristics (`process.rs` `JOIN_PATTERNS`); users can override in Settings.

## Minecraft facts (checked 2026-11)
- Instances carry `game` (`hytale` default for old configs), `loader`, `loader_version`, `java_major` (Mojang's
  `javaVersion`), `launch` (args after the JVM options, set by the install task). TCP port, default 25565.
- Mojang: `piston-meta.mojang.com/mc/game/version_manifest_v2.json` (latest release 26.3 - year-based versions since
  2026). Fabric: `meta.fabricmc.net/v2` (server launcher jar URL; only the newest loader is flagged stable). Quilt:
  `meta.quiltmc.org/v3` (per-game lists are unordered: sort) + installer `install server <mc> <loader>
  --install-dir=<dir>` → `quilt-server-launch.jar`. Forge: `promotions_slim.json` + installer `--installServer`.
  NeoForge: maven versions API; `21.1.x` → MC 1.21.1, `26.3.0.x` → 26.3; installer `--installServer`. Forge/NeoForge
  start with the `@libraries/…/{win,unix}_args.txt` from their run.bat/run.sh.
- Java: Forge/NeoForge and versions needing < 17 get exactly their Java (Temurin in `data/java-<n>`); vanilla /
  Fabric / Quilt run on any Java ≥ their requirement. Console commands have no leading `/`; stop = `stop`, save =
  `save-all flush`. Backups skip `session.lock` (locked while running on Windows).
- Tested for real (2026-11-08): vanilla 26.3 catalog, Fabric 0.20.1 / 1.21.4, Quilt / 1.21.1, NeoForge 21.1.265,
  Forge 47.4.28 / 1.20.1 all install, start ("Done (…)!" → Running), stop and back up.

## Conventions & gotchas
- Data folder (`Paths::default_root`): `data/` in the install folder (next to the program); per-user folder only for builds from source (`…/target/…`), an app straight in `Applications/`, or a
  read-only program folder. Per-user data is never moved; only a "just run" copy's own `data/` moves into the
  install folder (`state::move_tree`, copies across drives). Temporary files go to `data/tmp`, never the system temp
  folder. Never test against the real `%LOCALAPPDATA%\Hyve\data`.
- Downloads are verified: Hyve updates (the release's checksums), Mojang server jars (sha1 from the manifest), Temurin
  (SHA-256 from the Adoptium assets API). Console commands with control characters are refused (`send_command`).
- Server sign-in order: saved Hytale account (token passthrough, no prompt) → else the server's own device prompt
  (auto-started, `/auth persistence Encrypted` after success). Tokens go in env vars, never in logged arguments.
- Never hold a `parking_lot` guard across `.await`.
- Server processes end with Hyve even on a crash: Windows job object (`process::job`, kill-on-close),
  Linux `PR_SET_PDEATHSIG`. A normal quit / window close stops them cleanly with `/stop` first (`stop_all`).
- UI sessions run on dioxus-liveview's own local runtimes: long work goes to the main runtime (`state.rt`, `run_job`,
  `spawn_task`). Call `state.notify()` after changing anything the UI shows.
- LiveView appends the app next to the `.boot` placeholder in `#main` (CSS hides it). `app.js` must load **before**
  the LiveView glue (it wraps `WebSocket` for the connection hint).
- Don't reuse the `.input` CSS class for non-inputs (log lines use `ln cmd`).
- Web panel: every response gets security headers (`web::security_headers`: CSP with `'unsafe-eval'` because LiveView's glue runs
  `new Function`, COOP/CORP, HSTS behind an HTTPS proxy); API / WebSocket / forms refuse a foreign `Origin` or a
  cross-site `Sec-Fetch-Site` (navigations from links stay allowed); Hyve's JSON files are written 0600 on Linux; 20 wrong passwords / codes / links per 10 min per address → 429 (loopback exempt;
  behind a local reverse proxy the address is `X-Real-IP` / last `X-Forwarded-For`, believed only from loopback).
- AutoNode (Akulav/auto-node) hosts Hyve as a Rust website: it builds `target/release/hyve` and sets `PORT`,
  `HOST=127.0.0.1`, `DATA_DIR` (`main::apply_env`, headless only; `HYVE_*` always). Its unit stops a site after 15 s
  (`KillMode=mixed`).
- The desktop window stays tao + wry showing the LiveView UI (native title bar = full-size Windows 11 caption buttons). A GPUI rewrite was assessed in 2026-11 and deferred: it would be a second, native copy of the whole UI next to the web panel.
- Branding: "Made by Akulav" in the sidebar, About, headless banner, exe/setup version info.
- Windows release builds use the GUI subsystem; `attach_console()` makes `--headless/--version/--help` print.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

Rules:
- When graphify-out/graph.json exists, run `graphify query "<question>"` before your first grep, search or source-file read for a codebase question, and put this rule in every subagent prompt that explores code. Read raw files only for lines the graph or an earlier read already located. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
- A committed graphify-out/graph.json is rewritten whole on every build, so a large diff to it in a pull request is expected. Do not flag it as churn or suggest skipping the graph rebuild or its hooks.
