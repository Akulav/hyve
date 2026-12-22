# Hyve: architecture

How Hyve is put together. What it does for users is in the [README](../README.md); contributor rules are in
[CLAUDE.md](../CLAUDE.md).

## One program, two faces

Hyve is one Rust binary: a tokio + axum backend and a [Dioxus](https://dioxuslabs.com) **LiveView** UI, whose
components are rendered on the server and shown over a WebSocket.

```mermaid
flowchart LR
    subgraph HYVE[hyve]
        STATE[state.rs<br/>settings, instances, tasks] --> UI[ui/<br/>Dioxus LiveView]
        WEB[web.rs<br/>axum + sign-in] --> UI
        STATE --> PROC[process.rs<br/>server processes]
        STATE --> ACT[actions.rs<br/>updates, backups, installs]
    end
    DESK[Desktop window<br/>wry / browser app window] -->|http + WebSocket| WEB
    BROWSER[Any browser<br/>headless servers] -->|http + WebSocket| WEB
    PROC --> JAVA[(java: Hytale / Minecraft)]
```

- **With a display** it opens a desktop window: native (tao + wry: WebView2) on Windows
  (`desktop.rs`), or a Chromium-family browser in `--app` mode on Linux (`browser.rs`), so the one Linux binary still
  runs on servers without GTK / WebKit. Closing the window stops the servers and quits.
- **Without one** (`--headless`, a server over SSH) it serves the same UI as a web panel and prints its address.

## Access control (`web.rs`)

Browsers sign in with one password (`auth.rs`; an Argon2id hash in `settings.json`). Until it is set, the sign-in
page asks for a one-time setup code (8 characters, printed in the log and the headless banner, kept in
`settings.json` until used) plus the new password, so only someone who can see Hyve's output can claim the panel.
A sign-in starts a session: a random 256-bit `hyve_session` cookie (`HttpOnly`, `SameSite=Strict`, `Secure` behind an
HTTPS proxy), of which only the SHA-256 is kept (`sessions.json`, 30 days). Signing out, "sign out other browsers"
and a password change end sessions, and the WebSocket of an ended session is closed within seconds.

The desktop window opens `http://127.0.0.1:<port>/?token=<web_token>` instead: that private link is only honoured
from this computer (never through a proxy, see below) and its sessions survive "sign out everywhere".

Wrong passwords, setup codes and private links count per address: 20 within 10 minutes → 429 (loopback exempt).
Behind a reverse proxy on the same computer the address is `X-Real-IP` / the last `X-Forwarded-For` entry,
believed only from a loopback peer: a proxy must send one of them. Requests, forms and the WebSocket from another
origin are refused. Assets and the sign-in pages are the only public routes. Headless mode listens on `0.0.0.0`
(desktop on `127.0.0.1` unless *LAN access* is on); the panel speaks plain HTTP, so from outside use a reverse proxy
with HTTPS (AutoNode, Caddy, nginx), a tunnel or a VPN. `hyve --reset-password` (Hyve stopped) forgets the
password and every session.

## Integrity

- Hyve updates come only from `https://github.com/Akulav/hyve/releases/download/…` and must match the release's checksums.
- Mojang server jars are checked against the manifest's SHA-1; Temurin downloads against Adoptium's SHA-256.
- Zip and tar extraction never writes outside its target; backup, mod and world names are reduced to plain file
  names, so they can't point outside their folder.
- Console commands are one line: control characters (line breaks) are refused, so a player name or a pasted command
  can't smuggle in a second command.

## Modules

| File | Role |
|---|---|
| `main.rs` | CLI (`--headless`, `--desktop`, `--port`, `--host`, `--data-dir`, `--print-url`), mode detection, the log file |
| `state.rs` | `AppState`: paths, settings, the instance registry, each server's live runtime, background tasks, change notifications |
| `instance.rs` | Creating instances, their settings, worlds (with seeds), mods and version files |
| `minecraft.rs` | Minecraft Java Edition: version and loader catalogs, installing vanilla / Fabric / Quilt / Forge / NeoForge, the launch command, worlds, backup contents |
| `mcprops.rs` | `server.properties` read and written in place (comments and key order kept), and the settings the UI shows as controls |
| `versions.rs` | The local cache of Hytale server versions (`data/versions/<v>/`, filled only by the official downloader): instances copy `Server/` and share the ~3 GB `Assets.zip` |
| `account.rs`, `login.rs` | The Hytale account: one OAuth device sign-in for every server (token passthrough), and reading the downloader's sign-in prompts |
| `java.rs` | Java for the servers: Java 25 for Hytale, each Minecraft version's own; Eclipse Temurin installed from the Adoptium API |
| `process.rs` | Builds the `java` command, spawns it, pumps its console into the log, reads players and prompts, sends commands, stops and kills |
| `actions.rs` | Multi-step background tasks: 1-click update, version switch, backup / restore / backup import, downloads, Java install |
| `backup.rs`, `archive.rs` | Zip backups of "world + mods + configs" in `data/backups/<instance>/`; extraction that stays inside its target |
| `telemetry.rs` | Every 2 s: the machine's CPU / RAM and each server's CPU / RAM / players |
| `net.rs` | The addresses players connect to: the LAN address, and the public IP (api.ipify.org, every 30 min) |
| `download.rs` | HTTP downloads with progress |
| `updater.rs` | Hyve's own updates from GitHub releases (15 s after start, every 6 h, or on demand), SHA-256 verified |
| `selfinstall.rs` | Linux: the one program file installs itself into the folder the user picks |
| `ui/` | Dashboard, new instance, instance page (console, worlds, players, mods, backups, settings), versions, settings and about |

## Data

Everything lives in `data/` inside the install folder the user chose: settings (with the password hash and the desktop window's private link), sign-in sessions, instances
(`data/instances/<id>/server` is each server's working directory), the version cache, backups, Java runtimes and
logs. Updates replace only the program.

## Releases

Exactly two programs per release, one per system, each both the first install and every update:
`hyve-X.Y.Z-windows-x64-setup.exe` (Inno Setup, `installer/hyve.iss`; never change its AppId) and
`hyve-X.Y.Z-linux-x64`, plus `hyve-X.Y.Z-SHA256SUMS.txt`. (The last macOS build was 0.12.2.) `scripts\bump-version.ps1` sets the version everywhere and rolls the changelog.
