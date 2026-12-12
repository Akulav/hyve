//! Multi-step operations run as background tasks: 1-click update, version switch, backup / restore,
//! version downloads and imports, Java install.

use anyhow::{Result, anyhow, bail};

use crate::state::{Game, Loader, Shared, spawn_task};
use crate::{backup, instance, minecraft, process, versions};

/// 1-click update: backup → fetch the latest version of the instance's patchline → stop → swap the
/// server files → start again (if it was running).
pub fn update_instance(state: &Shared, id: &str) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    if state.running_task_for(id).is_some() {
        bail!("another task is running for this instance");
    }
    let id = id.to_string();
    if inst.game == Game::Minecraft {
        // modded: the newest loader build for the same game version (mods keep working);
        // vanilla: the newest Minecraft release (the world is upgraded - a backup is made first)
        return Ok(spawn_task(state, format!("Update {}", inst.name), Some(&id.clone()), move |st, task| async move {
            st.task_step(&task, (0.0, 1.0), 0.0, 0.05, "Checking for a newer server…");
            let (game, lv) = if inst.loader == Loader::Vanilla {
                (minecraft::latest_release(&st).await?, String::new())
            } else {
                (inst.version.clone(), minecraft::latest_loader(&st, inst.loader, &inst.version).await?)
            };
            if game == inst.version && lv == inst.loader_version && !inst.launch.is_empty() {
                return Ok(format!("{} is already up to date ({})", inst.name, instance::software_label(&inst)));
            }
            st.task_step(&task, (0.0, 1.0), 0.05, 1.0, "Updating…");
            reinstall_minecraft(&st, &task, &id, &game, inst.loader, &lv, true).await?;
            if game != inst.version {
                forget_old_minecraft_jar(&st, &task, &inst.version);
            }
            Ok(format!("{} updated to {}", inst.name, st.instance(&id).map(|i| instance::software_label(&i)).unwrap_or_default()))
        }));
    }
    Ok(spawn_task(state, format!("Update {}", inst.name), Some(&id.clone()), move |st, task| async move {
        // most of the time goes into the download (several GB) when there is one
        st.task_step(&task, (0.0, 1.0), 0.0, 0.6, "Checking for a newer server…");
        let latest = versions::download_latest(&st, &task, &inst.patchline).await?;
        if latest == inst.version {
            return Ok(format!("{} is already on the latest {} ({latest})", inst.name, inst.patchline));
        }
        st.task_step(&task, (0.0, 1.0), 0.6, 1.0, "Updating…");
        switch_version(&st, &task, &id, &latest, true).await?;
        forget_old_version(&st, &task, &inst.version);
        Ok(format!("{} updated: {} → {latest}", inst.name, inst.version))
    }))
}

/// After an update: the version the instance left is deleted from the cache unless another instance
/// still uses it (a Hytale version is several GB, mostly Assets.zip). Switching versions by hand keeps them.
fn forget_old_version(st: &Shared, task: &str, old: &str) {
    if old.is_empty() || st.instances.read().iter().any(|i| i.game == Game::Hytale && i.version == old) {
        return;
    }
    match versions::delete(st, old) {
        Ok(()) => st.task_log(task, format!("Deleted the old version {old} from the cache")),
        Err(e) => st.task_log(task, format!("Could not delete the old version {old}: {e}")),
    }
}

/// Same for Minecraft: Mojang's server jar of the game version left behind, if nobody uses it any more.
fn forget_old_minecraft_jar(st: &Shared, task: &str, old: &str) {
    if old.is_empty() || st.instances.read().iter().any(|i| i.game == Game::Minecraft && i.version == old) {
        return;
    }
    if minecraft::cached_jars(st).iter().any(|(v, _)| v == old) {
        match minecraft::delete_cached_jar(st, old) {
            Ok(()) => st.task_log(task, format!("Deleted the old Minecraft {old} server jar from the cache")),
            Err(e) => st.task_log(task, format!("Could not delete the old Minecraft {old} server jar: {e}")),
        }
    }
}

/// Puts `version` into the instance (backup first, stop / restart around it).
async fn switch_version(st: &Shared, task: &str, id: &str, version: &str, backup_first: bool) -> Result<()> {
    let whole = st.task_range(task);
    let was_running = st.status(id).is_active();
    if backup_first {
        st.task_step(task, whole, 0.0, 0.5, "Backing up world + mods…");
        let file = backup::create(st, id, "before-update", task).await?;
        st.task_log(task, format!("Backup: {file}"));
    }
    if was_running {
        st.task_step(task, whole, 0.5, 0.6, "Stopping the server…");
        let _ = process::send_command(st, id, "/say Server is updating, back in a minute!");
        process::stop(st, id).await?;
    }
    st.task_step(task, whole, 0.6, 0.95, "Installing the new server files…");
    let (s2, i2, v2, t2) = (st.clone(), id.to_string(), version.to_string(), task.to_string());
    tokio::task::spawn_blocking(move || instance::install_version_files(&s2, &i2, &v2, |p| s2.task_update(&t2, None, Some(p)))).await??;
    st.update_instance(id, |i| i.version = version.to_string())?;
    st.system_log(id, format!("Server version is now {version}"));
    if was_running {
        st.task_step(task, whole, 0.95, 1.0, "Starting the server…");
        process::start_from_task(st, id).await?;
    }
    Ok(())
}

/// Minecraft: (re)installs the server software, with a backup first and the server stopped / restarted
/// around it.
async fn reinstall_minecraft(st: &Shared, task: &str, id: &str, game: &str, loader: Loader, loader_version: &str, backup_first: bool) -> Result<()> {
    let whole = st.task_range(task);
    let was_running = st.status(id).is_active();
    if backup_first {
        st.task_step(task, whole, 0.0, 0.4, "Backing up world + mods…");
        let file = backup::create(st, id, "before-update", task).await?;
        st.task_log(task, format!("Backup: {file}"));
    }
    if was_running {
        st.task_step(task, whole, 0.4, 0.5, "Stopping the server…");
        let _ = process::send_command(st, id, "say Server is updating, back in a minute!");
        process::stop(st, id).await?;
    }
    st.task_step(task, whole, if backup_first { 0.5 } else { 0.0 }, 0.95, "Installing…");
    minecraft::install(st, task, id, game, loader, loader_version).await?;
    if was_running {
        st.task_step(task, whole, 0.95, 1.0, "Starting the server…");
        process::start_from_task(st, id).await?;
    }
    Ok(())
}

/// Installs the server software of a new Minecraft instance.
pub fn install_minecraft(state: &Shared, id: &str) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    let id = id.to_string();
    Ok(spawn_task(state, format!("Install {}", instance::software_label(&inst)), Some(&id.clone()), move |st, task| async move {
        minecraft::install(&st, &task, &id, &inst.version, inst.loader, &inst.loader_version).await
    }))
}

/// Minecraft: switch to another game version and / or loader (backup first).
pub fn change_minecraft(state: &Shared, id: &str, game: &str, loader: Loader, loader_version: &str) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    if state.running_task_for(id).is_some() {
        bail!("another task is running for this instance");
    }
    if game.trim().is_empty() {
        bail!("pick a Minecraft version");
    }
    let (id, game, lv) = (id.to_string(), game.trim().to_string(), loader_version.trim().to_string());
    let what = if loader == Loader::Vanilla { format!("Minecraft {game}") } else { format!("{} on Minecraft {game}", loader.label()) };
    Ok(spawn_task(state, format!("{}: install {what}", inst.name), Some(&id.clone()), move |st, task| async move {
        let backup = !inst.launch.is_empty();
        reinstall_minecraft(&st, &task, &id, &game, loader, &lv, backup).await?;
        Ok(format!("{} now runs {}", inst.name, st.instance(&id).map(|i| instance::software_label(&i)).unwrap_or_default()))
    }))
}

/// Installs Temurin `major` for a Minecraft server that needs it (once at a time).
pub fn install_java_major(state: &Shared, major: u32) {
    let title = format!("Install Java {major} (Eclipse Temurin)");
    if state.tasks.read().iter().any(|t| t.status == crate::state::TaskStatus::Running && t.title == title) {
        return;
    }
    spawn_task(state, title, None, move |st, task| crate::java::install_major_task(st, task, major));
}

/// Switches an instance to another cached version (up or down).
pub fn change_version(state: &Shared, id: &str, version: &str) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    if !versions::is_complete(state, version) {
        bail!("version {version} is not in the cache");
    }
    if inst.version == version {
        bail!("{} already uses {version}", inst.name);
    }
    busy(state, id)?;
    let (id, version) = (id.to_string(), version.to_string());
    Ok(spawn_task(state, format!("{}: switch to {version}", inst.name), Some(&id.clone()), move |st, task| async move {
        switch_version(&st, &task, &id, &version, true).await?;
        Ok(format!("{} now runs {version}", inst.name))
    }))
}

/// Refuses when another task (update, install, restore…) works on this instance.
fn busy(state: &Shared, id: &str) -> Result<()> {
    match state.running_task_for(id) {
        Some(t) => bail!("wait for \"{}\" to finish", t.title),
        None => Ok(()),
    }
}

pub fn backup_now(state: &Shared, id: &str, label: String) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    busy(state, id)?;
    let id = id.to_string();
    Ok(spawn_task(state, format!("Back up {}", inst.name), Some(&id.clone()), move |st, task| async move {
        st.task_step(&task, (0.0, 1.0), 0.0, 1.0, "Packing world + mods…");
        let file = backup::create(&st, &id, &label, &task).await?;
        Ok(format!("Backup saved: {file}"))
    }))
}

/// Turns an uploaded zip (`upload`, deleted afterwards) into a backup of the instance, as a task.
pub fn import_backup(state: &Shared, id: &str, upload: std::path::PathBuf, name: String) -> Result<String> {
    let Some(inst) = state.instance(id) else {
        let _ = std::fs::remove_file(&upload);
        bail!("instance not found");
    };
    if let Err(e) = busy(state, id) {
        let _ = std::fs::remove_file(&upload);
        return Err(e);
    }
    let id = id.to_string();
    Ok(spawn_task(state, format!("Import a backup into {}", inst.name), Some(&id.clone()), move |st, task| async move {
        let file = backup::import(&st, &id, upload, &name, &task).await?;
        Ok(format!("Backup imported: {file}. Restore it from the Backups tab."))
    }))
}

pub fn restore(state: &Shared, id: &str, file: String) -> Result<String> {
    let inst = state.instance(id).ok_or_else(|| anyhow!("instance not found"))?;
    if state.status(id).is_active() {
        bail!("stop the server before restoring");
    }
    busy(state, id)?;
    let id = id.to_string();
    Ok(spawn_task(state, format!("Restore {}", inst.name), Some(&id.clone()), move |st, task| async move {
        backup::restore(&st, &id, &file, &task).await
    }))
}

pub fn download_version(state: &Shared, patchline: &str) -> String {
    let p = patchline.to_string();
    spawn_task(state, format!("Download latest {p} server"), None, move |st, task| async move {
        let v = versions::download_latest(&st, &task, &p).await?;
        Ok(format!("Version {v} is ready"))
    })
}

/// Imports a server from a path on the machine running Hyve: a .zip or a folder.
pub fn import_path(state: &Shared, path: &str) -> Result<String> {
    let p = std::path::PathBuf::from(path.trim().trim_matches('"'));
    if !p.exists() {
        bail!("{} does not exist", p.display());
    }
    Ok(spawn_task(state, format!("Import {}", p.display()), None, move |st, task| async move {
        let v = if p.is_dir() {
            versions::install_folder(&st, &task, &p, None, "release", "import", false).await?
        } else {
            versions::install_zip(&st, &task, &p, None, "release", "import").await?
        };
        Ok(format!("Version {v} imported"))
    }))
}

/// Signs the Hytale account in once (device code); every server then starts signed in.
pub fn sign_in_account(state: &Shared) -> Result<String> {
    if crate::account::signing_in() {
        bail!("a sign-in is already waiting - approve the code shown on the card");
    }
    Ok(spawn_task(state, "Sign in to Hytale (all servers)", None, crate::account::sign_in))
}

pub fn install_java(state: &Shared) -> String {
    spawn_task(state, "Install Java 25 (Eclipse Temurin)", None, crate::java::install_temurin)
}
