<div align="center">

<img src="assets/icon.png" alt="Hyve" width="128" height="128">

# Hyve

**Run and manage Hytale and Minecraft servers from one place, made by Akulav.**

A desktop app on your PC, a web panel on your headless server. No telemetry. No bloat. One file per system that installs and updates itself.

[![Version](https://img.shields.io/github/v/release/Akulav/hyve?style=for-the-badge&label=version&color=8b5cf6)](CHANGELOG.md)
[![Downloads](https://img.shields.io/github/downloads/Akulav/hyve/total?style=for-the-badge&color=f4b740)](https://github.com/Akulav/hyve/releases)
[![Commits](https://img.shields.io/github/last-commit/Akulav/hyve/main?style=for-the-badge&label=updated)](https://github.com/Akulav/hyve/commits/main)
[![Build](https://img.shields.io/github/actions/workflow/status/Akulav/hyve/ci.yml?branch=main&style=for-the-badge&label=build)](https://github.com/Akulav/hyve/actions/workflows/ci.yml)

![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6?style=flat-square&logo=windows&logoColor=white)
![Linux](https://img.shields.io/badge/Linux-x64-FCC624?style=flat-square&logo=linux&logoColor=black)
![Rust](https://img.shields.io/badge/made%20with-Rust-B7410E?style=flat-square&logo=rust&logoColor=white)
![License](https://img.shields.io/badge/license-source--available-5c6270?style=flat-square)

[Download](#️-download) · [Features](#-features) · [Getting started](#-getting-started) · [Data](#-where-your-data-lives) · [Command line](#️-command-line) · [Docs](#-documentation)

### [⬇ Download the latest release](https://github.com/Akulav/hyve/releases/latest)

<sub>Every version is a <a href="https://github.com/Akulav/hyve/releases">GitHub Release</a> with one file per system, its source archives (.zip, .tar.gz) and their SHA-256 checksums.</sub>

</div>

---

## ⬇️ Download

One file per system. The same file installs Hyve the first time and updates it later.

| Platform | File | Notes |
| :-- | :-- | :-- |
| 🪟 **Windows 10 / 11** (x64) | [`hyve-X.Y.Z-windows-x64-setup.exe`](https://github.com/Akulav/hyve/releases/latest) | Asks where to install. No admin rights needed. |
| 🐧 **Linux** (x64) | [`hyve-X.Y.Z-linux-x64`](https://github.com/Akulav/hyve/releases/latest) | Desktop and headless in one; no system libraries needed |

Every release also has `hyve-X.Y.Z-SHA256SUMS.txt`, so you can check your download.

## ✨ Features

<table>
<tr>
<td width="50%" valign="top">

### 🎮 Servers
- **Hytale** (official files via Hypixel's downloader) and **Minecraft Java**: vanilla,
  **Fabric, Quilt, Forge, NeoForge**.
- Any number of isolated instances: own folder, version, port, RAM, worlds with seeds, mods, operators.
- Live console with commands, sign-in helper and a `server.properties` editor.
- **Java tuned to your machine**: the garbage collector and heap are set from the cores and RAM (tuned G1 on
  modest CPUs, generational ZGC on strong ones), so busy servers don't stutter. Your own JVM options always win.

</td>
<td width="50%" valign="top">

### 🧰 Manage
- **1-click server updates** with a backup first; switch versions up or down.
- World + mods **backups**, restorable in one click (with a safety backup first). **Import** backups too: drop a
  `.zip` on a server's Backups tab (a Hyve backup, a zipped server folder, or one Minecraft world); big files are
  sent in pieces (a dropped connection just resends the piece), so they get through proxies like Cloudflare.
  Moving a server from elsewhere: create the instance, import its backup, press Restore.
- Drag & drop mods, enable / disable with a switch; Java installed for you when missing.

</td>
</tr>
<tr>
<td width="50%" valign="top">

### ⚡ Fast & light
- Pure Rust front to back (tokio, axum, Dioxus). No Node, no Docker, no Python.
- **Desktop or headless, same app**: with a screen it opens a window; over SSH it serves the UI as a web panel.
- Live machine and per-server CPU, RAM and player charts.

</td>
<td width="50%" valign="top">

### 🔄 Always up to date
- **You choose the install folder** once; Hyve and all its servers, versions and backups live there.
- **One-click updates** from GitHub, verified with SHA-256, into the same folder.
- Checks at start and every 6 hours (can be turned off in Settings).

</td>
</tr>
</table>

## 🚀 Getting started

### Windows
1. Download **`hyve-X.Y.Z-windows-x64-setup.exe`** and run it.
2. Pick the install folder (default `%LOCALAPPDATA%\Hyve`, any folder you can write to works, e.g. `D:\Servers\Hyve`).
   It adds Start-menu and (optional) Desktop shortcuts and an entry in *Settings → Apps*.
3. Updates install into the same folder without asking: in-app with one click, or by running a newer setup.

Uninstall from *Settings → Apps*. The uninstaller asks whether to keep your servers, worlds and backups.

### Linux
```bash
chmod +x hyve-*-linux-x64
./hyve-*-linux-x64
```
With a display it asks for an install folder (default `~/.local/share/Hyve`), copies itself there and adds an app-menu
entry with icon and a `hyve` terminal command. *Just run it* skips installing. Over SSH:
`./hyve-*-linux-x64 --install --install-dir /srv/hyve`. Without a display it prints a link like
`http://192.168.1.20:7520/` to open from any browser on your network, and a one-time **setup code**: the first
visit asks for it and lets you choose the panel's password. After that, browsers sign in with that password.
Running a newer download later offers to update the installed copy in its folder.
Uninstall with `hyve --uninstall` (add `--delete-data` to remove servers and backups too).

### Linux server with AutoNode (web panel on your domain)
[AutoNode](https://github.com/Akulav/auto-node) can host Hyve as a website, with HTTPS on your own domain:

1. **Websites → New Website → From GitHub**: `https://github.com/Akulav/hyve`. AutoNode sees the `Cargo.toml`,
   installs Rust, runs `cargo build --release --locked` and starts `target/release/hyve` (the first build takes a
   few minutes).
2. Nothing to configure: Hyve takes AutoNode's `PORT`, `HOST` (127.0.0.1) and `DATA_DIR`, so servers, versions,
   Java and backups live in the site's data folder (kept across deploys, included in AutoNode's full backups).
3. Open `https://<your domain>/`. The first visit asks for the **setup code** from the site's **Logs** and lets you
   choose a password; after that you just sign in.
4. The game ports don't go through the website: forward **UDP 5520** (Hytale) and **TCP 25565** (Minecraft) on your
   router to the server, like for any game server.

Good to know: don't give the site a memory cap smaller than the servers' "Max RAM" (the Java servers run inside the
site's service), and update Hyve through AutoNode's deploys (a copy built from source never updates itself).
AutoNode stops a website within 15 seconds, so stop big Minecraft worlds from Hyve before redeploying.

### Your first server
1. **Hytale:** *Server versions → Latest release* (sign in once with the account that owns Hytale), then
   **New instance → Create → Start**. *Settings → Hytale account → Sign in* once and every server starts signed in.
2. **Minecraft:** **New instance → Minecraft**, pick the software and version, accept the EULA → **Create → Start**.
3. Players join on the address in **Connect** (Hytale: UDP, Minecraft: TCP).

## 📁 Where your data lives

**In the install folder you chose**, in `data/` next to the program. Install on `D:\Servers\Hyve` and every server,
world, version, backup and Java runtime goes to `D:\Servers\Hyve\data`. The folder is remembered (Windows: by the
setup; Linux: in `~/.config/Hyve/install-dir`), so updates
keep everything in place. A copy you first ran without installing brings its `data/` along when you install it.

> Upgrading from a very old copy? Versions before 0.4 (named *HyOrchestrator*) no
> longer update straight to this one: install 0.6.2 first, or install fresh and copy the old `data` folder into the
> new install folder.

| Path | Contents |
| :-- | :-- |
| `data/settings.json`, `data/instances.json` | settings and the list of servers |
| `data/instances/<id>/` | each server's folder (worlds, mods, configs) |
| `data/versions/`, `data/minecraft/` | cached Hytale versions and Minecraft server jars |
| `data/backups/` | world + mods backups |
| `data/java*/` | Java runtimes Hyve installed |
| `data/logs/`, `data/tmp/`, `data/updates/` | logs, temporary files, a downloaded update |
| `data/hytale-account.json` | saved Hytale sign-in (owner-only on Linux) |

`--data-dir <path>` puts the data anywhere else (e.g. for a systemd service).

## 🖥️ Command line

| Flag | Meaning |
| :-- | :-- |
| `--headless` | Web UI only (default without a display) |
| `--desktop` | Force the window |
| `--port <n>` / `--host <ip>` | Web UI port (default `7520`) and listen address (headless: `0.0.0.0`, desktop: `127.0.0.1`; browsers sign in with the panel password either way) |
| `--data-dir <path>` | Where instances, versions and backups live |
| `--print-url` | Print the addresses (and the setup code while no password is set) and quit |
| `--reset-password` | Forget the panel password and sign every browser out (stop Hyve first; it prints a new setup code) |
| `--install [--install-dir <path>]` | Linux: install into a folder (default as above) |
| `--uninstall [--delete-data]` | Linux: remove the program (and the data) |
| `--version`, `--help` | |

`HYVE_PORT`, `HYVE_HOST` and `HYVE_DATA_DIR` do the same as the flags; in headless mode the plain `PORT`, `HOST`
and `DATA_DIR` that hosts like AutoNode give a web app work too (flags win). Behind a reverse proxy on the same
computer, wrong access links count against the visitor's address from `X-Real-IP` / `X-Forwarded-For`.

Run it as a service on Linux, for example with systemd:

```ini
[Service]
ExecStart=/srv/hyve/hyve --headless
User=hytale
Restart=on-failure
KillSignal=SIGTERM
TimeoutStopSec=90
```

## 🩺 Troubleshooting

| Problem | What to do |
| :-- | :-- |
| "Java 25 or newer is required" | Dashboard or Settings → **Install Java 25 (Temurin)**, or set the path to your own Java 25. |
| Lag spikes / stutter | Keep **Tune Java to this computer** on (server Settings) and give the server enough **Max RAM**; with spare RAM the heap is fixed and pre-allocated, which removes resizing pauses. |
| Players can't connect | Forward / allow **UDP** (Hytale) or **TCP** (Minecraft) on the instance's port. Check the **Log in** banner: an unauthenticated Hytale server rejects players. |
| The sign-in code expired | Start the download again (or **Sign in again** for a server): a new code appears. |
| Linux: the UI opens as a browser tab | Install Chrome, Chromium, Edge or Brave for a separate app window, or use **Quit Hyve** in the sidebar. |
| Forgot the web link | `hyve --print-url`, or Settings → Web UI in the desktop window. |

<details>
<summary><b>🛠️ For maintainers: how it works, updates and releases</b></summary>

### How it works

```mermaid
flowchart LR
    Win["Desktop window<br/>(wry / tao; Linux: browser app window)"] -->|http://127.0.0.1| Web
    Browser["Any browser<br/>(headless)"] -->|password| Web
    Web["axum web server<br/>Dioxus LiveView UI · uploads · /api/status"] <--> Core["Rust core<br/>instances · versions · backups · telemetry · updater"]
    Core -->|std Command, stdin / stdout| Java["java … HytaleServer.jar / Minecraft server<br/>one per instance"]
    Core -. downloads .-> DL["Hytale Downloader CLI · Mojang · Fabric / Quilt / Forge / NeoForge<br/>Temurin · GitHub releases"]
```

The UI is a Dioxus component tree rendered on the server (LiveView); the window or browser only shows it over a
WebSocket: the window uses a private link only this computer can open, browsers sign in with a password. Each server is a `java` process in its instance folder; commands go to
its stdin, players and sign-in prompts are read from its output.

### Publishing a release

Releases follow the convention shared by every Akulav app ([docs/RELEASING.md](docs/RELEASING.md)):

1. Note changes under `## [Unreleased]` in [`CHANGELOG.md`](CHANGELOG.md), then `scripts\bump-version.ps1` (`patch`, `minor`, `major` or `1.2.3`; it updates `Cargo.toml`, `Cargo.lock` and the setup script).
2. Commit as `vX.Y.Z: …`, tag `vX.Y.Z` and push the commit and the tag.
3. The tag runs [`release.yml`](.github/workflows/release.yml): the checks and builds in
   [`ci.yml`](.github/workflows/ci.yml) run again, then a GitHub release is published with `hyve-X.Y.Z-windows-x64-setup.exe`, `hyve-X.Y.Z-linux-x64`
   and `hyve-X.Y.Z-SHA256SUMS.txt` (which also covers the source archives). The notes come from the changelog.
4. Installed copies find the release on GitHub by themselves (15 seconds after start and every 6 hours, or with
   *About → Check for updates*).

### How updates are applied

**Download & install** fetches this system's file into `data/updates/` (only from this repository's GitHub releases),
checks it against the release's checksums, stops your servers cleanly and then

- **Windows:** runs `Hyve-setup.exe` silently with the current install folder; it replaces the program and starts it.
- **Linux:** swaps the program in place and starts it again with the same options.

An update replaces the program only; `data/` is never touched.

### Building from source

**Windows:** `run.bat` builds the program and (with Inno Setup 6) the setup into `dist\` and starts Hyve
(`run.bat build`, `run.bat quick`, `run.bat headless`). Any system:

```bash
cargo build --release                         # desktop + web → target/release/hyve(.exe)
cargo build --release --no-default-features   # no native window
```

No system libraries are needed on Linux (the program never links GTK / WebKit). A copy built from source never
replaces itself with a download and keeps its data in the per-user folder.

### Tests

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
```

</details>

## 📚 Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how it works inside and where each piece of the code lives
- [CHANGELOG.md](CHANGELOG.md): what changed in each version
- [docs/API.md](docs/API.md): the API reference: the web panel's endpoints (sign-in, uploads, status JSON), the command line, the data folder and the update check
- [docs/RELEASING.md](docs/RELEASING.md): versions, the changelog, and how a tag becomes a GitHub release with checksums
- [CLAUDE.md](CLAUDE.md): notes and rules for working on the code

## 🙏 Credits

Hytale is a trademark of Hypixel Studios; Minecraft is a trademark of Mojang / Microsoft. Hyve is not affiliated with
either. Running a Minecraft server requires accepting the [Minecraft EULA](https://aka.ms/MinecraftEULA).
Third-party components keep their own licenses.

---

<div align="center">

**Made with ❤️ by [Akulav](https://github.com/Akulav)**

<sub>© 2026 Akulav. Source-available under the <a href="LICENSE">Akulav Source-Available License</a>.</sub>

</div>
