//! Backups of an instance's "world + mods" (Hytale: universe/, mods/ and the server's JSON configs;
//! Minecraft: world folders, mods/, config/, server.properties and player lists) as zip files in
//! `data/backups/<instance>/`, restoring them (only the parts a backup holds are replaced), and importing a zip made elsewhere (another Hyve, a copy of a
//! server folder, a single Minecraft world) as a backup of an instance.

use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::instance::data_items;
use crate::state::{Game, Shared};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BackupInfo {
    pub file: String,
    pub label: String,
    pub size: u64,
    pub created: i64,
}

/// `20260107-153012_before-update.zip` -> "before update"
fn label_of(file: &str) -> String {
    file.trim_end_matches(".zip").split_once('_').map(|(_, l)| l.replace('-', " ")).unwrap_or_default()
}

fn safe_label(label: &str) -> String {
    let s: String = label.trim().chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    s.chars().take(40).collect()
}

pub fn list(state: &Shared, id: &str) -> Vec<BackupInfo> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(state.paths.backup_dir(id)) {
        for e in rd.flatten() {
            let file = e.file_name().to_string_lossy().to_string();
            if !file.ends_with(".zip") {
                continue;
            }
            let meta = e.metadata().ok();
            let created = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            out.push(BackupInfo { label: label_of(&file), size: meta.map(|m| m.len()).unwrap_or(0), created, file });
        }
    }
    out.sort_by(|a, b| b.file.cmp(&a.file));
    out
}

fn backup_path(state: &Shared, id: &str, file: &str) -> Result<PathBuf> {
    state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    let name = crate::instance::base_name(file);
    if !name.ends_with(".zip") || name.starts_with('.') {
        bail!("invalid backup");
    }
    let p = state.paths.backup_dir(id).join(name);
    if !p.is_file() {
        bail!("backup {file} not found");
    }
    Ok(p)
}

/// Zips the instance's world + mods. Works while the server runs (it may be writing: for a
/// guaranteed-consistent copy, back up while stopped). Returns the file name. Progress goes to `task`'s
/// current step.
pub async fn create(state: &Shared, id: &str, label: &str, task: &str) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let label = safe_label(label);
    let base_name = if label.is_empty() { stamp.to_string() } else { format!("{stamp}_{label}") };
    let file = free_name(&state.paths.backup_dir(id), &base_name);
    let zip = state.paths.backup_dir(id).join(&file);
    if state.status(id).is_active() {
        // ask the server to flush chunks first (harmless if the command doesn't exist)
        // the caller's own wording ("Safety backup…", "Backing up…") comes back after this
        let said = state.tasks.read().iter().find(|t| t.id == task).map(|t| t.message.clone()).unwrap_or_default();
        state.task_update(task, Some("Saving the world…"), None);
        let _ = crate::process::send_command(state, id, crate::process::save_command(inst.game));
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        state.task_update(task, Some(&said), None);
    }
    state.task_update(task, None, Some(0.0));
    let base = state.paths.server_dir(id);
    let z2 = zip.clone();
    let items = data_items(state, id);
    let (st, t) = (state.clone(), task.to_string());
    // zip_paths writes under a temporary name: a backup that fails half way never shows up in the list
    let count = tokio::task::spawn_blocking(move || {
        let refs: Vec<&str> = items.iter().map(String::as_str).collect();
        crate::archive::zip_paths(&base, &refs, &z2, |p| st.task_update(&t, None, Some(p)))
    })
    .await??;
    state.notify();
    crate::logln(&format!("[{}] backup {file}: {count} files", inst.name));
    Ok(file)
}

/// Replaces the instance's world + mods with a backup. The server must be stopped; a safety backup of
/// the current state is made first.
pub async fn restore(state: &Shared, id: &str, file: &str, task: &str) -> Result<String> {
    if state.status(id).is_active() {
        bail!("stop the server before restoring");
    }
    let zip = backup_path(state, id, file)?;
    // a damaged or empty file is refused before anything is touched (and before a needless safety backup)
    let z0 = zip.clone();
    let items = tokio::task::spawn_blocking(move || top_level_names(&z0)).await?.context("nothing was changed")?;
    if items.is_empty() {
        bail!("{file} is empty - nothing was changed");
    }
    let whole = state.task_range(task);
    state.task_step(task, whole, 0.0, 0.45, "Safety backup of the current state…");
    let safety = create(state, id, "before-restore", task).await.context("the safety backup failed, nothing was restored")?;
    state.task_step(task, whole, 0.45, 1.0, "Restoring files…");
    let base = state.paths.server_dir(id);
    let (st, t) = (state.clone(), task.to_string());
    tokio::task::spawn_blocking(move || -> Result<()> {
        // only what the backup holds is replaced: a world-only backup keeps the mods, properties and player lists
        for item in items {
            let p = base.join(&item);
            if p.is_dir() {
                std::fs::remove_dir_all(&p)?;
            } else if p.is_file() {
                std::fs::remove_file(&p)?;
            }
        }
        crate::archive::extract_zip(&zip, &base, |p| st.task_update(&t, None, Some(p)))?;
        std::fs::create_dir_all(base.join("mods"))?;
        Ok(())
    })
    .await?
    .with_context(|| format!("the restore failed half way - restore {safety} to get the previous state back"))?;
    state.notify();
    Ok(format!("Restored {file} (the previous state is saved as {safety})"))
}

/// `<base>.zip` in `dir`, or `<base>-2.zip`, `-3`… when that name is taken (two backups in one second).
fn free_name(dir: &Path, base: &str) -> String {
    let mut name = format!("{base}.zip");
    let mut n = 2;
    while dir.join(&name).exists() {
        name = format!("{base}-{n}.zip");
        n += 1;
    }
    name
}

/// The files and folders at the top of a zip (`world`, `mods`, `server.properties`…).
fn top_level_names(zip: &Path) -> Result<Vec<String>> {
    let archive = zip::ZipArchive::new(std::fs::File::open(zip)?).context("the backup is not a readable zip")?;
    let mut names: Vec<String> = archive
        .file_names()
        .filter_map(|n| n.ok()?.replace('\\', "/").split('/').next().map(str::to_string))
        .filter(|n| !n.is_empty() && n != "." && n != ".." && !n.contains(':'))
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

pub fn delete(state: &Shared, id: &str, file: &str) -> Result<()> {
    std::fs::remove_file(backup_path(state, id, file)?)?;
    state.notify();
    Ok(())
}

/// Folders a zip tool or the system adds that never belong to a server.
fn is_junk(name: &str) -> bool {
    name == "__MACOSX" || name == ".DS_Store" || name == "Thumbs.db" || name == "desktop.ini"
}

fn entries(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !is_junk(n)).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// What an unpacked archive holds, for an instance of `game`: `(folder, items, wrap)`. `items` are the
/// backup's files and folders inside `folder`; `wrap` names the one folder that `folder` itself becomes
/// (a zipped `universe/`, or a bare Minecraft world).
#[derive(Debug, PartialEq)]
pub struct Layout {
    pub root: PathBuf,
    pub items: Vec<String>,
    pub wrap: Option<String>,
}

fn recognize(dir: &Path, game: Game, level_name: &str) -> Option<Layout> {
    let names = entries(dir);
    let has = |n: &str| names.iter().any(|x| x == n);
    match game {
        Game::Hytale => {
            let items: Vec<String> = crate::instance::DATA_ITEMS.iter().filter(|i| has(i)).map(|i| i.to_string()).collect();
            // mods/ alone isn't enough: a Minecraft server has one too
            let minecraft = has("server.properties") || names.iter().any(|n| dir.join(n).join("level.dat").is_file());
            if has("universe") || (has("mods") && !minecraft) {
                return Some(Layout { root: dir.to_path_buf(), items, wrap: None });
            }
            if has("worlds") && dir.join("worlds").is_dir() {
                // the universe folder itself was zipped
                return Some(Layout { root: dir.to_path_buf(), items: names, wrap: Some("universe".into()) });
            }
            None
        }
        Game::Minecraft => {
            if has("level.dat") {
                // one world folder: it becomes the world the server loads
                return Some(Layout { root: dir.to_path_buf(), items: names, wrap: Some(level_name.to_string()) });
            }
            if let [only] = names.as_slice()
                && dir.join(only).join("level.dat").is_file()
            {
                // a zipped world folder (`survival/level.dat`): also the world the server loads
                return Some(Layout { root: dir.join(only), items: entries(&dir.join(only)), wrap: Some(level_name.to_string()) });
            }
            let items: Vec<String> = crate::minecraft::data_items(dir).into_iter().filter(|i| has(i)).collect();
            let worlds = names.iter().any(|n| dir.join(n).join("level.dat").is_file());
            (!has("universe") && (worlds || has("mods") || has("server.properties"))).then(|| Layout { root: dir.to_path_buf(), items, wrap: None })
        }
    }
}

/// Finds the backup inside an unpacked archive: at the top, or below folders that only hold one folder
/// (`MyServer.zip` → `MyServer/universe/…`).
pub fn find_layout(dir: &Path, game: Game, level_name: &str) -> Option<Layout> {
    let mut dir = dir.to_path_buf();
    for _ in 0..6 {
        if let Some(l) = recognize(&dir, game, level_name) {
            return Some(l);
        }
        let names = entries(&dir);
        match names.as_slice() {
            [only] if dir.join(only).is_dir() => dir = dir.join(only),
            _ => return None,
        }
    }
    None
}

/// Turns an uploaded zip into a backup of instance `id` (only the world + mods parts are kept, laid out the
/// way restore expects). `upload` is deleted afterwards. Returns the backup's file name.
pub async fn import(state: &Shared, id: &str, upload: PathBuf, original_name: &str, task: &str) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    let level_name = match inst.game {
        // a folder name only (server.properties is editable: never a path like `../x`)
        Game::Minecraft => crate::minecraft::load_properties(state, id).get("level-name").and_then(|n| crate::instance::validate_world_name(n).ok()).unwrap_or_else(|| "world".into()),
        Game::Hytale => String::new(),
    };
    let work = state.paths.tmp.join(format!("import-{}", crate::state::new_id()));
    let stem = crate::instance::base_name(original_name).trim_end_matches(".zip").trim_end_matches(".ZIP").to_string();
    let label = safe_label(&format!("imported {stem}"));
    let file = free_name(&state.paths.backup_dir(id), &format!("{}_{label}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    let zip = state.paths.backup_dir(id).join(&file);
    let game = inst.game;
    let (w, z) = (work.clone(), zip.clone());
    let (st, t) = (state.clone(), task.to_string());
    let whole = state.task_range(task);
    let result = tokio::task::spawn_blocking(move || -> Result<usize> {
        let unpacked = w.join("unpacked");
        std::fs::create_dir_all(&unpacked)?;
        st.task_step(&t, whole, 0.0, 0.5, "Unpacking the archive…");
        let extracted = crate::archive::extract_zip(&upload, &unpacked, |p| st.task_update(&t, None, Some(p)));
        let _ = std::fs::remove_file(&upload);
        if extracted.is_err() {
            bail!("that file is not a zip archive (or it is damaged)");
        }
        let what = match game {
            Game::Hytale => "a Hytale server backup (no universe/ or mods/ folder in it)",
            Game::Minecraft => "a Minecraft server backup (no world with a level.dat, mods/ or server.properties in it)",
        };
        let layout = find_layout(&unpacked, game, &level_name).ok_or_else(|| anyhow!("this doesn't look like {what}"))?;
        if let Some(dir) = z.parent() {
            std::fs::create_dir_all(dir)?;
        }
        st.task_step(&t, whole, 0.5, 1.0, "Packing it as a backup…");
        let report = |p| st.task_update(&t, None, Some(p));
        match layout.wrap {
            None => {
                let refs: Vec<&str> = layout.items.iter().map(String::as_str).collect();
                crate::archive::zip_paths(&layout.root, &refs, &z, report)
            }
            Some(name) => {
                let staged = w.join("staged");
                std::fs::create_dir_all(&staged)?;
                std::fs::rename(&layout.root, staged.join(&name)).context("cannot arrange the backup")?;
                crate::archive::zip_paths(&staged, &[name.as_str()], &z, report)
            }
        }
    })
    .await;
    let _ = std::fs::remove_dir_all(&work);
    let count = match result {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => {
            let _ = std::fs::remove_file(&zip);
            return Err(e);
        }
        Err(e) => {
            let _ = std::fs::remove_file(&zip);
            return Err(e.into());
        }
    };
    if count == 0 {
        let _ = std::fs::remove_file(&zip);
        bail!("the archive has no world or mod files in it");
    }
    state.notify();
    crate::logln(&format!("[{}] imported backup {file}: {count} files", inst.name));
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_roundtrip_through_file_names() {
        assert_eq!(safe_label("Before update!"), "before-update");
        assert_eq!(safe_label("  "), "");
        assert_eq!(label_of("20260107-153012_before-update.zip"), "before update");
        assert_eq!(label_of("20260107-153012.zip"), "");
    }

    fn tree(files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hyve-import-test-{}", crate::state::new_id()));
        for f in files {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        dir
    }

    #[test]
    fn imported_archives_are_recognized() {
        // a Hyve backup / server folder copy, nested one folder deep, with server files that aren't kept
        let d = tree(&["MyServer/universe/worlds/default/config.json", "MyServer/mods/a.jar", "MyServer/config.json", "MyServer/HytaleServer.jar", "__MACOSX/x"]);
        let l = find_layout(&d, Game::Hytale, "").unwrap();
        assert_eq!(l.root, d.join("MyServer"));
        assert_eq!(l.items, vec!["universe", "mods", "config.json"]);
        assert_eq!(l.wrap, None);
        // just the universe folder
        let u = tree(&["worlds/default/config.json", "players/p.json"]);
        assert_eq!(find_layout(&u, Game::Hytale, "").unwrap().wrap.as_deref(), Some("universe"));
        // a single Minecraft world becomes the active world
        let w = tree(&["survival/level.dat", "survival/region/r.0.0.mca"]);
        let l = find_layout(&w, Game::Minecraft, "world").unwrap();
        assert_eq!((l.root.clone(), l.wrap.as_deref()), (w.join("survival"), Some("world")));
        // a Minecraft server folder: worlds + properties, not the server jar
        let m = tree(&["world/level.dat", "world_nether/level.dat", "server.properties", "server.jar", "mods/f.jar"]);
        let l = find_layout(&m, Game::Minecraft, "world").unwrap();
        assert_eq!(l.items, vec!["mods", "server.properties", "world", "world_nether"]);
        // the wrong game, or nothing useful
        assert!(find_layout(&m, Game::Hytale, "").is_none());
        assert!(find_layout(&d, Game::Minecraft, "world").is_none());
        assert!(find_layout(&tree(&["readme.txt"]), Game::Minecraft, "world").is_none());
        // restore replaces only what a backup holds
        let z = m.join("only-world.zip");
        crate::archive::zip_paths(&m, &["world", "server.properties"], &z, |_| {}).unwrap();
        assert_eq!(top_level_names(&z).unwrap(), vec!["server.properties", "world"]);
        for x in [d, u, w, m] {
            let _ = std::fs::remove_dir_all(x);
        }
    }
}
