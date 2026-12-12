//! Tauri commands exposed to the frontend.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager as _, State};

use crate::chest::{self, ChestSettings};
use crate::error::{Error, Result};
use crate::fsops::{self, DirStats, FileItem, TextPreview};
use crate::session::{ChestStatus, Manager};

type Mgr<'a> = State<'a, Arc<Manager>>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| Error::Invalid(e.to_string()))?
}

fn progress_for_job(app: &AppHandle, job: String) -> chest::ProgressFn {
    let app = app.clone();
    Arc::new(move |p| {
        let mut v = serde_json::to_value(p).unwrap_or_default();
        v["id"] = serde_json::Value::String(job.clone());
        let _ = app.emit("chest-progress", v);
    })
}

// ---------------------------------------------------------------- library

#[tauri::command]
pub fn library_list(mgr: Mgr) -> Vec<ChestStatus> {
    mgr.library.list().iter().filter_map(|i| mgr.status(&i.id).ok()).collect()
}

#[tauri::command]
pub fn library_add(app: AppHandle, mgr: Mgr, path: String) -> Result<ChestStatus> {
    let id = mgr.library.upsert(Path::new(&path), false)?;
    let _ = app.emit("library-changed", ());
    mgr.status(&id)
}

#[tauri::command]
pub fn library_remove(app: AppHandle, mgr: Mgr, id: String) -> Result<()> {
    if mgr.unlocked_ids().contains(&id) {
        return Err(Error::Invalid("Lock the chest before removing it from the list".into()));
    }
    mgr.library.remove(&id);
    let _ = app.emit("library-changed", ());
    Ok(())
}

#[tauri::command]
pub fn locate_chest(app: AppHandle, mgr: Mgr, id: String, path: String) -> Result<ChestStatus> {
    let p = PathBuf::from(&path);
    let h = chest::read_header(&p)?;
    if h.id != id {
        return Err(Error::Invalid("That's a different chest".into()));
    }
    mgr.relocate(&id, &p);
    let _ = app.emit("library-changed", ());
    mgr.status(&id)
}

#[tauri::command]
pub fn open_chest_window(app: AppHandle, id: String) -> Result<()> {
    crate::windows::open_chest(&app, &id)
}

#[tauri::command]
pub fn open_chest_path(app: AppHandle, mgr: Mgr, path: String) -> Result<String> {
    let id = mgr.library.upsert(Path::new(&path), true)?;
    crate::windows::open_chest(&app, &id)?;
    let _ = app.emit("library-changed", ());
    Ok(id)
}

#[tauri::command]
pub fn show_library(app: AppHandle) {
    crate::windows::show_main(&app);
}

#[tauri::command]
pub fn reveal_chest(mgr: Mgr, id: String) -> Result<()> {
    let p = mgr.chest_path(&id)?;
    Command::new("open").arg("-R").arg(p).spawn()?;
    Ok(())
}

#[derive(Serialize)]
pub struct FolderInfo {
    pub name: String,
    pub path: String,
    pub parent: String,
    pub files: u64,
    pub folders: u64,
    pub size: u64,
    pub allowed: bool,
    pub reason: Option<String>,
    pub is_chest: bool,
    pub dest_exists: bool,
}

fn forbidden_reason(p: &Path, mgr: &Manager) -> Option<String> {
    let home = dirs::home_dir().unwrap_or_default();
    if p == home || p.components().count() <= 3 {
        return Some("This folder is too important to encrypt as a whole. Pick a folder inside it.".into());
    }
    let protected = ["/System", "/Library", "/Applications", "/usr", "/bin", "/sbin", "/private/etc", "/private/var/db", "/opt", "/cores"];
    if protected.iter().any(|r| p.starts_with(r)) {
        return Some("System folders can't be turned into chests.".into());
    }
    for special in ["Library", "Desktop", "Documents", "Downloads", "Pictures", "Movies", "Music", "Applications", "Public"] {
        if p == home.join(special) {
            return Some(format!("Your {special} folder can't be encrypted as a whole. Pick a folder inside it."));
        }
    }
    if p.starts_with(home.join("Library")) {
        return Some("Folders inside Library can't be turned into chests.".into());
    }
    if p.starts_with(&mgr.root) {
        return Some("This is an unlocked chest's working folder.".into());
    }
    if p.extension().map(|e| e == "app").unwrap_or(false) {
        return Some("Applications can't be turned into chests.".into());
    }
    None
}

#[tauri::command]
pub async fn inspect_folder(mgr: Mgr<'_>, path: String) -> Result<FolderInfo> {
    let mgr = mgr.inner().clone();
    blocking(move || {
        let p = PathBuf::from(&path);
        if !p.is_dir() {
            return Err(Error::Invalid("Please choose a folder".into()));
        }
        let is_chest = chest::is_chest(&p);
        let stats = if is_chest { DirStats::default() } else { fsops::dir_stats(&p, &["".into()])? };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let parent = p.parent().map(|x| x.to_path_buf()).unwrap_or_default();
        let dest_exists = parent.join(format!("{name}.{}", chest::EXTENSION)).exists();
        let reason = if is_chest { Some("This is already a chest.".into()) } else { forbidden_reason(&p, &mgr) };
        Ok(FolderInfo {
            name,
            path: path.clone(),
            parent: parent.to_string_lossy().into_owned(),
            files: stats.files,
            folders: stats.folders,
            size: stats.size,
            allowed: reason.is_none(),
            reason,
            is_chest,
            dest_exists,
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginalAction {
    Trash,
    Delete,
    Keep,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn create_chest(
    app: AppHandle,
    mgr: Mgr<'_>,
    parent: String,
    name: String,
    password: String,
    hint: Option<String>,
    job: String,
    source: Option<String>,
    original: Option<OriginalAction>,
    open: bool,
) -> Result<ChestStatus> {
    let mgr = mgr.inner().clone();
    let app2 = app.clone();
    let pw = password.clone();
    let id = blocking(move || {
        fsops::validate_name(&name)?;
        let parent = PathBuf::from(&parent);
        if !parent.is_dir() {
            return Err(Error::Invalid("The destination folder doesn't exist".into()));
        }
        let src = source.as_ref().map(PathBuf::from);
        if let Some(s) = &src {
            if let Some(r) = forbidden_reason(s, &mgr) {
                return Err(Error::Invalid(r));
            }
        }
        let dest = parent.join(format!("{}.{}", name.trim(), chest::EXTENSION));
        let header = chest::create_chest(&dest, &pw, hint, src.as_deref(), progress_for_job(&app2, job))?;
        if let Some(s) = &src {
            match original.unwrap_or(OriginalAction::Keep) {
                OriginalAction::Trash => {
                    if let Err(e) = trash::delete(s) {
                        let _ = app2.emit("toast", format!("Chest created, but the original folder couldn't be moved to the Trash: {e}"));
                    }
                }
                OriginalAction::Delete => {
                    std::fs::remove_dir_all(s)?;
                }
                OriginalAction::Keep => {}
            }
        }
        mgr.library.upsert(&dest, true)?;
        Ok(header.id)
    })
    .await?;
    let _ = app.emit("library-changed", ());
    let mgr = mgr_handle(&app);
    if open {
        crate::windows::open_chest(&app, &id)?;
        let m = mgr.clone();
        let id2 = id.clone();
        blocking(move || m.unlock(&id2, &password)).await?;
    }
    mgr.status(&id)
}

fn mgr_handle(app: &AppHandle) -> Arc<Manager> {
    app.state::<Arc<Manager>>().inner().clone()
}

#[tauri::command]
pub async fn trash_paths(paths: Vec<String>) -> Result<()> {
    blocking(move || {
        let ps: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        trash::delete_all(&ps).map_err(|e| Error::Invalid(e.to_string()))
    })
    .await
}

// ---------------------------------------------------------------- session

#[tauri::command]
pub fn chest_status(mgr: Mgr, id: String) -> Result<ChestStatus> {
    mgr.status(&id)
}

#[tauri::command]
pub async fn unlock_chest(mgr: Mgr<'_>, id: String, password: String) -> Result<ChestStatus> {
    let mgr = mgr.inner().clone();
    blocking(move || mgr.unlock(&id, &password)).await
}

#[tauri::command]
pub async fn lock_chest(mgr: Mgr<'_>, id: String) -> Result<()> {
    let mgr = mgr.inner().clone();
    blocking(move || mgr.lock(&id, "manual")).await
}

#[tauri::command]
pub async fn lock_all(mgr: Mgr<'_>) -> Result<()> {
    let mgr = mgr.inner().clone();
    blocking(move || {
        mgr.lock_all("manual");
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn sync_chest(mgr: Mgr<'_>, id: String) -> Result<()> {
    let mgr = mgr.inner().clone();
    blocking(move || mgr.checkpoint(&id)).await
}

#[tauri::command]
pub async fn update_settings(mgr: Mgr<'_>, id: String, settings: ChestSettings) -> Result<ChestStatus> {
    let mgr = mgr.inner().clone();
    blocking(move || mgr.update_settings(&id, settings)).await
}

#[tauri::command]
pub fn restart_timer(mgr: Mgr, id: String) -> Result<ChestStatus> {
    mgr.restart_timer(&id)
}

#[tauri::command]
pub async fn change_password(mgr: Mgr<'_>, id: String, old: String, new: String, hint: Option<String>) -> Result<()> {
    let mgr = mgr.inner().clone();
    blocking(move || mgr.change_password(&id, &old, &new, hint)).await
}

#[tauri::command]
pub async fn remove_protection(app: AppHandle, mgr: Mgr<'_>, id: String) -> Result<String> {
    let mgr = mgr.inner().clone();
    let path = blocking(move || mgr.remove_protection(&id)).await?;
    let _ = Command::new("open").arg("-R").arg(&path).spawn();
    let _ = app.emit("library-changed", ());
    Ok(path.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------- explorer

#[tauri::command]
pub fn list_dir(mgr: Mgr, id: String, path: String) -> Result<Vec<FileItem>> {
    let root = mgr.workspace(&id)?;
    fsops::list_dir(&root, &path, mgr.show_hidden(&id))
}

#[tauri::command]
pub fn stat_item(mgr: Mgr, id: String, path: String) -> Result<FileItem> {
    fsops::stat(&mgr.workspace(&id)?, &path)
}

#[tauri::command]
pub async fn dir_stats(mgr: Mgr<'_>, id: String, paths: Vec<String>) -> Result<DirStats> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::dir_stats(&root, &paths)).await
}

#[tauri::command]
pub fn create_folder(mgr: Mgr, id: String, parent: String, name: Option<String>) -> Result<String> {
    fsops::create_folder(&mgr.workspace(&id)?, &parent, name.as_deref())
}

#[tauri::command]
pub fn create_file(mgr: Mgr, id: String, parent: String, name: Option<String>) -> Result<String> {
    fsops::create_file(&mgr.workspace(&id)?, &parent, name.as_deref())
}

#[tauri::command]
pub fn rename_item(mgr: Mgr, id: String, path: String, name: String) -> Result<String> {
    fsops::rename(&mgr.workspace(&id)?, &path, &name)
}

#[tauri::command]
pub async fn delete_items(mgr: Mgr<'_>, id: String, paths: Vec<String>) -> Result<()> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::delete(&root, &paths)).await
}

#[tauri::command]
pub async fn copy_items(mgr: Mgr<'_>, id: String, paths: Vec<String>, dest: String) -> Result<Vec<String>> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::copy_items(&root, &paths, &dest)).await
}

#[tauri::command]
pub async fn move_items(mgr: Mgr<'_>, id: String, paths: Vec<String>, dest: String) -> Result<Vec<String>> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::move_items(&root, &paths, &dest)).await
}

#[tauri::command]
pub async fn duplicate_items(mgr: Mgr<'_>, id: String, paths: Vec<String>) -> Result<Vec<String>> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::duplicate(&root, &paths)).await
}

#[tauri::command]
pub async fn import_paths(mgr: Mgr<'_>, id: String, sources: Vec<String>, dest: String, move_items: bool) -> Result<Vec<String>> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::import(&root, &sources, &dest, move_items)).await
}

#[tauri::command]
pub async fn export_items(mgr: Mgr<'_>, id: String, paths: Vec<String>, dest: String) -> Result<Vec<String>> {
    let root = mgr.workspace(&id)?;
    blocking(move || fsops::export(&root, &paths, &dest)).await
}

#[tauri::command]
pub async fn search_items(mgr: Mgr<'_>, id: String, base: String, query: String) -> Result<Vec<FileItem>> {
    let root = mgr.workspace(&id)?;
    let hidden = mgr.show_hidden(&id);
    blocking(move || fsops::search(&root, &base, &query, hidden, 500)).await
}

#[tauri::command]
pub fn read_text(mgr: Mgr, id: String, path: String, max: Option<usize>) -> Result<TextPreview> {
    fsops::read_text(&mgr.workspace(&id)?, &path, max.unwrap_or(256 * 1024))
}

#[tauri::command]
pub fn open_item(mgr: Mgr, id: String, path: String) -> Result<()> {
    let p = fsops::resolve(&mgr.workspace(&id)?, &path)?;
    Command::new("open").arg(p).spawn()?;
    Ok(())
}

/// Applications able to open an item, for the "Open With" menu.
#[tauri::command]
pub fn apps_for_item(mgr: Mgr, id: String, path: String) -> Result<Vec<crate::macos::AppInfo>> {
    let p = fsops::resolve(&mgr.workspace(&id)?, &path)?;
    Ok(crate::macos::apps_for(&p))
}

/// Name and icon of an application picked with "Other…".
#[tauri::command]
pub fn app_info(path: String) -> Result<crate::macos::AppInfo> {
    let p = PathBuf::from(&path);
    if p.extension().map(|e| e != "app").unwrap_or(true) || !p.is_dir() {
        return Err(Error::Invalid("Choose an application".into()));
    }
    Ok(crate::macos::AppInfo {
        name: p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        icon: crate::macos::icon_data_url(&p),
        path,
        is_default: false,
    })
}

#[tauri::command]
pub fn open_with(mgr: Mgr, id: String, paths: Vec<String>, app: String) -> Result<()> {
    let root = mgr.workspace(&id)?;
    let abs = paths.iter().map(|p| fsops::resolve(&root, p)).collect::<Result<Vec<_>>>()?;
    let app = PathBuf::from(app);
    if app.extension().map(|e| e != "app").unwrap_or(true) || !app.is_dir() {
        return Err(Error::Invalid("This application no longer exists".into()));
    }
    Command::new("open").arg("-a").arg(&app).args(abs).spawn()?;
    Ok(())
}

#[tauri::command]
pub fn reveal_item(mgr: Mgr, id: String, path: String) -> Result<()> {
    let root = mgr.workspace(&id)?;
    if path.is_empty() {
        Command::new("open").arg(&root).spawn()?;
    } else {
        Command::new("open").arg("-R").arg(fsops::resolve(&root, &path)?).spawn()?;
    }
    Ok(())
}

#[tauri::command]
pub fn quicklook(mgr: Mgr, id: String, paths: Vec<String>) -> Result<()> {
    use std::sync::Mutex;
    static QL: Mutex<Option<std::process::Child>> = Mutex::new(None);
    let root = mgr.workspace(&id)?;
    let abs = paths.iter().map(|p| fsops::resolve(&root, p)).collect::<Result<Vec<_>>>()?;
    let mut guard = QL.lock().unwrap();
    if let Some(mut c) = guard.take() {
        let _ = c.kill();
    }
    let child = Command::new("/usr/bin/qlmanage")
        .arg("-p")
        .args(abs)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    *guard = Some(child);
    Ok(())
}

#[tauri::command]
pub fn clipboard_copy(mgr: Mgr, id: String, paths: Vec<String>) -> Result<bool> {
    let root = mgr.workspace(&id)?;
    let abs = paths.iter().map(|p| fsops::resolve(&root, p)).collect::<Result<Vec<_>>>()?;
    Ok(crate::macos::write_files(&abs))
}

#[tauri::command]
pub fn clipboard_text(text: String) -> bool {
    crate::macos::write_text(&text)
}

#[tauri::command]
pub fn clipboard_files() -> Vec<String> {
    crate::macos::read_files().iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

#[derive(Serialize)]
pub struct PasteResult {
    pub paths: Vec<String>,
    pub imported_from_outside: Vec<String>,
}

/// Pastes the files on the system pasteboard into `dest`. Items already in
/// this chest are copied (or moved, when listed in `cut`); outside items are
/// imported as copies.
#[tauri::command]
pub async fn clipboard_paste(mgr: Mgr<'_>, id: String, dest: String, cut: Vec<String>) -> Result<PasteResult> {
    let root = mgr.workspace(&id)?;
    blocking(move || {
        let files = crate::macos::read_files();
        let mut out = Vec::new();
        let mut outside = Vec::new();
        let dest_abs = fsops::resolve(&root, &dest)?;
        for f in files {
            if let Ok(rel) = f.strip_prefix(&root) {
                let rel = rel.to_string_lossy().into_owned();
                let moved = cut.contains(&rel);
                let r = fsops::transfer(&[f.clone()], &dest_abs, moved, true)?;
                out.extend(r.iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().into_owned()));
            } else if f.exists() {
                if chest::is_chest(&f) {
                    return Err(Error::Invalid("You can't put a chest inside another chest".into()));
                }
                let r = fsops::transfer(&[f.clone()], &dest_abs, false, false)?;
                out.extend(r.iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().into_owned()));
                outside.push(f.to_string_lossy().into_owned());
            }
        }
        Ok(PasteResult { paths: out, imported_from_outside: outside })
    })
    .await
}

#[tauri::command]
pub fn drag_icon_path(app: AppHandle) -> Result<String> {
    // A small icon used as the drag image when dragging files out to Finder.
    let dir = app.path().app_cache_dir().map_err(|e| Error::Invalid(e.to_string()))?;
    std::fs::create_dir_all(&dir)?;
    let p = dir.join("drag-icon.png");
    if !p.exists() {
        std::fs::write(&p, include_bytes!("../icons/64x64.png"))?;
    }
    Ok(p.to_string_lossy().into_owned())
}
