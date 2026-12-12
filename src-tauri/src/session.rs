//! Unlocked-chest sessions: unlocking into a private workspace, background
//! checkpoints, auto-lock timers and re-locking.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notify::{RecursiveMode, Watcher};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::chest::{self, ChestSettings, CloseBehavior, Header, Manifest, ProgressFn};
use crate::crypto::Key;
use crate::error::{Error, Result};
use crate::library::{chest_name, Library};

const CHECKPOINT_EVERY: Duration = Duration::from_secs(90);
/// Delay imposed after a wrong password before another attempt is allowed.
pub const WRONG_PASSWORD_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Locked,
    Unlocking,
    Unlocked,
    Syncing,
    Locking,
}

struct Info {
    state: State,
    name: String,
    chest_path: PathBuf,
    workspace: PathBuf,
    settings: ChestSettings,
    unlocked_at: SystemTime,
    closed_at: Option<SystemTime>,
    last_sync: SystemTime,
    recovered: bool,
    hint: Option<String>,
    file_count: usize,
    total_size: u64,
}

struct Crypto {
    key: Key,
    header: Header,
    baseline: Manifest,
}

struct Slot {
    info: Mutex<Info>,
    crypto: Mutex<Crypto>,
    dirty: Arc<AtomicBool>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChestStatus {
    pub id: String,
    pub name: String,
    pub path: String,
    pub exists: bool,
    pub state: State,
    pub workspace: Option<String>,
    pub unlocked_at: Option<i64>,
    pub auto_lock_at: Option<i64>,
    pub grace_lock_at: Option<i64>,
    pub window_open: bool,
    pub settings: Option<ChestSettings>,
    pub recovered: bool,
    pub needs_recovery: bool,
    pub last_sync: Option<i64>,
    pub hint: Option<String>,
    pub file_count: Option<usize>,
    pub total_size: Option<u64>,
    pub last_opened: i64,
}

#[derive(Clone, Serialize)]
struct ProgressEvent<'a> {
    id: &'a str,
    #[serde(flatten)]
    progress: &'a chest::Progress,
}

#[derive(Clone, Serialize)]
pub struct LockedEvent {
    pub id: String,
    pub reason: String,
}

fn ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct Manager {
    app: AppHandle,
    pub root: PathBuf,
    pub library: Arc<Library>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    unlocking: Mutex<HashSet<String>>,
    /// Per-chest time before which password attempts are refused.
    cooldown: Mutex<HashMap<String, Instant>>,
    windows: Mutex<HashSet<String>>,
    pub quitting: AtomicBool,
}

impl Manager {
    pub fn new(app: AppHandle, root: PathBuf, library: Arc<Library>) -> Arc<Self> {
        let _ = fs::create_dir_all(&root);
        let _ = fs::set_permissions(&root, fs::Permissions::from_mode(0o700));
        let _ = fs::write(root.join(".metadata_never_index"), b"");
        // Keep decrypted workspaces out of Time Machine backups.
        let _ = std::process::Command::new("/usr/bin/tmutil")
            .arg("addexclusion")
            .arg(&root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        Arc::new(Manager {
            app,
            root,
            library,
            slots: Mutex::new(HashMap::new()),
            unlocking: Mutex::new(HashSet::new()),
            cooldown: Mutex::new(HashMap::new()),
            windows: Mutex::new(HashSet::new()),
            quitting: AtomicBool::new(false),
        })
    }

    fn slot(&self, id: &str) -> Option<Arc<Slot>> {
        self.slots.lock().get(id).cloned()
    }

    pub fn unlocked_ids(&self) -> Vec<String> {
        self.slots.lock().keys().cloned().collect()
    }

    pub fn emit_status(&self, id: &str) {
        if let Ok(s) = self.status(id) {
            let _ = self.app.emit("chest-status", s);
        }
        let _ = self.app.emit("library-changed", ());
        crate::tray::refresh(&self.app);
    }

    fn progress_fn(&self, id: &str) -> ProgressFn {
        let app = self.app.clone();
        let id = id.to_string();
        Arc::new(move |p| {
            let _ = app.emit("chest-progress", ProgressEvent { id: &id, progress: p });
        })
    }

    fn workspace_parent(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// A workspace left behind by a crash or forced quit.
    pub fn stale_workspace(&self, id: &str) -> Option<PathBuf> {
        let parent = self.workspace_parent(id);
        fs::read_dir(&parent)
            .ok()?
            .flatten()
            .find(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path())
    }

    pub fn chest_path(&self, id: &str) -> Result<PathBuf> {
        self.library
            .get(id)
            .map(|i| PathBuf::from(i.path))
            .ok_or_else(|| Error::NotFound("Unknown chest".into()))
    }

    pub fn status(&self, id: &str) -> Result<ChestStatus> {
        let item = self.library.get(id).ok_or_else(|| Error::NotFound("Unknown chest".into()))?;
        let path = PathBuf::from(&item.path);
        let window_open = self.windows.lock().contains(id);
        if let Some(slot) = self.slot(id) {
            let i = slot.info.lock();
            let auto_lock_at = i.settings.auto_lock_secs.map(|s| ms(i.unlocked_at) + s as i64 * 1000);
            let grace_lock_at = match (i.closed_at, i.settings.close_behavior) {
                (Some(c), CloseBehavior::Delay(s)) if !window_open => Some(ms(c) + s as i64 * 1000),
                _ => None,
            };
            return Ok(ChestStatus {
                id: id.into(),
                name: i.name.clone(),
                path: item.path.clone(),
                exists: true,
                state: i.state,
                workspace: Some(i.workspace.to_string_lossy().into_owned()),
                unlocked_at: Some(ms(i.unlocked_at)),
                auto_lock_at,
                grace_lock_at,
                window_open,
                settings: Some(i.settings.clone()),
                recovered: i.recovered,
                needs_recovery: false,
                last_sync: Some(ms(i.last_sync)),
                hint: i.hint.clone(),
                file_count: Some(i.file_count),
                total_size: Some(i.total_size),
                last_opened: item.last_opened,
            });
        }
        let header = chest::read_header(&path).ok();
        let state = if self.unlocking.lock().contains(id) { State::Unlocking } else { State::Locked };
        Ok(ChestStatus {
            id: id.into(),
            name: chest_name(&path),
            path: item.path.clone(),
            exists: header.is_some(),
            state,
            workspace: None,
            unlocked_at: None,
            auto_lock_at: None,
            grace_lock_at: None,
            window_open,
            settings: None,
            recovered: false,
            needs_recovery: self.stale_workspace(id).is_some(),
            last_sync: None,
            hint: header.and_then(|h| h.hint),
            file_count: None,
            total_size: None,
            last_opened: item.last_opened,
        })
    }

    pub fn workspace(&self, id: &str) -> Result<PathBuf> {
        let slot = self.slot(id).ok_or(Error::Locked)?;
        let i = slot.info.lock();
        match i.state {
            State::Unlocked | State::Syncing => Ok(i.workspace.clone()),
            State::Locking => Err(Error::Busy),
            _ => Err(Error::Locked),
        }
    }

    pub fn show_hidden(&self, id: &str) -> bool {
        self.slot(id).map(|s| s.info.lock().settings.show_hidden).unwrap_or(false)
    }

    // ------------------------------------------------------------ password attempts

    fn check_cooldown(&self, id: &str) -> Result<()> {
        if let Some(until) = self.cooldown.lock().get(id) {
            let now = Instant::now();
            if *until > now {
                let secs = (*until - now).as_secs_f64().ceil() as u64;
                return Err(Error::CoolDown(secs.max(1)));
            }
        }
        Ok(())
    }

    /// Runs a password check, starting the cooldown when the password is wrong.
    fn attempt<T>(&self, id: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.check_cooldown(id)?;
        let r = f();
        match &r {
            Err(Error::WrongPassword) => {
                self.cooldown.lock().insert(id.to_string(), Instant::now() + WRONG_PASSWORD_COOLDOWN);
            }
            Ok(_) => {
                self.cooldown.lock().remove(id);
            }
            _ => {}
        }
        r
    }

    // ------------------------------------------------------------ unlock

    pub fn unlock(self: &Arc<Self>, id: &str, password: &str) -> Result<ChestStatus> {
        if self.slot(id).is_some() {
            return self.status(id);
        }
        if !self.unlocking.lock().insert(id.to_string()) {
            return Err(Error::Busy);
        }
        self.emit_status(id);
        let res = self.do_unlock(id, password);
        self.unlocking.lock().remove(id);
        self.emit_status(id);
        res?;
        self.status(id)
    }

    fn do_unlock(self: &Arc<Self>, id: &str, password: &str) -> Result<()> {
        let chest_path = self.chest_path(id)?;
        let header = chest::read_header(&chest_path)?;
        if header.id != id {
            return Err(Error::Invalid("This chest file was replaced by a different chest".into()));
        }
        let key = self.attempt(id, || chest::unlock_key(&header, password))?;
        let manifest = chest::read_manifest(&chest_path, &header, &key)?;
        let name = chest_name(&chest_path);
        let parent = self.workspace_parent(id);

        let (workspace, recovered) = match self.stale_workspace(id) {
            Some(ws) => {
                // Resume a workspace left by a crash; it holds the newest data.
                let wanted = parent.join(&name);
                let ws = if ws != wanted && !wanted.exists() && fs::rename(&ws, &wanted).is_ok() { wanted } else { ws };
                (ws, true)
            }
            None => {
                fs::create_dir_all(&parent)?;
                fs::set_permissions(&parent, fs::Permissions::from_mode(0o700))?;
                let partial = parent.join(format!(".partial-{}", &crate::crypto::random_id()[..8]));
                if let Err(e) = chest::decrypt_tree(&chest_path, &header.id, &key, &manifest, &partial, self.progress_fn(id)) {
                    let _ = fs::remove_dir_all(&partial);
                    return Err(e);
                }
                let ws = parent.join(&name);
                fs::rename(&partial, &ws)?;
                (ws, false)
            }
        };
        // Clean any leftover partial extraction.
        if let Ok(rd) = fs::read_dir(&parent) {
            for e in rd.flatten() {
                if e.file_name().to_string_lossy().starts_with(".partial-") {
                    let _ = fs::remove_dir_all(e.path());
                }
            }
        }

        let now = SystemTime::now();
        let slot = Arc::new(Slot {
            info: Mutex::new(Info {
                state: State::Unlocked,
                name,
                chest_path,
                workspace: workspace.clone(),
                settings: manifest.settings.clone(),
                unlocked_at: now,
                closed_at: if self.windows.lock().contains(id) { None } else { Some(now) },
                last_sync: now,
                recovered,
                hint: header.hint.clone(),
                file_count: manifest.file_count(),
                total_size: manifest.total_size(),
            }),
            crypto: Mutex::new(Crypto { key, header, baseline: manifest }),
            dirty: Arc::new(AtomicBool::new(recovered)),
            watcher: Mutex::new(None),
        });
        *slot.watcher.lock() = self.start_watcher(id, &workspace, slot.dirty.clone());
        self.slots.lock().insert(id.to_string(), slot);
        let _ = self.library.upsert(&self.chest_path(id)?, true);
        if recovered {
            // Secure recovered changes right away.
            let me = self.clone();
            let id = id.to_string();
            std::thread::spawn(move || {
                let _ = me.checkpoint(&id);
            });
        }
        Ok(())
    }

    fn start_watcher(&self, id: &str, ws: &Path, dirty: Arc<AtomicBool>) -> Option<notify::RecommendedWatcher> {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                let _ = tx.send(());
            }
        })
        .ok()?;
        watcher.watch(ws, RecursiveMode::Recursive).ok()?;
        let app = self.app.clone();
        let id = id.to_string();
        std::thread::spawn(move || {
            while rx.recv().is_ok() {
                dirty.store(true, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(150));
                while rx.try_recv().is_ok() {}
                let _ = app.emit("chest-fs-changed", &id);
            }
        });
        Some(watcher)
    }

    // ------------------------------------------------------------ sync / lock

    /// Encrypts pending changes without locking.
    pub fn checkpoint(&self, id: &str) -> Result<()> {
        let slot = self.slot(id).ok_or(Error::Locked)?;
        {
            let mut i = slot.info.lock();
            if i.state != State::Unlocked {
                return Err(Error::Busy);
            }
            i.state = State::Syncing;
        }
        self.emit_status(id);
        let res = (|| -> Result<()> {
            let mut c = slot.crypto.lock();
            let (chest_path, ws, settings) = {
                let i = slot.info.lock();
                (i.chest_path.clone(), i.workspace.clone(), i.settings.clone())
            };
            slot.dirty.store(false, Ordering::Relaxed);
            let m = chest::sync_workspace(&chest_path, &c.header, &c.key, &ws, &c.baseline, &settings, chest::no_progress())?;
            let mut i = slot.info.lock();
            i.file_count = m.file_count();
            i.total_size = m.total_size();
            i.last_sync = SystemTime::now();
            i.recovered = false;
            c.baseline = m;
            Ok(())
        })();
        if res.is_err() {
            slot.dirty.store(true, Ordering::Relaxed);
        }
        {
            let mut i = slot.info.lock();
            if i.state == State::Syncing {
                i.state = State::Unlocked;
            }
        }
        self.emit_status(id);
        res
    }

    /// Re-encrypts the workspace into the chest and removes the plaintext.
    pub fn lock(&self, id: &str, reason: &str) -> Result<()> {
        let Some(slot) = self.slot(id) else { return Ok(()) };
        {
            let mut i = slot.info.lock();
            if i.state == State::Locking {
                return Err(Error::Busy);
            }
            i.state = State::Locking;
        }
        self.emit_status(id);
        // Stop watching before we delete the workspace.
        slot.watcher.lock().take();

        let res = (|| -> Result<()> {
            let c = slot.crypto.lock();
            let (chest_path, ws, settings) = {
                let i = slot.info.lock();
                (i.chest_path.clone(), i.workspace.clone(), i.settings.clone())
            };
            if !chest::is_chest(&chest_path) {
                return Err(Error::NotFound(format!(
                    "The chest file is missing ({}). Your files are kept unlocked until it is found.",
                    chest_path.display()
                )));
            }
            chest::sync_workspace(&chest_path, &c.header, &c.key, &ws, &c.baseline, &settings, self.progress_fn(id))?;
            chest::remove_tree(&ws)?;
            let _ = fs::remove_dir_all(self.workspace_parent(id));
            Ok(())
        })();

        match res {
            Ok(()) => {
                self.slots.lock().remove(id);
                let _ = self.app.emit("chest-locked", LockedEvent { id: id.into(), reason: reason.into() });
                self.emit_status(id);
                Ok(())
            }
            Err(e) => {
                {
                    let mut i = slot.info.lock();
                    i.state = State::Unlocked;
                    let ws = i.workspace.clone();
                    drop(i);
                    *slot.watcher.lock() = self.start_watcher(id, &ws, slot.dirty.clone());
                }
                let _ = self.app.emit("chest-error", serde_json::json!({ "id": id, "message": format!("Couldn't lock: {e}") }));
                self.emit_status(id);
                Err(e)
            }
        }
    }

    pub fn lock_async(self: &Arc<Self>, id: &str, reason: &str) {
        let me = self.clone();
        let id = id.to_string();
        let reason = reason.to_string();
        std::thread::spawn(move || {
            let _ = me.lock(&id, &reason);
        });
    }

    pub fn lock_all(&self, reason: &str) {
        let ids = self.unlocked_ids();
        std::thread::scope(|s| {
            for id in &ids {
                s.spawn(move || {
                    let _ = self.lock(id, reason);
                });
            }
        });
    }

    // ------------------------------------------------------------ settings

    pub fn update_settings(&self, id: &str, settings: ChestSettings) -> Result<ChestStatus> {
        let slot = self.slot(id).ok_or(Error::Locked)?;
        {
            let mut c = slot.crypto.lock();
            let chest_path = slot.info.lock().chest_path.clone();
            let mut m = c.baseline.clone();
            m.settings = settings.clone();
            chest::write_manifest(&chest_path, &c.header, &c.key, &m)?;
            c.baseline = m;
            slot.info.lock().settings = settings;
        }
        self.emit_status(id);
        self.status(id)
    }

    pub fn restart_timer(&self, id: &str) -> Result<ChestStatus> {
        let slot = self.slot(id).ok_or(Error::Locked)?;
        slot.info.lock().unlocked_at = SystemTime::now();
        self.emit_status(id);
        self.status(id)
    }

    pub fn change_password(&self, id: &str, old: &str, new: &str, hint: Option<String>) -> Result<()> {
        let path = self.chest_path(id)?;
        // Hold the crypto lock so no sync writes the header concurrently.
        let slot = self.slot(id);
        let _guard = slot.as_ref().map(|s| s.crypto.lock());
        self.attempt(id, || chest::change_password(&path, old, new, hint.clone()))?;
        drop(_guard);
        if let Some(s) = slot {
            let h = chest::read_header(&path)?;
            s.crypto.lock().header = h;
            s.info.lock().hint = hint.filter(|h| !h.trim().is_empty());
        }
        self.emit_status(id);
        Ok(())
    }

    /// Turns the chest back into a regular folder next to the chest file.
    pub fn remove_protection(&self, id: &str) -> Result<PathBuf> {
        let slot = self.slot(id).ok_or(Error::Locked)?;
        {
            let mut i = slot.info.lock();
            if i.state != State::Unlocked {
                return Err(Error::Busy);
            }
            i.state = State::Locking;
        }
        slot.watcher.lock().take();
        let res = (|| -> Result<PathBuf> {
            let _c = slot.crypto.lock();
            let (chest_path, ws, name) = {
                let i = slot.info.lock();
                (i.chest_path.clone(), i.workspace.clone(), i.name.clone())
            };
            let parent = chest_path.parent().ok_or_else(|| Error::Invalid("invalid chest location".into()))?;
            let target = parent.join(crate::fsops::unique_name(parent, &name, true, None));
            chest::move_tree(&ws, &target)?;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o755));
            fs::remove_dir_all(&chest_path)?;
            let _ = fs::remove_dir_all(self.workspace_parent(id));
            Ok(target)
        })();
        match res {
            Ok(p) => {
                self.slots.lock().remove(id);
                self.library.remove(id);
                let _ = self.app.emit("library-changed", ());
                crate::tray::refresh(&self.app);
                Ok(p)
            }
            Err(e) => {
                let ws = {
                    let mut i = slot.info.lock();
                    i.state = State::Unlocked;
                    i.workspace.clone()
                };
                *slot.watcher.lock() = self.start_watcher(id, &ws, slot.dirty.clone());
                self.emit_status(id);
                Err(e)
            }
        }
    }

    /// The chest package was renamed or moved while unlocked.
    pub fn relocate(&self, id: &str, new_path: &Path) {
        if let Some(slot) = self.slot(id) {
            let mut i = slot.info.lock();
            i.chest_path = new_path.to_path_buf();
            i.name = chest_name(new_path);
        }
        self.library.set_path(id, new_path);
    }

    // ------------------------------------------------------------ windows

    pub fn window_opened(&self, id: &str) {
        self.windows.lock().insert(id.to_string());
        if let Some(slot) = self.slot(id) {
            slot.info.lock().closed_at = None;
        }
        self.emit_status(id);
    }

    pub fn window_closed(self: &Arc<Self>, id: &str) {
        self.windows.lock().remove(id);
        if let Some(slot) = self.slot(id) {
            let behavior = {
                let mut i = slot.info.lock();
                i.closed_at = Some(SystemTime::now());
                i.settings.close_behavior
            };
            if behavior == CloseBehavior::Immediate && !self.quitting.load(Ordering::Relaxed) {
                self.lock_async(id, "closed");
                return;
            }
        }
        self.emit_status(id);
    }

    // ------------------------------------------------------------ timers

    /// Background loop: auto-lock timers, sleep / screen-lock detection,
    /// periodic checkpoints.
    pub fn run_ticker(self: Arc<Self>) {
        std::thread::spawn(move || {
            let mut last_wall = SystemTime::now();
            let mut last_mono = Instant::now();
            let mut was_screen_locked = false;
            loop {
                std::thread::sleep(Duration::from_secs(1));
                if self.quitting.load(Ordering::Relaxed) {
                    continue;
                }
                let wall = SystemTime::now();
                let mono = Instant::now();
                let wall_d = wall.duration_since(last_wall).unwrap_or_default();
                let mono_d = mono.duration_since(last_mono);
                // Monotonic time stops while the Mac sleeps; wall time doesn't.
                let slept = wall_d > mono_d + Duration::from_secs(20);
                last_wall = wall;
                last_mono = mono;

                let ids = self.unlocked_ids();
                if ids.is_empty() {
                    was_screen_locked = false;
                    continue;
                }
                let screen_locked = crate::macos::screen_locked();
                let screen_just_locked = screen_locked && !was_screen_locked;
                was_screen_locked = screen_locked;
                let windows = self.windows.lock().clone();

                for id in ids {
                    let Some(slot) = self.slot(&id) else { continue };
                    let (reason, wants_checkpoint) = {
                        let i = slot.info.lock();
                        if i.state != State::Unlocked {
                            continue;
                        }
                        let mut reason = None;
                        if let Some(secs) = i.settings.auto_lock_secs {
                            if wall.duration_since(i.unlocked_at).unwrap_or_default() >= Duration::from_secs(secs) {
                                reason = Some("timeout");
                            }
                        }
                        if !windows.contains(&id) {
                            if let Some(closed) = i.closed_at {
                                match i.settings.close_behavior {
                                    CloseBehavior::Delay(s)
                                        if wall.duration_since(closed).unwrap_or_default() >= Duration::from_secs(s) =>
                                    {
                                        reason = Some("closed")
                                    }
                                    CloseBehavior::Immediate => reason = Some("closed"),
                                    _ => {}
                                }
                            }
                        }
                        if slept && i.settings.lock_on_sleep {
                            reason = Some("sleep");
                        }
                        if screen_just_locked && i.settings.lock_on_screen_lock {
                            reason = Some("screen_lock");
                        }
                        let wants = slot.dirty.load(Ordering::Relaxed)
                            && wall.duration_since(i.last_sync).unwrap_or_default() >= CHECKPOINT_EVERY;
                        (reason, wants)
                    };
                    if let Some(r) = reason {
                        self.lock_async(&id, r);
                    } else if wants_checkpoint {
                        let me = self.clone();
                        std::thread::spawn(move || {
                            let _ = me.checkpoint(&id);
                        });
                    }
                }
            }
        });
    }
}
