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
        WEB[web.rs<br/>axum + token auth] --> UI
        STATE --> PROC[process.rs<br/>server processes]
        STATE --> ACT[actions.rs<br/>updates, backups, installs]
    end
    DESK[Desktop window<br/>wry / browser app window] -->|http + WebSocket| WEB
    BROWSER[Any browser<br/>headless servers] -->|http + WebSocket| WEB
    PROC --> JAVA[(java: Hytale / Minecraft)]
```

- **With a display** it opens a desktop window: native (tao + wry: WebView2 / WKWebView) on Windows and macOS
  (`desktop.rs`), or a Chromium-family browser in `--app` mode on Linux (`browser.rs`), so the one Linux binary still
  runs on servers without GTK / WebKit. Closing the window stops the servers and quits.
- **Without one** (`--headless`, a server over SSH) it serves the same UI as a web panel and prints its address.

## Access control (`web.rs`)

Every request needs the access token from `settings.json`: `?token=…` once (it becomes an `HttpOnly`,
`SameSite=Strict` cookie, `hyve_token`), compared in constant time. The token is 256 random bits and is regenerated
if `settings.json` holds a shorter one. Requests (and the WebSocket) from another origin are refused. Assets and the
"enter your token" page are the only public routes. Headless mode listens on `0.0.0.0` (desktop on `127.0.0.1`
unless *LAN access* is on), always behind the token: bind to `127.0.0.1` (`--host`) unless you want the panel
reachable from your network, and use a tunnel or VPN from outside (the panel speaks plain HTTP).

## Integrity

- Hyve updates come only from `https://github.com/Akulav/hyve/releases/download/…` and must match `SHA256SUMS.txt`.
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
| `versions.rs` | The local cache of Hytale server versions (`data/versions/<v>/`): instances copy `Server/` and share the ~3 GB `Assets.zip` |
| `account.rs`, `login.rs` | The Hytale account: one OAuth device sign-in for every server (token passthrough), and reading the downloader's sign-in prompts |
| `java.rs` | Java for the servers: Java 25 for Hytale, each Minecraft version's own; Eclipse Temurin installed from the Adoptium API |
| `process.rs` | Builds the `java` command, spawns it, pumps its console into the log, reads players and prompts, sends commands, stops and kills |
| `actions.rs` | Multi-step background tasks: 1-click update, version switch, backup / restore, downloads and imports, Java install |
| `backup.rs`, `archive.rs` | Zip backups of "world + mods + configs" in `data/backups/<instance>/`; extraction that stays inside its target |
| `telemetry.rs` | Every 2 s: the machine's CPU / RAM and each server's CPU / RAM / players |
| `net.rs` | The addresses players connect to: the LAN address, and the public IP (api.ipify.org, every 30 min) |
| `download.rs` | HTTP downloads with progress |
| `updater.rs` | Hyve's own updates from GitHub releases (15 s after start, every 6 h, or on demand), SHA-256 verified |
| `selfinstall.rs` | Linux / macOS: the one program file installs itself into the folder the user picks |
| `ui/` | Dashboard, new instance, instance page (console, worlds, players, mods, backups, settings), versions, settings and about |

## Data

Everything lives in `data/` inside the install folder the user chose: settings (with the web token), instances
(`data/instances/<id>/server` is each server's working directory), the version cache, backups, Java runtimes and
logs. Updates replace only the program.

## Releases

Exactly three programs per release, one per system, each both the first install and every update:
`Hyve-setup.exe` (Inno Setup, `installer/hyve.iss`; never change its AppId), `hyve-linux-x64`, `hyve-macos-arm64`,
plus `SHA256SUMS.txt`. `scripts\bump-version.ps1` sets the version everywhere and rolls the changelog.
