# API reference

Hyve runs Hytale and Minecraft servers. It is one program with two faces: a desktop window, or (headless) a web
panel. Both show the same UI, served by Hyve's own **local web server**, so the web server is the main interface. This
page documents that server's endpoints, then the **command line**, **environment variables**, **data files**, the
**services Hyve calls** and the **update check**: what each does, how and why.

| Interface | Where |
|---|---|
| [Web server](#web-server) | `src/web.rs`, `src/auth.rs`, `src/ui/` |
| [Command line](#command-line) and [environment variables](#environment-variables) | `src/main.rs`, `src/selfinstall.rs` |
| [Data folder](#data-folder) | `src/state.rs`, `src/backup.rs`, `src/account.rs` |
| [Services Hyve calls](#services-hyve-calls) | `src/versions.rs`, `src/minecraft.rs`, `src/java.rs`, `src/account.rs`, `src/net.rs` |
| [Update check and release files](#update-check) | `src/updater.rs`, `.github/workflows/release.yml` |

---

## Web server

Listens on port **7520** by default (Settings, `--port`; if it is taken, the next free one of the following 20). The
desktop window binds `127.0.0.1`; headless mode binds `0.0.0.0` so the panel can be opened from another machine
(`--host` changes either).

The UI is a Dioxus **LiveView**: the page is a thin shell and every click and every update travels over one
WebSocket, so the desktop window and any number of browsers show the same live state with no separate REST API
for the UI. Only uploads and a status summary are plain HTTP.

### Signing in

| Method | Path | Purpose |
|---|---|---|
| `POST` | `/setup` | Form `code`, `password`, `confirm`. Sets the panel password; allowed only while none is set and only with the **one-time setup code** Hyve prints in its log / headless banner (so only someone who can see the server's output can claim the panel) |
| `POST` | `/login` | Form `password`. Starts a session |
| `POST` | `/logout` | Ends this session |
| `GET` | `/?token=<web_token>` | The desktop window's private link. Honoured **only from loopback** and not through a proxy; its session is marked local and survives "sign out everywhere" |

- The password is stored as an **Argon2** hash in `settings.json`. A session is the cookie `hyve_session`
  (`HttpOnly; SameSite=Strict`, `Secure` behind HTTPS), valid 30 days (a year for the desktop window). Only its
  SHA-256 is kept, in `sessions.json`.
- Until signed in, `/` returns 401 with the sign-in (or setup) page and other protected paths return 401
  `sign in first`.
- **Rate limit:** an address that gets the password, setup code or private link wrong 20 times in 10 minutes gets
  `429` until the window ends. Loopback is never blocked (otherwise any local program could lock the desktop window
  out on purpose).
- **Behind a reverse proxy on the same machine** (AutoNode, nginx), the visitor's address comes from `X-Real-IP` /
  `X-Forwarded-For` and HTTPS from `X-Forwarded-Proto`; those headers are trusted only from loopback.
- **Same origin only:** forms, uploads and the WebSocket must come from Hyve's own page (`Origin`, and
  `Sec-Fetch-Site`), else `403 cross-origin request refused`. Why: a signed-in browser visiting another site must not
  be able to drive the panel.
- Signing out (here or everywhere) or changing the password closes the affected pages' WebSockets within 3 s.

### Pages and live UI (signed in)

| Method | Path | Purpose |
|---|---|---|
| `GET` | `/` | The shell page: links the stylesheet and script with `?v=<version>` and opens the LiveView |
| `GET` | `/ws` | The LiveView WebSocket (session cookie required) |

### Uploads (signed in)

**`POST /api/instances/{id}/mods`**: multipart, one or more files (up to 1 GiB per request). Each file is streamed to
`data/tmp/` piece by piece (never held in memory whole) and then added to the instance's mods. Answer:
`{"saved": ["name.jar", …], "errors": ["…"]}`, `200` when every file was saved, `400` otherwise.

**`POST /api/instances/{id}/backups/import?upload=<id>&offset=<n>[&finish=1&name=<file.zip>]`**: imports a backup zip
in pieces, so a reverse proxy's upload limit (Cloudflare: 100 MB) doesn't stop a big world. The page sends 16 MiB
pieces as the raw body (at most 20 MiB each, 64 GB in total).

- `upload` is 8–64 letters and digits chosen by the page; pieces are appended to `data/tmp/upload-<upload>.part`.
- A piece whose `offset` isn't the current size gets `409 {"error": "upload out of order", "have": <bytes>}`, so a
  piece sent twice (the browser lost the answer) is never appended twice. Otherwise: `{"have": <bytes>}`.
- With `finish`: the name must end in `.zip` and the file must not be empty; then the import starts in the
  background and the answer is `{"ok": "Uploaded - importing it now …"}` (progress shows in the UI).
- Errors: `{"error": "…"}` with 400, 404 (no such instance), 409, 413 (too big) or 500. Unfinished pieces are deleted
  after a day.

### Status (signed in)

**`GET /api/status`**: a JSON summary for scripts and monitoring:

```json
{
  "app": "Hyve", "version": "1.3.2",
  "host": { "cpu": 12.5, "ram_used_mb": 6120, "ram_total_mb": 32000 },
  "instances": [
    { "id": "…", "name": "Survival", "game": "minecraft", "version": "1.21.4", "loader": "fabric",
      "loader_version": "0.16.10", "port": 25565, "status": "Running", "players": ["Alex"],
      "cpu": 31.0, "ram_mb": 4096, "uptime_ms": 360000 }
  ]
}
```

`status` is `Stopped`, `Starting`, `Running`, `Stopping` or `Crashed`. CPU and RAM come from the 2-second telemetry sampler; `uptime_ms` is `null` when the server isn't running.

### Public files

`/assets/style.css`, `/assets/app.js`, `/assets/logo.svg`, `/favicon.ico` and the Geist fonts under
`/assets/fonts/`. They are built into the program, served with an ETag (hash of the content) and `Cache-Control:
no-cache`, so an update's new script is used at once and an unchanged file costs a `304`.

### Headers on every response

`X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: same-origin`, a Content-Security-Policy
limited to this site (LiveView's glue needs inline/eval scripts), `Cross-Origin-Opener-Policy` and
`-Resource-Policy: same-origin`, a restrictive `Permissions-Policy`, HSTS behind HTTPS, and `no-store` on the sign-in
pages.

## Command line

```text
hyve [options]
```

| Option | Effect |
|---|---|
| `--headless` | Serve the web UI only (the default when there is no display) |
| `--desktop` | Open the desktop window even if no display was detected |
| `--port <n>` | Web UI port (default 7520, or the one in Settings) |
| `--host <ip>` | Address to listen on (headless default `0.0.0.0`, desktop `127.0.0.1`) |
| `--data-dir <path>` | Where instances, versions and backups live |
| `--print-url` | Print the web UI addresses (and the setup code while no password is set), then quit |
| `--reset-password` | Forget the panel password and sign every browser out (stop Hyve first) |
| `--install [--install-dir <path>]` | Linux: install for this user into a folder (program and all data go there), then quit |
| `--uninstall [--delete-data]` | Linux: remove the installed program, and with `--delete-data` its data too |
| `--version`, `-V` / `--help`, `-h` | Version / usage |
| `--after-update` | Internal: passed after an update, waits longer for the old copy to exit |

An unknown option or a missing value is an error.

## Environment variables

`HYVE_PORT`, `HYVE_HOST` and `HYVE_DATA_DIR` fill whatever the command line left open. In headless mode the plain
`PORT`, `HOST` and `DATA_DIR` work too, because that is what hosts such as AutoNode, systemd units and containers hand
a web app. Command-line flags win.

Hyve sets for the Hytale servers it starts: `HYTALE_DISABLE_UPDATES=1` (Hyve manages versions) and, when an account is
signed in, `HYTALE_SERVER_SESSION_TOKEN` / `HYTALE_SERVER_IDENTITY_TOKEN`.

## Data folder

Everything lives under one data folder: `data/` next to the program (the install folder), or the per-user folder when
that one can't be written (a build from source). `--data-dir` / `HYVE_DATA_DIR` override it.

| Path | Contents |
|---|---|
| `settings.json` | Settings: Java path, web port, LAN access, the desktop link's `web_token`, the password hash, the pending setup code, update checks, the player join/leave log patterns |
| `sessions.json` | SHA-256 of each panel session, its expiry and whether it is the local window's |
| `instances.json` | Every server: id, name, game, version, loader and its version, Java, port, memory, auto-restart, auto-tune, JVM and server arguments, operators. A file that won't parse is kept as `instances.json.broken-<time>` |
| `instances/<id>/` | Each server's own folder |
| `versions/`, `minecraft/` | Downloaded Hytale versions; Minecraft server jars (`minecraft/vanilla/<version>/server.jar`) and loader installs |
| `java/`, `tools/` | Java runtimes Hyve downloaded; the Hytale downloader |
| `backups/<id>/` | Backup zips ("world + mods": Hytale's `universe/`, `mods/` and JSON configs; Minecraft's worlds, `mods/`, `config/`, `server.properties` and player lists). Restoring replaces only the parts a backup holds |
| `hytale-account.json` | The Hytale sign-in (refresh token and profile), owner-only permissions on Linux |
| `logs/`, `tmp/`, `updates/` | Logs, uploads in progress, a downloaded update |

## Services Hyve calls

| Service | Why |
|---|---|
| `piston-meta.mojang.com` version manifest | Minecraft versions and server jars |
| `meta.fabricmc.net`, `meta.quiltmc.org` / `maven.quiltmc.org`, `files.minecraftforge.net` / `maven.minecraftforge.net`, `maven.neoforged.net` | Loader versions and installers |
| `api.adoptium.net` | A Java runtime of the major version a server needs |
| `downloader.hytale.com` | The Hytale server downloader |
| `oauth.accounts.hytale.com`, `account-data.hytale.com`, `sessions.hytale.com` | Hytale sign-in once for every server: OAuth device code flow (`client_id=hytale-server`), then on every start a token refresh and a new game session; a weekly keep-alive keeps the 30-day refresh token from expiring |
| `api.ipify.org` | Your public address, to show the join address (every 30 minutes) |
| `api.github.com` | The update check |

Requests carry `User-Agent: Hyve/<version> (+https://github.com/Akulav/hyve)`.

## Update check

15 s after start and every 6 hours (setting), or from About → Check for updates: `GET
https://api.github.com/repos/Akulav/hyve/releases/latest`, the tag parsed as SemVer after dropping `v`. Downloads are
accepted only from `https://github.com/Akulav/hyve/releases/download/` and must match their line in the release's checksums.
A copy built from source never replaces itself.

- **Windows:** `Hyve-setup.exe` runs on this install's folder with `/SILENT`. Hyve stops its servers and exits, and
  the setup replaces the program and starts it again.
- **Linux:** the program is swapped in place (the old one kept as `.old` until the next start) and started again
  with the same arguments.

### Release files

Their names are API: installed copies look for them. They never change.

| File | System |
|---|---|
| `hyve-X.Y.Z-windows-x64-setup.exe` | Windows x64: Inno Setup, installs and updates the same folder |
| `hyve-X.Y.Z-linux-x64` | Linux x64: desktop and headless in one file, installs itself |
| `hyve-X.Y.Z-SHA256SUMS.txt` | SHA-256 of both and of the source archives (`hyve-X.Y.Z.zip`, `.tar.gz`) |
