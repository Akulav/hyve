# Changelog

All notable changes to Hyve. Versions follow [Semantic Versioning](https://semver.org/); each pushed
`vX.Y.Z` tag becomes a GitHub release with this file's section as its notes.

## [Unreleased]

## [1.4.1] - 2026-12-27

### Changed

- Releases have one file per system. The second copies under the names from before 1.4.0 are gone: Hyve older than 1.4.0 can't update itself any more, download the current file once.

## [1.4.0] - 2026-12-22

### Changed

- Release files are named the same way in every Akulav project: `hyve-X.Y.Z-windows-x64-setup.exe`, `hyve-X.Y.Z-linux-x64` and `hyve-X.Y.Z-SHA256SUMS.txt`. The app looks for these names from now on. This release also carries the old names, so installed copies update to it as usual.

## [1.3.2] - 2026-12-21

### Added

- [docs/API.md](docs/API.md): the full API reference (web panel endpoints, command line, data folder, services, update check).
- [docs/RELEASING.md](docs/RELEASING.md): versions, the changelog and how a tag becomes a release with checksums.

### Changed

- Releases follow the convention shared by every Akulav app ([docs/RELEASING.md](docs/RELEASING.md)): pushing a `vX.Y.Z` tag publishes the release (a push to `main` only runs the checks), and `SHA256SUMS.txt` now also lists the SHA-256 of the source archives. The workflows are `ci.yml` (checks and builds) and `release.yml`. The release file names are unchanged, so installed copies keep updating.
- CI checks that `installer/hyve.iss` carries the same version; the Windows and Linux builds run only for a release tag.

## [1.3.1] - 2026-12-19
### Changed
- Settings → Web access is more compact: the addresses are small chips, the port sits next to the network
  switch and the password fields share one row.

### Fixed
- The console tab no longer scrolls a few pixels up and down when its content fits (e.g. while a server is
  starting and its progress bar shows): the console now fills the window below the header instead of having a
  fixed height.

## [1.3.0] - 2026-12-19
### Changed
- **New font: Geist** (the one AutoNode uses), built into Hyve so it looks the same on every machine - it was
  named in the style but never shipped, so most systems fell back to Segoe UI / Inter.
- **Backups list, less cluttered:** the file name column is gone (it shows on hover), Delete is a small trash
  icon, and the confirmation replaces the row's buttons instead of sitting next to them. Restore only shows
  when it can be used - it disappears while the server runs or another task works on it.
- Server versions: the official downloader is one compact row instead of a large card.

### Removed
- Importing a Hytale server version from a zip or folder path (Server versions page). Make an instance with the
  official downloader, then bring your world in with a backup import and Restore.

### Fixed
- A backup upload no longer fails because of one dropped connection: each 16 MiB piece is sent again (up to 5
  times, waiting a little longer each time), and the upload resumes where the server says it is. Pieces are
  written one at a time, so a piece sent twice can't be appended twice and corrupt the upload.
- Uploading a mod that replaces a disabled one of the same name deleted the disabled copy even when saving the
  new one failed (e.g. a running server on Windows holding the jar); the error now says to stop the server.
- A world could be deleted while a backup, restore or update of that server was running.
- Less disk work while a panel is open: the dashboard listed the whole version cache (reading every version's
  details) on each refresh just to know whether one exists; it now only checks that one is there.

### Cleanup
- Removed what was left of old code: the zip / folder version import and its copy mode, the launcher-layout
  wording, and unused style rules (three-column grid, danger bar, sticky save, spacing helpers).

## [1.2.0] - 2026-12-12
### Added
- **Every long action shows a progress bar** under the server's header - update, backup, restore, backup
  import, version switch, Minecraft / Java install - with real percentages: one bar fills from start to end
  across all of a task's steps (back up, download, install, start), with the current step beside it and its log
  under Details. Backups count bytes (even inside one huge file), restores and installs too; an installer that
  says nothing about its progress still moves the bar line by line.
- **Starting a server shows a bar too**, with an estimate from how long its last start took ("About 6 s left");
  stopping shows one while the world is saved.
- When a task ends the bar says so: a green "done" line for a few seconds, or the error in red until you dismiss
  it (a failure used to vanish without a trace on the server's page).
- The dashboard's server cards get a thin loading line along their bottom edge while busy; mod and backup
  uploads show a progress bar.
- Tasks page: how long each task took, its percentage, and "Clear finished".

### Fixed
- A backup that was running when Hyve was closed left a hidden half-written `.zip.part` (often GBs) in the
  backups folder for good: these are removed at start.
- Restoring a damaged backup made a needless safety backup and then said the restore "failed half way" - the
  file is now checked first and nothing is touched.
- The dashboard card's Start / Stop stayed clickable while a task (backup, update) was busy with that server.
- The Overview's RAM card still said "max … (-Xmx)": it is the server's Max RAM since 0.14.
- Import errors no longer show Hyve's internal temporary path.

## [1.1.1] - 2026-12-12
### Changed
- A server's Settings tab is laid out as an even 2 × 2 grid: cards side by side share their height and edges
  (Server beside Launch options, Server software / version beside Save and Delete).

## [1.1.0] - 2026-12-12
### Changed
- **A server's Settings tab fits on one screen** (even 1280 × 800): two columns of compact cards - Server and
  Server software / version on the left, Launch options, Save and Delete on the right. The Save bar says when
  there are unsaved changes, offers Discard, and stays in view.
- **Java is picked from a list**: Automatic, every Java found on this computer (Hyve's own, JAVA_HOME, installed
  JDKs - with their version, too-old ones marked), or "Another Java (path)…" for a path of your own.

## [1.0.0] - 2026-12-12
Hyve 1.0: a clean-up, speed and hardening pass.

### Fixed
- **Settings could be corrupted by two saves at once** (say, Save in the panel while a task updated the same
  server): both wrote the same temporary file. Saves now happen one at a time, the newest state always wins, and
  each file is flushed to disk before it replaces the old one (no empty file after a power cut).
- **Two Hyve copies on one data folder** (a second double-click, a restart while the old one was stopping) both
  wrote the settings and could start the same servers twice. A data-folder lock now refuses the second copy; right
  after an update the new version waits up to 90 s for the old one to finish stopping its servers.
- **A failed Minecraft install / update left a start command for files it had removed**: the server now shows as
  not installed, with Install ready.
- **Leftovers of an interrupted run** (half-done downloads and extractions, several GB) were never removed: the
  temporary folder is cleared at start.
- An imported backup used `level-name` from server.properties as a folder name unchecked; it must now be a plain
  world name. A world seed could, very rarely, overflow.

### Changed
- **Backups use far less CPU**: fast compression, and files that are compressed already (Minecraft region files,
  jars, images, sounds) are stored as they are instead of being compressed again - kinder to a weak CPU running a
  server at the same time.
- **No idle network use**: the public address is looked up once at start, then only while a panel is open.
- Requests to outside services (catalogs, Hytale account, update check) give up after 60 s without data instead
  of possibly hanging a task forever.
- Hyve's own log is rotated while it runs (5 MB, one old copy kept), not only at start.
- Less work per console line and per asset request.

### Security
- **DNS rebinding**: a foreign web page whose name points at 127.0.0.1 no longer gets the "this computer" exemption
  from the wrong-password lockout.
- Setup codes use evenly distributed random characters (they used to include fixed UUID bits).
- Very long passwords are refused before the (deliberately slow) password check.
- File names with a drive (`C:name`) are refused for mods and backups (on Windows that would be a path).

## [0.14.0] - 2026-12-12
### Changed
- **"Max RAM" is now the whole server's memory** (with *Tune Java to this computer*, on by default): an "8 GB"
  server used about 9.6 GB, because Java needs memory beside its heap (class data, compiled code, threads, the
  collector's tables, network buffers). Hyve now keeps an eighth of Max RAM (512 MB - 1.5 GB) for Java itself and
  gives the heap the rest (8 GB → 7 GB heap), caps Java's direct / network buffers (which otherwise may grow as
  large as the heap), and on Linux limits glibc's malloc arenas for the server (`MALLOC_ARENA_MAX=2`), which stops
  native memory from swelling. The settings show the split. With tuning off, Max RAM stays the heap as before.
- **Updating a server no longer keeps the old version on disk**: after a 1-click update, the Hytale version it
  left (several GB, mostly Assets.zip) is deleted from the cache unless another instance uses it; for Minecraft,
  Mojang's old server jar. Switching versions by hand keeps them, so you can go back.
- **Server settings rearranged**: Server and Launch options side by side at the same height, one Save bar under
  them, then the server version / software, then a slim Delete bar - no stretched, half-empty panels.

### Removed
- **Import from the Hytale launcher** (Server versions): use the official downloader, or import a zip / folder.

## [0.13.4] - 2026-12-09
### Fixed
- **Heap sizing now respects a container's or service's memory limit** (LXC / Docker / systemd `MemoryMax`,
  `MemoryHigh`): Hyve used the machine's RAM, so in a capped container it could commit a 12 GB heap up front and push
  the container into swap. The default heap, the RAM hints and the memory warning use the lower limit.
- **The heap is committed up front only when it really fits**: the heap plus the JVM's own memory beside it
  (about an eighth of the heap + 512 MB) must fit after the OS reserve; otherwise it grows as needed.

## [0.13.3] - 2026-12-09
### Fixed
- **The idle cache release could miss its turn**: it was checked only every 10 s, so a stop followed soon by a
  restart or another start skipped it. It is now checked every 2 s and runs 15 s after the last server stops.
  Its log line also says whether the kernel let Hyve reclaim the service's cache (*reclaim ok / partial / not
  allowed / no memory.reclaim*), so the remaining memory can be explained.

## [0.13.2] - 2026-12-09
### Fixed
- **Memory still grew with every server start / stop on Linux** (about 200 MB per run in AutoNode): 0.13.1 only
  released cache a minute later, only for files already written to disk, and only inside the data folder. Now,
  15 seconds after the last server stops (or task ends), Hyve first writes the data folder's pending changes to disk
  (the world a server saved on stop), then drops their cache, and then asks the service's cgroup to reclaim the
  rest of its file cache too (the Java runtime and anything else outside the data folder; Linux 5.19+ with a root
  service, as AutoNode's are). Hyve's log now shows the breakdown each time, e.g. *service memory 626 MB → 41 MB
  (file cache 580 MB → 3 MB, programs 36 MB, files in RAM folders 0 MB); Hyve itself 34 MB*.

## [0.13.1] - 2026-12-09
### Fixed
- **Hyve looked like it used over a gigabyte while idle on Linux** (AutoNode, systemd): systemd counts the file cache
  of everything a service read or wrote as its memory - a Hytale server reading its 3.3 GB `Assets.zip`, jars, worlds,
  backups, downloads - and that stayed charged after the servers stopped. Hyve itself uses about 35 MB idle. A minute
  after the last server stops or task ends, with nothing running, Hyve now tells the kernel it may drop the cached
  pages of its data folder, so the service's memory goes back down. Nothing is lost: files are read again when needed.

## [0.13.0] - 2026-12-08
### Added
- **Java tuned to your machine** (server Settings → *Tune Java to this computer*, on by default): Hyve picks the
  garbage collector and its settings from the CPU cores and RAM. Modest CPUs get G1 tuned for short, frequent
  pauses (the long collections that cause micro-stutters are split up; on 1–2 cores the background GC keeps to one
  thread); Minecraft on Java 21+ with 8+ cores and a 6 GB+ heap gets generational ZGC (sub-millisecond pauses).
  When the RAM allows, the heap is fixed at Max RAM and pre-allocated, so it never resizes mid-game. `System.gc()`
  calls from mods and the JVM's stats file (disk stalls) are switched off. Any option in *Extra JVM arguments* wins,
  and naming your own collector turns Hyve's collector tuning off.
### Changed
- **New look, in AutoNode's design language:** a full-height blurred sidebar with a gradient brand, segmented tabs,
  softer cards and wells, gradient primary buttons, pill status badges, round switches, focus rings on inputs,
  centred toasts and a calmer sign-in page; one spacing scale and control height across every page.
- **Much less memory and work when idle:** with no panel open and no server running, Hyve no longer samples the
  machine or redraws anything. Fewer runtime threads (at most 4 workers, idle helpers exit after 5 s). On Linux,
  glibc keeps at most two memory arenas and freed memory is handed back to the system every minute (most of the
  "0.5 GB with everything off" was memory glibc kept after uploads and backups). Mod uploads are written to disk as
  they arrive instead of being held in memory whole (up to 1 GB before), backup-import pieces are capped at 20 MB, and
  console lines are kept to 4 KB each.
- **macOS is no longer supported:** no macOS build, no `hyve-macos-arm64` release file, and the macOS code
  (app bundle, menu, Info.plist) is gone. Releases are `Hyve-setup.exe` and `hyve-linux-x64`.
### Security
- Stricter page policy (only this site may load scripts, styles, images and connections), cross-origin isolation
  headers, HSTS when served over HTTPS through a proxy, and API / WebSocket / form requests from another site are
  refused using the browser's `Sec-Fetch-Site` too (links from other sites still open the panel).
- On Linux, Hyve's settings, sign-in sessions and saved Hytale account are written readable by their owner only.
### Fixed
- **Restart after a stuck stop:** when a server had to be killed, Restart could fail with "already running".
- A task that crashed stayed "running" for ever and blocked every action on its server; and with many tasks in the
  list, a still-running one could be dropped from it, letting a second task start on the same server.
- A backup that failed half way left a broken zip in the list (backups are now written under a temporary name), two
  backups in the same second overwrote each other, and an upload that wasn't a zip stayed in `data/tmp`.
- A restore that fails half way now says which safety backup brings the previous state back.
- The machine CPU chart started at 100 % (the first reading had nothing to compare with).

## [0.12.2] - 2026-12-08
### Fixed
- **"Choose a file" did nothing** (backup import, and "choose files" on the Mods tab): Dioxus's page script cancels
  clicks on file inputs to ask a desktop host for a native dialog, which a browser never answers. Hyve's upload
  inputs now keep their clicks to themselves, so the browser's file picker opens.
### Changed
- **Faster web panel:** pages and their script and style are gzip-compressed (a first load is about 21 KB instead of
  87 KB), and reloads get "not modified" answers for unchanged files instead of downloading them again. World sizes
  are counted at most every 30 seconds instead of on every refresh of the page: with a large world the panel no
  longer walks thousands of region files every two seconds, and the overview counts worlds without reading them.
- **Design polish:** a stopped server shows "—" and a faint dotted chart instead of hyphens and an empty frame; a
  quieter Sign out; long backup file names stay on one line; keyboard focus is visible; a softer sign-in page;
  motion is turned off for people who ask their system for reduced motion.

## [0.12.1] - 2026-12-08
### Fixed
- **Backup import did nothing behind Cloudflare:** Cloudflare kept serving the previous version's script for hours,
  and that script sent dropped files to the mods upload instead. The page now links its script and style with the
  version (`app.js?v=…`) and sends them with `Cache-Control: no-cache`, so an update's new script is used right away.

## [0.12.0] - 2026-12-08
### Added
- **Import backups:** drop a `.zip` on a server's Backups tab (or choose one): a backup from another Hyve, a zipped
  server folder, or (Minecraft) a single world folder, which becomes the world the server loads. Hyve finds the
  world + mods inside, even one folder deep, keeps only those (no server jars), and adds it to the list; Restore puts
  it in place. Uploads go in 16 MB pieces, so a large world also gets through Cloudflare's 100 MB upload limit.
### Fixed
- Restoring a backup replaces only what the backup holds. It used to clear every world, mods/, configs and player
  list first, so a backup without one of them (like an imported single world) removed it.

## [0.11.0] - 2026-12-08
### Changed
- **A real sign-in page instead of `?token=` links.** Browsers now sign in with a password. The first visit asks
  for a one-time setup code (printed when Hyve starts: the terminal banner, or AutoNode's Logs) and lets you choose
  the password. Change it, sign out, or sign every other browser out in Settings → Web access; a "Sign out" button
  sits in the sidebar. Forgot it? Stop Hyve and run `hyve --reset-password`. The desktop window needs no password
  (its private link only works on the computer itself), and old `?token=` links no longer sign anyone in from
  another computer.
### Security
- Passwords are stored as Argon2id hashes and sessions only as SHA-256 hashes; signing out or changing the
  password also closes pages that are still open. Wrong passwords and setup codes count toward the 20-per-10-minutes
  lock-out, per visitor even behind a proxy. `/api/status` needs a signed-in session.

## [0.10.0] - 2026-12-08
### Added
- **Host the web panel with [AutoNode](https://github.com/Akulav/auto-node):** deploy Hyve from GitHub as an
  AutoNode website and open it on your own domain over HTTPS. In headless mode Hyve now takes the `PORT`, `HOST` and
  `DATA_DIR` a host hands it (also as `HYVE_PORT` / `HYVE_HOST` / `HYVE_DATA_DIR`, any mode; flags still win), and
  the start-up banner says how to open it through a proxy. README has the steps.
### Security
- Behind a reverse proxy on the same computer, wrong access links now count against the visitor's address
  (`X-Real-IP` / `X-Forwarded-For`, believed only from loopback) instead of the proxy's, so the lock-out after 20
  wrong links works for proxied visitors too; the access cookie is `Secure` when the proxy says the page is HTTPS.

## [0.9.0] - 2026-11-29
### Added
- **Server memory that fits your computer:** a new server's "Max RAM" starts at half of what's left after the
  operating system and the servers already running (Hytale 4-8 GB, Minecraft 2-6 GB), instead of always 4 GB. The
  form says how much RAM the computer has and how much can go to servers.
- **A warning before memory runs out:** starting a server whose heap, with the ones already running, would need more
  RAM than the computer has puts a note in its console.
- **Finds more Java installs:** besides Java in Settings, Hyve's own, JAVA_HOME and PATH, it now looks where Java
  installers and package managers put it (Adoptium, Oracle, Microsoft, Zulu, Corretto, BellSoft, Semeru, Scoop,
  /usr/lib/jvm, /Library/Java/JavaVirtualMachines, Homebrew, SDKMAN, IntelliJ's ~/.jdks), newest version first.
### Changed
- **The look of Akulav's other apps** (AutoNode, AkulavBox): a blue-black background with #13161d / #1b1f28 layers,
  the #5b9dff accent with white text on it, 16 px cards and 10 px controls. The window keeps the system's own title
  bar (full-size Windows 11 buttons).
- **Less work when idle:** with no server or task running, open windows and web panels no longer redraw once a second
  for nothing. Each `java -version` check is remembered per Java file, so starting a server doesn't run every Java
  on the computer again.
### Security
- **The web panel refuses to be framed** (`X-Frame-Options: DENY`, `frame-ancestors 'none'`), sends no Referer (the
  one-time `?token=` link can't leak through a link on the page), `nosniff`, and `no-store` for the page and the
  locked screen.
- **Guessing the access link is throttled:** an address that sends 20 wrong tokens within 10 minutes gets "429 Too
  Many Requests" until the 10 minutes are up. The desktop window's own local connection is never locked out.

## [0.8.0] - 2026-11-21
### Changed
- **Everything fits on one screen** in a maximized window: Settings is split into tabs (Account, Java, Web access,
  Updates, Advanced), a server's Settings tab shows Server, Launch options and Version side by side, and the
  server.properties editor shows one section at a time (a dot marks sections with unsaved changes).
- Pages use more of a wide window (up to 1440 px, still centred) and leave less empty space at the bottom.
- Boxes that hold a value (addresses, list rows, stat cells, the account box) have slightly rounder corners.

## [0.7.0] - 2026-11-21
### Changed
- **New look:** the Windows 11 dark style in the desktop window and the web panel alike: flat layered surfaces,
  the Windows accent blue, 8 px cards and 4 px controls, Segoe UI Variable (system fonts on Linux and macOS), Windows
  style switches and text boxes. No more gradients, glow or blur, so it is lighter to draw too.
- The repository is now `Akulav/hyve`: links, the update check and the setup's publisher links use the new name.
- The web panel's login cookie is now `hyve_token`: open the access link (`hyve --print-url`) once more after
  updating.

### Security
- The zip library is updated from 2.6 to 9.8 (six RustSec advisories about symlinks, permission bits and AES
  entries; Hyve's own extraction already avoided the affected calls).
- Java (Temurin) downloads are checked against Adoptium's published SHA-256 before they are unpacked.
- Updates are only downloaded from this repository's GitHub releases (and still checked against `SHA256SUMS.txt`).
- Console commands containing line breaks or other control characters are refused, so a pasted command or a player
  name can't slip a second command into the server console.
- The access-link redirect can no longer point to another site; the Windows setup quotes the install folder safely
  when it stops a running Hyve.

### Removed
- Upgrading straight from **HyOrchestrator (before 0.4)** and from the **macOS layout before 0.6.1**
  (`~/Applications/Hyve.app` with data in `~/Library/Application Support/Hyve/data`): the setup no longer removes
  `hyorchestrator.exe` and its shortcuts, and old per-user data folders are no longer moved into the install folder.
  Such copies update to 0.6.2 first, or install fresh and copy their old `data` folder into the new install folder.
- The uninstaller only offers to delete `data` in the install folder (no longer a per-user folder of a source build).

## [0.6.2] - 2026-11-20
### Changed
- Links, the update check and the setup's publisher links use the repository's current name,
  `Akulav/hytale-minecraft-server-orchestrator` (the old name only worked through GitHub's redirect, and the README
  badges didn't show at all).
- Docs: a new `docs/ARCHITECTURE.md`, linked from the README.
- The local knowledge-graph folder (`graphify-out/`) is no longer in the repository.

## [0.6.1] - 2026-11-12
### Changed
- **Everything lives in the install folder you choose.** Linux and macOS now ask for the install folder (default
  `~/.local/share/Hyve` / `~/Applications/Hyve`, or `--install --install-dir <folder>`), and servers, versions, backups,
  Java and settings go to `data/` in that folder. The folder is remembered, so a newer download offers to update it.
- macOS: the app now lives in `<folder>/Hyve.app` with its data in `<folder>/data`. Installing over an older
  `~/Applications/Hyve.app` moves it and its data (`~/Library/Application Support/Hyve/data`) into the folder.
- New README in the same style as the other Akulav apps.

### Fixed
- Data from older versions is now moved next to the installed program even when the install folder is on another
  drive (it is copied, then the old copy removed); before, it stayed in `%LOCALAPPDATA%\Hyve\data`.

## [0.6.0] - 2026-11-10
### Changed
- Instances may **share a port**: creating or saving one with the port of another instance is no longer refused.
  Only starting is checked - a server can't start while another instance of the same game on that port runs.
  Instance Settings notes which other instances use the same port. A Hytale (UDP) and a Minecraft (TCP) server on
  the same number never clash.
- **About → Updates** is laid out properly: Check for updates sits in the panel header, version / last check /
  status are shown as tiles, and the update notice, errors and notes have room between them.

## [0.5.1] - 2026-11-10
### Fixed
- 1-click **Update** and version / software switches of a running server now start it again afterwards (the
  restart was refused because the update's own task was still running).
- Clicking **Start** twice quickly could launch two copies of the same server; the second click is now refused.
  A Stop pressed while a server is still preparing to start cancels that start.
- Back up, Restore and Switch version are refused while another task (install, update, restore…) works on the same
  instance, and an instance can't be deleted in the middle of one.
- A damaged `instances.json` or `settings.json` (or one written by a newer version) is kept as
  `….broken-<time>` instead of being overwritten with an empty list on the next save.
- Downloads that stop receiving data give up after 90 s instead of hanging forever, a cut-off download is no
  longer accepted as complete, and the partial `.part` file is removed after a failure.
- Deleting a cached version, a cached Minecraft jar, a backup or a mod only acts on a real entry of that list
  (an empty or `..` name can no longer reach the folder above it).

## [0.5.0] - 2026-11-08
### Added
- **Minecraft (Java Edition) servers**, next to Hytale ones: New instance → **Minecraft**. Any release (or snapshot),
  as **vanilla, Fabric, Quilt, Forge or NeoForge** - the newest stable / recommended build, or the one you type.
  Hyve downloads Mojang's server (SHA-1 checked), runs the loader's installer, and installs the Java the version
  needs by itself (Temurin 8 / 17 / 21 / 25; Forge and NeoForge get exactly theirs). EULA acceptance is asked once.
- **Properties tab** (Minecraft): every `server.properties` setting as a switch, menu or number - online mode, game
  mode, difficulty, hardcore, PvP, whitelist, max players, MOTD, world type, seed, view / simulation distance, RCON,
  … - plus any other key; saved in place (comments and order kept). Online mode also shows on the Overview.
- Minecraft **Worlds** (switch the active world, generate a new one with a seed and world type, delete), **mods**
  (drag & drop for the loader; vanilla explains how to switch), **operators** (`op` / `deop`), console quick
  commands, **backups** (worlds, mods, config, player lists; `save-all flush` first), **1-click Update** (modded:
  newest loader build for the same version; vanilla: newest release) and **Settings → Server software** to switch
  version or loader with a backup first. Server versions lists the cached Mojang jars.
- Per-instance Java path (Settings), for Hytale and Minecraft.
- Linux and macOS **install themselves**: run the downloaded program and the dashboard offers to install it for your
  user (Linux: `~/.local/share/Hyve` with an app menu entry, icon and `~/.local/bin/hyve`; macOS:
  `~/Applications/Hyve.app`), or to update an older installed copy. `--install` and `--uninstall [--delete-data]`
  do the same from a terminal.

### Changed
- **Releases have exactly three programs**, one per system, each the same file for the first install and for updates:
  `Hyve-setup.exe`, `hyve-linux-x64`, `hyve-macos-arm64` (+ `SHA256SUMS.txt`). The macOS `.dmg`, the Linux
  `-headless` build and the copies under the pre-0.4 HyOrchestrator names are gone: those older copies need one
  manual download of the new file (it then updates itself as before).
- Linux no longer needs GTK / WebKit: one binary runs on desktops and servers. With a display the UI opens as a
  Chrome / Chromium / Edge / Brave **app window** (closing it quits Hyve), else in the default browser with a
  **Quit Hyve** button in the sidebar; without a display it runs headless as before.
- Backups skip lock files a running server holds (Minecraft's `session.lock`) and never leave a half-written zip.

## [0.4.0] - 2026-11-07
### Changed
- **HyOrchestrator is now Hyve.** New program and release file names (`hyve.exe`, `Hyve-setup.exe`,
  `hyve-linux-x64`, `hyve-macos-arm64`, `Hyve-macos-arm64.dmg`). Installed copies update into Hyve by themselves:
  releases also carry the files under their old names, the Windows setup keeps the same install (folder, data, Apps
  entry) and removes the old program and shortcuts. Existing data folders keep working where they are.

## [0.3.1] - 2026-11-07
### Changed
- Instance overview: the console preview is gone (the Console tab has it). Next to **Connect** there is now an
  **At a glance** panel - worlds, active mods, operators and auth mode - each tile opens its tab. A crashed server's
  banner has an **Open console** button.

## [0.3.0] - 2026-11-07
### Added
- **Hytale account - sign in once for every server** (Settings → Hytale account, or step 3 of Get started). Uses
  Hytale's official server token flow: each server start gets a fresh game session passed in through
  `HYTALE_SERVER_SESSION_TOKEN` / `HYTALE_SERVER_IDENTITY_TOKEN` and `--owner-uuid`, so servers no longer ask for a
  code when they start. The login refreshes itself; it only needs renewing after 30 days without HyOrchestrator.
- Connect panel: the **local network** and **internet** address (IP + port) of each server, each with a Copy button.
- Dashboard **Get started** strip: Java → server files → Hytale account → your server, with the next action on each step.

### Changed
- Data (instances, worlds, versions, backups) now lives in a `data` folder **next to the program**, i.e. in the
  folder chosen at install time. Data from older versions (`%LOCALAPPDATA%\HyOrchestrator\data`) is moved there on
  the first start of an installed copy when both are on the same drive; `--data-dir` still overrides it.
- Refreshed design: one spacing scale and control height, stat cards with a fixed footer (chart or meter) in a
  strict 4 / 2 / 1 column grid, equal-height panels, an instance header with status avatar, chips and one action
  bar, full-width equal tabs, symmetric instance cards (Start / Manage), identical source cards on Server versions,
  and two-column forms. Sidebar: a "+" next to Instances.

## [0.2.0] - 2026-11-07
### Added
- Effortless Hytale sign-in: when the official downloader or a server needs your Hytale account, a
  "Sign in to Hytale" card shows the code with **Open sign-in page** (the link already carries the code, nothing
  to type) and **Copy code**; the desktop app opens the page in your browser by itself. The downloader then
  continues on its own.
- Servers that start unauthenticated begin the device sign-in automatically and save the login after it
  succeeds (`/auth persistence Encrypted`), so restarts stay signed in. "Sign in again" starts a new one.
- Server versions shows whether the downloader is signed in, with **Sign out**.
- The downloader's progress fills the task's progress bar; the downloader refreshes itself weekly.

### Fixed
- Linux / macOS: mod and backup file names written with `\` (from a Windows browser) were not cut down to the
  file name - this also made the CI tests fail on Linux and macOS.
- The Hytale downloader is ended with HyOrchestrator if it is closed while the downloader waits for a sign-in.
- CI: actions/checkout v5 (Node 24).

## [0.1.0] - 2026-11-07
### Added
- First release of HyOrchestrator, a pure-Rust Hytale server orchestrator. Made by Akulav.
- Desktop window (wry/tao) and a headless mode that serves the same Dioxus LiveView UI on a local web
  server, picked automatically when there is no display; access links carry a secret token.
- Instances: create any number of isolated servers with their own version, UDP port, RAM limits, auth mode,
  JVM / server arguments and auto-restart after crashes.
- Server versions: download the latest release / pre-release with the official Hytale Downloader CLI, import
  from the Hytale launcher or from a zip / folder; switch any instance to any cached version.
- Worlds: generate any number of worlds with a chosen or random seed (numbers or words), toggle PvP, delete.
- Players: online list read from the console, make / remove operators, kick.
- Mods: drag & drop .jar / .zip mods onto an instance, enable / disable, remove.
- Telemetry: machine CPU / RAM, and per server CPU, RAM, players and uptime with live charts.
- Console: live output with filter, command input, clickable Hytale device-login links and a login helper.
- 1-click update of an instance (backup → latest version → swap → restart) and full "world + mods" backups
  with restore (a safety backup is made first).
- Servers are stopped cleanly when HyOrchestrator quits, and never left orphaned if it crashes.
- Java 25 detection and one-click install of Eclipse Temurin 25.
- In-app updater from GitHub releases (SHA-256 verified): Windows runs the setup silently on the install
  folder, Linux / macOS swap the program in place.
- Windows setup (Inno Setup): choose the folder, optional desktop icon, updates find the previous install.
- GitHub Actions: checks on Windows / Linux / macOS, release builds for Windows x64, Linux x64 (desktop and
  headless) and macOS Apple Silicon.
