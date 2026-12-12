//! The on-disk chest format.
//!
//! ```text
//! Name.chest/                 (a macOS package — shown as a single item)
//! ├── chest.json              plaintext header: id, KDF params, wrapped key, hint
//! ├── manifest.bin            encrypted directory tree + per-chest settings
//! ├── blobs/ab/abcdef…        encrypted file contents (random names)
//! └── README.txt
//! ```
//!
//! File names, folder structure, sizes and timestamps live only inside the
//! encrypted manifest. Blobs are opaque random-named files.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use filetime::FileTime;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::crypto::{self, Key, KdfParams};
use crate::error::{Error, Result};

pub const EXTENSION: &str = "chest";
const HEADER_FILE: &str = "chest.json";
const MANIFEST_FILE: &str = "manifest.bin";
const BLOBS_DIR: &str = "blobs";
const FORMAT: &str = "chestlock";
const FORMAT_VERSION: u32 = 1;

/// Files we never store (Finder metadata noise).
pub fn is_ignored_name(name: &str) -> bool {
    name == ".DS_Store" || name == ".localized" || name.starts_with("._")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Header {
    pub format: String,
    pub version: u32,
    pub id: String,
    pub created: i64,
    pub kdf: KdfParams,
    pub wrapped_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Dir,
    File,
    Symlink,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub kind: EntryKind,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime_s: i64,
    #[serde(default)]
    pub mtime_ns: u32,
    #[serde(default)]
    pub mode: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", content = "secs", rename_all = "snake_case")]
pub enum CloseBehavior {
    /// Lock as soon as the chest window is closed.
    Immediate,
    /// Stay unlocked for N seconds after the window is closed.
    Delay(u64),
    /// Stay unlocked until Chestlock quits.
    AppQuit,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChestSettings {
    /// Maximum time the chest may stay unlocked (seconds). None = until the app quits.
    #[serde(default)]
    pub auto_lock_secs: Option<u64>,
    #[serde(default = "default_close")]
    pub close_behavior: CloseBehavior,
    #[serde(default = "yes")]
    pub lock_on_sleep: bool,
    #[serde(default = "yes")]
    pub lock_on_screen_lock: bool,
    #[serde(default)]
    pub show_hidden: bool,
}

fn default_close() -> CloseBehavior {
    CloseBehavior::Immediate
}
fn yes() -> bool {
    true
}

impl Default for ChestSettings {
    fn default() -> Self {
        ChestSettings {
            auto_lock_secs: None,
            close_behavior: CloseBehavior::Immediate,
            lock_on_sleep: true,
            lock_on_screen_lock: true,
            show_hidden: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Manifest {
    pub version: u32,
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub settings: ChestSettings,
    #[serde(default)]
    pub updated: i64,
}

impl Manifest {
    pub fn total_size(&self) -> u64 {
        self.entries.iter().filter(|e| e.kind == EntryKind::File).map(|e| e.size).sum()
    }
    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| e.kind == EntryKind::File).count()
    }
}

// ---------------------------------------------------------------- progress

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done_items: u64,
    pub total_items: u64,
}

pub type ProgressFn = Arc<dyn Fn(&Progress) + Send + Sync>;

pub fn no_progress() -> ProgressFn {
    Arc::new(|_| {})
}

/// Thread-safe progress accumulator that throttles callbacks.
struct Reporter {
    phase: &'static str,
    total_bytes: u64,
    total_items: u64,
    bytes: AtomicU64,
    items: AtomicU64,
    start: Instant,
    /// Milliseconds since `start` of the last emitted update.
    last_ms: AtomicU64,
    sink: ProgressFn,
}

impl Reporter {
    fn new(phase: &'static str, total_bytes: u64, total_items: u64, sink: ProgressFn) -> Self {
        let r = Reporter {
            phase,
            total_bytes,
            total_items,
            bytes: AtomicU64::new(0),
            items: AtomicU64::new(0),
            start: Instant::now(),
            last_ms: AtomicU64::new(0),
            sink,
        };
        r.emit(true);
        r
    }
    fn add_bytes(&self, n: u64) {
        self.bytes.fetch_add(n, Ordering::Relaxed);
        self.emit(false);
    }
    fn add_item(&self) {
        self.items.fetch_add(1, Ordering::Relaxed);
        self.emit(false);
    }
    fn emit(&self, force: bool) {
        // Called from many threads at once: at most one update every 80 ms.
        let now = self.start.elapsed().as_millis() as u64;
        let prev = self.last_ms.load(Ordering::Relaxed);
        if !force && (now.saturating_sub(prev) < 80
            || self.last_ms.compare_exchange(prev, now, Ordering::Relaxed, Ordering::Relaxed).is_err())
        {
            return;
        }
        (self.sink)(&Progress {
            phase: self.phase,
            done_bytes: self.bytes.load(Ordering::Relaxed).min(self.total_bytes),
            total_bytes: self.total_bytes,
            done_items: self.items.load(Ordering::Relaxed),
            total_items: self.total_items,
        });
    }
    fn finish(&self) {
        self.bytes.store(self.total_bytes, Ordering::Relaxed);
        self.items.store(self.total_items, Ordering::Relaxed);
        self.emit(true);
    }
}

// ---------------------------------------------------------------- helpers

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn key_aad(id: &str) -> Vec<u8> {
    format!("chestlock/key/v1/{id}").into_bytes()
}
fn manifest_aad(id: &str) -> Vec<u8> {
    format!("chestlock/manifest/v1/{id}").into_bytes()
}
fn blob_aad(id: &str, blob: &str) -> Vec<u8> {
    format!("chestlock/blob/v1/{id}/{blob}").into_bytes()
}

fn blob_path(chest: &Path, blob: &str) -> PathBuf {
    chest.join(BLOBS_DIR).join(&blob[..2]).join(blob)
}

/// Validates a manifest-relative path and turns it into a PathBuf.
pub fn safe_rel(rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if rel.is_empty() {
        return Ok(PathBuf::new());
    }
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            _ => return Err(Error::Invalid(format!("invalid path: {rel}"))),
        }
    }
    Ok(out)
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension(format!("tmp-{}", &crypto::random_id()[..8]));
    {
        use std::io::Write;
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn mtime_of(meta: &fs::Metadata) -> (i64, u32) {
    let ft = FileTime::from_last_modification_time(meta);
    (ft.unix_seconds(), ft.nanoseconds())
}

/// Marks a directory as a bundle so Finder shows it as a single item even
/// before LaunchServices knows about the `.chest` type.
pub fn set_bundle_bit(path: &Path) {
    #[cfg(target_os = "macos")]
    unsafe {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let Ok(cpath) = CString::new(path.as_os_str().as_bytes()) else { return };
        let name = CString::new("com.apple.FinderInfo").unwrap();
        let mut info = [0u8; 32];
        libc::getxattr(cpath.as_ptr(), name.as_ptr(), info.as_mut_ptr() as *mut _, 32, 0, 0);
        let flags = u16::from_be_bytes([info[8], info[9]]) | 0x2000; // kHasBundle
        info[8..10].copy_from_slice(&flags.to_be_bytes());
        libc::setxattr(cpath.as_ptr(), name.as_ptr(), info.as_ptr() as *const _, 32, 0, 0);
    }
}

// ---------------------------------------------------------------- header / key / manifest

/// Below this size, handling a file is dominated by filesystem metadata
/// (create, rename, delete), which APFS doesn't scale past a few threads:
/// measured on 20,000 4 KB files, 4 threads beat 18 by 25-40%. Bigger files
/// are bound by the cipher and use every core.
const SMALL_FILE: u64 = 256 * 1024;

fn metadata_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(4);
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .thread_name(|i| format!("chestlock-meta-{i}"))
            .build()
            .expect("thread pool")
    })
}

/// Runs `f` for every index, small files on the metadata pool and large ones
/// on all cores, stopping at the first error.
fn for_each_file<F>(indices: &[usize], size_of: impl Fn(usize) -> u64, f: F) -> Result<()>
where
    F: Fn(usize) -> Result<()> + Sync + Send,
{
    let (small, large): (Vec<usize>, Vec<usize>) = indices.iter().partition(|&&i| size_of(i) < SMALL_FILE);
    large.par_iter().try_for_each(|&i| f(i))?;
    metadata_pool().install(|| small.par_iter().try_for_each(|&i| f(i)))
}

/// Names of the blobs currently stored in the chest.
fn existing_blobs(chest: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let Ok(shards) = fs::read_dir(chest.join(BLOBS_DIR)) else { return out };
    for shard in shards.flatten() {
        if let Ok(files) = fs::read_dir(shard.path()) {
            out.extend(files.flatten().filter_map(|f| f.file_name().into_string().ok()).filter(|n| !n.ends_with(".tmp")));
        }
    }
    out
}

/// Hands files, then their parent directories, to the drive with a plain
/// `fsync`, in parallel.
///
/// Rust's `sync_data`/`sync_all` use `F_FULLFSYNC` on macOS, which also
/// flushes the drive's cache and costs about a millisecond each, serialized:
/// 19 s for 20,000 small files. A plain `fsync` is enough here because every
/// batch of blobs is followed by a manifest write (`write_atomic`), whose
/// `F_FULLFSYNC` flushes the drive cache, these blobs included, before the
/// new manifest is renamed into place. So a manifest on disk always refers to
/// blobs on disk.
pub fn sync_files(paths: &[PathBuf]) -> Result<()> {
    fn fsync(p: &Path) -> Result<()> {
        use std::os::fd::AsRawFd;
        let f = fs::File::open(p)?;
        if unsafe { libc::fsync(f.as_raw_fd()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
    paths.par_iter().try_for_each(|p| fsync(p))?;
    let dirs: HashSet<&Path> = paths.iter().filter_map(|p| p.parent()).collect();
    dirs.par_iter().try_for_each(|d| fsync(d))
}

/// Deletes a folder tree, files in parallel. Much faster than
/// `remove_dir_all` for folders with many files.
pub fn remove_tree(root: &Path) -> Result<()> {
    if !root.exists() {
        return Ok(());
    }
    let dirs: Vec<PathBuf> = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_dir())
        .map(|e| e.into_path())
        .collect();
    // One folder per task: threads deleting in the same folder contend on it.
    metadata_pool().install(|| dirs.par_iter().try_for_each(|d| -> Result<()> {
        let Ok(rd) = fs::read_dir(d) else { return Ok(()) };
        for e in rd.flatten() {
            if e.file_type().map(|t| !t.is_dir()).unwrap_or(false) {
                match fs::remove_file(e.path()) {
                    Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
                    _ => {}
                }
            }
        }
        Ok(())
    }))?;
    // Deepest first. Anything created meanwhile is caught by remove_dir_all.
    for d in dirs.iter().rev() {
        if fs::remove_dir(d).is_err() && d.exists() {
            fs::remove_dir_all(d)?;
        }
    }
    Ok(())
}

pub fn is_chest(path: &Path) -> bool {
    path.join(HEADER_FILE).is_file()
}

pub fn read_header(chest: &Path) -> Result<Header> {
    let data = fs::read(chest.join(HEADER_FILE)).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::NotFound(format!("{} is not a Chestlock chest", chest.display()))
        } else {
            Error::Io(e)
        }
    })?;
    let h: Header = serde_json::from_slice(&data)?;
    if h.format != FORMAT {
        return Err(Error::Corrupt("not a chestlock header".into()));
    }
    if h.version > FORMAT_VERSION {
        return Err(Error::Invalid("This chest was created by a newer version of Chestlock".into()));
    }
    Ok(h)
}

fn write_header(chest: &Path, h: &Header) -> Result<()> {
    write_atomic(&chest.join(HEADER_FILE), &serde_json::to_vec_pretty(h)?)
}

pub fn unlock_key(header: &Header, password: &str) -> Result<Key> {
    let kek = crypto::derive_kek(password, &header.kdf)?;
    let wrapped = crypto::unb64(&header.wrapped_key)?;
    let raw = crypto::open(&kek, &key_aad(&header.id), &wrapped).map_err(|_| Error::WrongPassword)?;
    if raw.len() != 32 {
        return Err(Error::Corrupt("bad key length".into()));
    }
    let mut key = zeroize::Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&raw);
    let mut raw = raw;
    zeroize::Zeroize::zeroize(&mut raw);
    Ok(key)
}

fn wrap_key(id: &str, key: &Key, password: &str) -> Result<(KdfParams, String)> {
    let kdf = KdfParams::new_random();
    let kek = crypto::derive_kek(password, &kdf)?;
    let wrapped = crypto::seal(&kek, &key_aad(id), key.as_ref())?;
    Ok((kdf, crypto::b64(&wrapped)))
}

pub fn read_manifest(chest: &Path, header: &Header, key: &Key) -> Result<Manifest> {
    let data = fs::read(chest.join(MANIFEST_FILE))?;
    let plain = zeroize::Zeroizing::new(crypto::open(key, &manifest_aad(&header.id), &data)?);
    let m: Manifest = serde_json::from_slice(&plain)?;
    for e in &m.entries {
        safe_rel(&e.path)?;
        if e.kind == EntryKind::File {
            match &e.blob {
                Some(b) if b.len() == 32 && b.chars().all(|c| c.is_ascii_hexdigit()) => {}
                _ => return Err(Error::Corrupt(format!("bad blob ref for {}", e.path))),
            }
        }
    }
    Ok(m)
}

pub fn write_manifest(chest: &Path, header: &Header, key: &Key, m: &Manifest) -> Result<()> {
    let plain = zeroize::Zeroizing::new(serde_json::to_vec(m)?);
    let sealed = crypto::seal(key, &manifest_aad(&header.id), &plain)?;
    write_atomic(&chest.join(MANIFEST_FILE), &sealed)
}

pub fn change_password(chest: &Path, old: &str, new: &str, hint: Option<String>) -> Result<()> {
    let mut header = read_header(chest)?;
    let key = unlock_key(&header, old)?;
    let (kdf, wrapped) = wrap_key(&header.id, &key, new)?;
    header.kdf = kdf;
    header.wrapped_key = wrapped;
    header.hint = hint.filter(|h| !h.trim().is_empty());
    write_header(chest, &header)
}

// ---------------------------------------------------------------- tree encryption

struct WalkItem {
    rel: String,
    abs: PathBuf,
    kind: EntryKind,
    size: u64,
    mtime: (i64, u32),
    mode: u32,
    target: Option<String>,
}

fn walk_tree(root: &Path) -> Result<Vec<WalkItem>> {
    let mut out = Vec::new();
    let walker = WalkDir::new(root).follow_links(false).sort_by_file_name().min_depth(1);
    let mut it = walker.into_iter();
    while let Some(entry) = it.next() {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                // A file vanished mid-walk: skip it, real errors propagate.
                if e.io_error().map(|io| io.kind() == std::io::ErrorKind::NotFound).unwrap_or(false) {
                    continue;
                }
                return Err(e.into());
            }
        };
        let name = entry.file_name().to_string_lossy();
        if is_ignored_name(&name) {
            if entry.file_type().is_dir() {
                it.skip_current_dir();
            }
            continue;
        }
        let rel_path = entry.path().strip_prefix(root).unwrap();
        let rel = rel_path
            .to_str()
            .ok_or_else(|| Error::Invalid(format!("unsupported file name: {}", rel_path.display())))?
            .to_string();
        let meta = match entry.path().symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        let ft = meta.file_type();
        let (kind, target) = if ft.is_symlink() {
            let t = fs::read_link(entry.path())?;
            (EntryKind::Symlink, Some(t.to_string_lossy().into_owned()))
        } else if ft.is_dir() {
            (EntryKind::Dir, None)
        } else if ft.is_file() {
            (EntryKind::File, None)
        } else {
            continue; // sockets, fifos, devices
        };
        out.push(WalkItem {
            rel,
            abs: entry.path().to_path_buf(),
            kind,
            size: if kind == EntryKind::File { meta.len() } else { 0 },
            mtime: mtime_of(&meta),
            mode: meta.permissions().mode() & 0o7777,
            target,
        });
    }
    Ok(out)
}

/// Encrypts the tree rooted at `src` into the chest's blob store.
/// Files whose size and mtime match `baseline` reuse their existing blob.
pub fn encrypt_tree(
    src: &Path,
    chest: &Path,
    id: &str,
    key: &Key,
    baseline: Option<&Manifest>,
    sink: ProgressFn,
) -> Result<Vec<Entry>> {
    let items = walk_tree(src)?;
    let old: HashMap<&str, &Entry> = baseline
        .map(|m| m.entries.iter().map(|e| (e.path.as_str(), e)).collect())
        .unwrap_or_default();

    let stored = if old.is_empty() { HashSet::new() } else { existing_blobs(chest) };
    let mut entries: Vec<Option<Entry>> = Vec::with_capacity(items.len());
    let mut todo: Vec<usize> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let mut e = Entry {
            path: it.rel.clone(),
            kind: it.kind,
            size: it.size,
            mtime_s: it.mtime.0,
            mtime_ns: it.mtime.1,
            mode: it.mode,
            blob: None,
            target: it.target.clone(),
        };
        if it.kind == EntryKind::File {
            let reuse = old.get(it.rel.as_str()).and_then(|o| {
                let same = o.kind == EntryKind::File
                    && o.size == it.size
                    && o.mtime_s == it.mtime.0
                    && o.mtime_ns == it.mtime.1;
                let blob = o.blob.as_ref()?;
                (same && stored.contains(blob)).then(|| blob.clone())
            });
            match reuse {
                Some(b) => e.blob = Some(b),
                None => todo.push(i),
            }
        }
        entries.push(Some(e));
    }

    let total_bytes: u64 = todo.iter().map(|&i| items[i].size).sum();
    let rep = Reporter::new("encrypting", total_bytes, todo.len() as u64, sink);
    // Create the shard folders up front instead of checking them per file.
    fs::create_dir_all(chest.join(BLOBS_DIR))?;
    if !todo.is_empty() {
        (0..=255u8).into_par_iter().try_for_each(|b| fs::create_dir_all(chest.join(BLOBS_DIR).join(format!("{b:02x}"))))?;
    }

    let slots: Vec<std::sync::Mutex<Option<Result<String>>>> = todo.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let pos: HashMap<usize, usize> = todo.iter().enumerate().map(|(k, &i)| (i, k)).collect();
    for_each_file(&todo, |i| items[i].size, |i| {
            let it = &items[i];
            let blob = crypto::random_id();
            let dst = blob_path(chest, &blob);
            // Written straight to its final name: a blob is random and new,
            // and nothing refers to it until the manifest is written, so a
            // partial blob left by a crash is just garbage that gc removes.
            let r = crypto::encrypt_file(key, &blob_aad(id, &blob), &it.abs, &dst, &|n| rep.add_bytes(n)).map(|_| blob);
            if r.is_err() {
                let _ = fs::remove_file(&dst);
            }
            rep.add_item();
            *slots[pos[&i]].lock().unwrap() = Some(r);
            Ok(())
        })?;
    let results: Vec<(usize, Result<String>)> =
        todo.iter().zip(slots).map(|(&i, s)| (i, s.into_inner().unwrap().expect("every file processed"))).collect();

    let mut vanished = HashSet::new();
    let mut written = Vec::with_capacity(results.len());
    for (i, r) in results {
        match r {
            Ok(b) => {
                written.push(blob_path(chest, &b));
                entries[i].as_mut().unwrap().blob = Some(b);
            }
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                // File deleted while we were encrypting — drop it.
                vanished.insert(i);
            }
            Err(e) => return Err(e),
        }
    }
    // New blobs must be on disk before a manifest refers to them.
    sync_files(&written)?;
    rep.finish();
    Ok(entries
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !vanished.contains(i))
        .filter_map(|(_, e)| e)
        .collect())
}

/// Decrypts every entry of `manifest` into `dest` (which must not exist).
pub fn decrypt_tree(chest: &Path, id: &str, key: &Key, manifest: &Manifest, dest: &Path, sink: ProgressFn) -> Result<()> {
    fs::create_dir_all(dest)?;
    fs::set_permissions(dest, fs::Permissions::from_mode(0o700))?;
    let files: Vec<&Entry> = manifest.entries.iter().filter(|e| e.kind == EntryKind::File).collect();
    let total: u64 = files.iter().map(|e| e.size).sum();
    let rep = Reporter::new("decrypting", total, files.len() as u64, sink);

    for e in manifest.entries.iter().filter(|e| e.kind == EntryKind::Dir) {
        fs::create_dir_all(dest.join(safe_rel(&e.path)?))?;
    }
    let idx: Vec<usize> = (0..files.len()).collect();
    for_each_file(&idx, |i| files[i].size, |i| -> Result<()> {
        let e = files[i];
        let rel = safe_rel(&e.path)?;
        let out = dest.join(&rel);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let blob = e.blob.as_deref().unwrap();
        let mode = if e.mode == 0 { 0o644 } else { e.mode } | 0o600;
        let file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(&out)?;
        crypto::decrypt_into(key, &blob_aad(id, blob), &blob_path(chest, blob), Some(&file), &|n| rep.add_bytes(n))?;
        if mode & 0o022 != 0 || mode & 0o7000 != 0 {
            // Bits the umask strips at creation.
            file.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        let mtime = FileTime::from_unix_time(e.mtime_s, e.mtime_ns);
        filetime::set_file_handle_times(&file, Some(mtime), Some(mtime))?;
        rep.add_item();
        Ok(())
    })?;
    for e in manifest.entries.iter().filter(|e| e.kind == EntryKind::Symlink) {
        let out = dest.join(safe_rel(&e.path)?);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        if let Some(t) = &e.target {
            let _ = std::os::unix::fs::symlink(t, &out);
        }
    }
    // Directories last (deepest first) so their mtimes stick.
    for e in manifest.entries.iter().rev().filter(|e| e.kind == EntryKind::Dir) {
        let p = dest.join(safe_rel(&e.path)?);
        let mode = if e.mode == 0 { 0o755 } else { e.mode };
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(mode | 0o700));
        let _ = filetime::set_file_mtime(&p, FileTime::from_unix_time(e.mtime_s, e.mtime_ns));
    }
    rep.finish();
    Ok(())
}

/// Authenticates every blob referenced by the manifest.
pub fn verify(chest: &Path, id: &str, key: &Key, manifest: &Manifest, sink: ProgressFn) -> Result<()> {
    let files: Vec<&Entry> = manifest.entries.iter().filter(|e| e.kind == EntryKind::File).collect();
    let total: u64 = files.iter().map(|e| e.size).sum();
    let rep = Reporter::new("verifying", total, files.len() as u64, sink);
    let idx: Vec<usize> = (0..files.len()).collect();
    for_each_file(&idx, |i| files[i].size, |i| -> Result<()> {
        let e = files[i];
        let blob = e.blob.as_deref().unwrap();
        crypto::decrypt_file(key, &blob_aad(id, blob), &blob_path(chest, blob), None, &|n| rep.add_bytes(n))?;
        rep.add_item();
        Ok(())
    })?;
    rep.finish();
    Ok(())
}

/// Removes blobs no longer referenced by `manifest`.
pub fn gc_blobs(chest: &Path, manifest: &Manifest) -> Result<usize> {
    let live: HashSet<&str> = manifest.entries.iter().filter_map(|e| e.blob.as_deref()).collect();
    let mut removed = 0;
    let dir = chest.join(BLOBS_DIR);
    if !dir.exists() {
        return Ok(0);
    }
    for entry in WalkDir::new(&dir).min_depth(2).max_depth(2) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if !live.contains(name.as_ref()) {
            fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    // Remove empty shard directories.
    if let Ok(rd) = fs::read_dir(&dir) {
        for d in rd.flatten() {
            let _ = fs::remove_dir(d.path());
        }
    }
    Ok(removed)
}

/// Encrypts the current state of `workspace` into the chest, incrementally.
pub fn sync_workspace(
    chest: &Path,
    header: &Header,
    key: &Key,
    workspace: &Path,
    baseline: &Manifest,
    settings: &ChestSettings,
    sink: ProgressFn,
) -> Result<Manifest> {
    let entries = encrypt_tree(workspace, chest, &header.id, key, Some(baseline), sink)?;
    if entries == baseline.entries && *settings == baseline.settings {
        return Ok(baseline.clone()); // nothing to write
    }
    let m = Manifest { version: FORMAT_VERSION, entries, settings: settings.clone(), updated: now_unix() };
    write_manifest(chest, header, key, &m)?;
    gc_blobs(chest, &m)?;
    Ok(m)
}

const README: &str = "This is a Chestlock encrypted folder.\n\n\
Its contents are encrypted with XChaCha20-Poly1305 using a key derived from your\n\
password with Argon2id. Open it with the Chestlock app to unlock and browse it.\n\n\
Do not modify the files inside this package by hand.\n";

/// Creates a new chest at `dest`. When `src` is given, its contents are
/// encrypted into the chest and verified before the chest is moved into place.
pub fn create_chest(dest: &Path, password: &str, hint: Option<String>, src: Option<&Path>, sink: ProgressFn) -> Result<Header> {
    if dest.exists() {
        return Err(Error::Invalid(format!("{} already exists", dest.display())));
    }
    if password.is_empty() {
        return Err(Error::Invalid("Password cannot be empty".into()));
    }
    let parent = dest.parent().ok_or_else(|| Error::Invalid("invalid destination".into()))?;
    let staging = parent.join(format!(".{}.chestlock-{}", dest.file_name().unwrap().to_string_lossy(), &crypto::random_id()[..8]));
    let result = (|| -> Result<Header> {
        fs::create_dir_all(staging.join(BLOBS_DIR))?;
        let id = uuid::Uuid::new_v4().to_string();
        let key = crypto::random_key();
        let (kdf, wrapped) = wrap_key(&id, &key, password)?;
        let header = Header {
            format: FORMAT.into(),
            version: FORMAT_VERSION,
            id: id.clone(),
            created: now_unix(),
            kdf,
            wrapped_key: wrapped,
            hint: hint.filter(|h| !h.trim().is_empty()),
        };
        let entries = match src {
            Some(s) => encrypt_tree(s, &staging, &id, &key, None, sink.clone())?,
            None => vec![],
        };
        let m = Manifest { version: FORMAT_VERSION, entries, settings: ChestSettings::default(), updated: now_unix() };
        if src.is_some() {
            verify(&staging, &id, &key, &m, sink)?;
        }
        write_manifest(&staging, &header, &key, &m)?;
        write_header(&staging, &header)?;
        fs::write(staging.join("README.txt"), README)?;
        fs::rename(&staging, dest)?;
        set_bundle_bit(dest);
        Ok(header)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

/// Recursively copies a directory tree, preserving mtimes and permissions.
pub fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    let meta = src.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        let t = fs::read_link(src)?;
        std::os::unix::fs::symlink(t, dst)?;
    } else if meta.is_dir() {
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        let _ = fs::set_permissions(dst, meta.permissions());
        let _ = filetime::set_file_mtime(dst, FileTime::from_last_modification_time(&meta));
    } else {
        fs::copy(src, dst)?;
        let _ = filetime::set_file_mtime(dst, FileTime::from_last_modification_time(&meta));
    }
    Ok(())
}

/// Moves a tree, falling back to copy+delete across volumes.
pub fn move_tree(src: &Path, dst: &Path) -> Result<()> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy_tree(src, dst)?;
            if src.is_dir() {
                fs::remove_dir_all(src)?;
            } else {
                fs::remove_file(src)?;
            }
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fast_kdf_header(dest: &Path) -> Header {
        read_header(dest).unwrap()
    }

    #[test]
    fn full_lifecycle() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("My Folder");
        fs::create_dir_all(src.join("sub/deep")).unwrap();
        fs::create_dir_all(src.join("empty")).unwrap();
        fs::write(src.join("a.txt"), b"hello world").unwrap();
        fs::write(src.join("sub/b.bin"), vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
        fs::write(src.join("sub/deep/c.md"), b"# deep").unwrap();
        fs::write(src.join(".DS_Store"), b"junk").unwrap();
        std::os::unix::fs::symlink("a.txt", src.join("link")).unwrap();
        fs::set_permissions(src.join("a.txt"), fs::Permissions::from_mode(0o755)).unwrap();

        let chest = tmp.path().join("My Folder.chest");
        create_chest(&chest, "s3cret", Some("hint".into()), Some(&src), no_progress()).unwrap();
        let header = fast_kdf_header(&chest);
        assert!(matches!(unlock_key(&header, "nope"), Err(Error::WrongPassword)));
        let key = unlock_key(&header, "s3cret").unwrap();
        let m = read_manifest(&chest, &header, &key).unwrap();
        assert_eq!(m.file_count(), 3);
        assert!(!m.entries.iter().any(|e| e.path.contains("DS_Store")));

        // Unlock into a workspace.
        let ws = tmp.path().join("ws");
        decrypt_tree(&chest, &header.id, &key, &m, &ws, no_progress()).unwrap();
        assert_eq!(fs::read(ws.join("a.txt")).unwrap(), b"hello world");
        assert_eq!(fs::read(ws.join("sub/b.bin")).unwrap().len(), 3 * 1024 * 1024 + 5);
        assert!(ws.join("empty").is_dir());
        assert_eq!(fs::read_link(ws.join("link")).unwrap(), Path::new("a.txt"));
        assert_eq!(fs::metadata(ws.join("a.txt")).unwrap().permissions().mode() & 0o777, 0o755);

        // No changes → no new blobs.
        let blobs_before: Vec<_> = WalkDir::new(chest.join(BLOBS_DIR)).into_iter().flatten().filter(|e| e.file_type().is_file()).map(|e| e.path().to_path_buf()).collect();
        let m2 = sync_workspace(&chest, &header, &key, &ws, &m, &m.settings, no_progress()).unwrap();
        let blobs_after: Vec<_> = WalkDir::new(chest.join(BLOBS_DIR)).into_iter().flatten().filter(|e| e.file_type().is_file()).map(|e| e.path().to_path_buf()).collect();
        assert_eq!(blobs_before.len(), blobs_after.len());

        // Modify, delete, add.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(ws.join("a.txt"), b"changed!").unwrap();
        fs::remove_file(ws.join("sub/deep/c.md")).unwrap();
        fs::write(ws.join("new.txt"), b"new").unwrap();
        let m3 = sync_workspace(&chest, &header, &key, &ws, &m2, &m2.settings, no_progress()).unwrap();
        assert_eq!(m3.file_count(), 3);
        let blob_count = WalkDir::new(chest.join(BLOBS_DIR)).into_iter().flatten().filter(|e| e.file_type().is_file()).count();
        assert_eq!(blob_count, 3, "old blobs must be garbage collected");

        // Re-open from disk and check content.
        let m4 = read_manifest(&chest, &header, &key).unwrap();
        let ws2 = tmp.path().join("ws2");
        decrypt_tree(&chest, &header.id, &key, &m4, &ws2, no_progress()).unwrap();
        assert_eq!(fs::read(ws2.join("a.txt")).unwrap(), b"changed!");
        assert_eq!(fs::read(ws2.join("new.txt")).unwrap(), b"new");
        assert!(!ws2.join("sub/deep/c.md").exists());
        assert!(ws2.join("sub/deep").is_dir());

        // Password change keeps content readable.
        change_password(&chest, "s3cret", "n3w", None).unwrap();
        let h2 = read_header(&chest).unwrap();
        assert!(unlock_key(&h2, "s3cret").is_err());
        let k2 = unlock_key(&h2, "n3w").unwrap();
        assert_eq!(read_manifest(&chest, &h2, &k2).unwrap().file_count(), 3);
    }

    /// Creates a demo chest for manual testing:
    /// CHESTLOCK_DEMO=/path/Demo.chest cargo test make_demo -- --ignored
    #[test]
    #[ignore]
    fn make_demo() {
        let dest = PathBuf::from(std::env::var("CHESTLOCK_DEMO").expect("set CHESTLOCK_DEMO"));
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        fs::create_dir_all(src.join("Photos")).unwrap();
        fs::create_dir_all(src.join("Documents/Taxes")).unwrap();
        fs::write(src.join("Notes.md"), b"# Private notes\n\n- Renew passport\n- Rotate keys\n").unwrap();
        fs::write(src.join("Documents/Taxes/2026.txt"), b"tax data").unwrap();
        fs::write(src.join("Documents/contract.txt"), b"contract").unwrap();
        let png = include_bytes!("../icons/128x128.png");
        fs::write(src.join("Photos/icon.png"), png).unwrap();
        create_chest(&dest, "demo", Some("the usual".into()), Some(&src), no_progress()).unwrap();
    }

    #[test]
    fn rejects_traversal() {
        assert!(safe_rel("../etc").is_err());
        assert!(safe_rel("/etc").is_err());
        assert!(safe_rel("a/../../b").is_err());
        assert_eq!(safe_rel("a/b").unwrap(), PathBuf::from("a/b"));
    }
}
