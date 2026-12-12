//! File operations on an unlocked chest's workspace. All paths coming from
//! the UI are relative to the workspace root and validated.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use walkdir::WalkDir;

use crate::chest::{self, copy_tree, is_ignored_name, move_tree, safe_rel};
use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize)]
pub struct FileItem {
    pub name: String,
    pub path: String,
    pub abs: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub modified: i64,
    pub created: i64,
    pub ext: String,
    pub hidden: bool,
    pub child_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DirStats {
    pub size: u64,
    pub files: u64,
    pub folders: u64,
}

fn ms(t: std::io::Result<std::time::SystemTime>) -> i64 {
    t.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    Ok(root.join(safe_rel(rel)?))
}

fn rel_of(root: &Path, abs: &Path) -> String {
    abs.strip_prefix(root).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn item_for(root: &Path, abs: &Path) -> Result<FileItem> {
    let lmeta = abs.symlink_metadata()?;
    let is_symlink = lmeta.file_type().is_symlink();
    let meta = if is_symlink { fs::metadata(abs).unwrap_or(lmeta.clone()) } else { lmeta };
    let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let is_dir = meta.is_dir();
    let ext = if is_dir {
        String::new()
    } else {
        abs.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    };
    let child_count = if is_dir {
        fs::read_dir(abs).ok().map(|rd| {
            rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).count() as u32
        })
    } else {
        None
    };
    Ok(FileItem {
        hidden: name.starts_with('.'),
        name,
        path: rel_of(root, abs),
        abs: abs.to_string_lossy().into_owned(),
        is_dir,
        is_symlink,
        size: if is_dir { 0 } else { meta.len() },
        modified: ms(meta.modified()),
        created: ms(meta.created()),
        ext,
        child_count,
    })
}

pub fn list_dir(root: &Path, rel: &str, show_hidden: bool) -> Result<Vec<FileItem>> {
    let dir = resolve(root, rel)?;
    if !dir.is_dir() {
        return Err(Error::NotFound("This folder no longer exists".into()));
    }
    let mut out = Vec::new();
    for e in fs::read_dir(&dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if is_ignored_name(&name) || (!show_hidden && name.starts_with('.')) {
            continue;
        }
        if let Ok(item) = item_for(root, &e.path()) {
            out.push(item);
        }
    }
    Ok(out)
}

pub fn stat(root: &Path, rel: &str) -> Result<FileItem> {
    item_for(root, &resolve(root, rel)?)
}

pub fn dir_stats(root: &Path, rels: &[String]) -> Result<DirStats> {
    let mut s = DirStats::default();
    for rel in rels {
        let p = resolve(root, rel)?;
        for e in WalkDir::new(&p).follow_links(false).into_iter().flatten() {
            let ft = e.file_type();
            if ft.is_dir() {
                if e.depth() > 0 {
                    s.folders += 1;
                }
            } else if !is_ignored_name(&e.file_name().to_string_lossy()) {
                s.files += 1;
                s.size += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    Ok(s)
}

pub fn validate_name(name: &str) -> Result<()> {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." || n.contains('/') || n.contains('\0') {
        return Err(Error::Invalid("That name isn't valid".into()));
    }
    if n.len() > 255 {
        return Err(Error::Invalid("That name is too long".into()));
    }
    Ok(())
}

fn split_name(name: &str, is_dir: bool) -> (&str, &str) {
    if is_dir {
        return (name, "");
    }
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Finds a free name in `dir`, Finder-style: "name", "name 2", "name 3"… or
/// with a suffix: "name copy", "name copy 2"…
pub fn unique_name(dir: &Path, name: &str, is_dir: bool, suffix: Option<&str>) -> String {
    let (stem, ext) = split_name(name, is_dir);
    let exists = |n: &str| dir.join(n).symlink_metadata().is_ok();
    let base = match suffix {
        Some(s) => format!("{stem} {s}"),
        None => stem.to_string(),
    };
    let first = format!("{base}{ext}");
    if !exists(&first) {
        return first;
    }
    let mut i = 2u64;
    loop {
        let cand = format!("{base} {i}{ext}");
        if !exists(&cand) {
            return cand;
        }
        i += 1;
    }
}

pub fn create_folder(root: &Path, parent: &str, name: Option<&str>) -> Result<String> {
    let dir = resolve(root, parent)?;
    let name = name.unwrap_or("untitled folder");
    validate_name(name)?;
    let n = unique_name(&dir, name.trim(), true, None);
    let p = dir.join(&n);
    fs::create_dir(&p)?;
    Ok(rel_of(root, &p))
}

pub fn create_file(root: &Path, parent: &str, name: Option<&str>) -> Result<String> {
    let dir = resolve(root, parent)?;
    let name = name.unwrap_or("untitled.txt");
    validate_name(name)?;
    let n = unique_name(&dir, name.trim(), false, None);
    let p = dir.join(&n);
    fs::File::create(&p)?;
    Ok(rel_of(root, &p))
}

pub fn rename(root: &Path, rel: &str, new_name: &str) -> Result<String> {
    validate_name(new_name)?;
    let src = resolve(root, rel)?;
    if rel.is_empty() {
        return Err(Error::Invalid("Cannot rename the chest root here".into()));
    }
    let dst = src.parent().unwrap().join(new_name.trim());
    if dst == src {
        return Ok(rel.to_string());
    }
    // Allow case-only renames on case-insensitive volumes.
    let case_only = dst.to_string_lossy().to_lowercase() == src.to_string_lossy().to_lowercase();
    if dst.symlink_metadata().is_ok() && !case_only {
        return Err(Error::Invalid(format!("An item named “{}” already exists", new_name.trim())));
    }
    fs::rename(&src, &dst)?;
    Ok(rel_of(root, &dst))
}

pub fn delete(root: &Path, rels: &[String]) -> Result<()> {
    for rel in rels {
        if rel.is_empty() {
            continue;
        }
        let p = resolve(root, rel)?;
        let meta = match p.symlink_metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.is_dir() {
            fs::remove_dir_all(&p)?;
        } else {
            fs::remove_file(&p)?;
        }
    }
    Ok(())
}

fn is_inside(child: &Path, parent: &Path) -> bool {
    child.starts_with(parent)
}

/// Copies (or moves) absolute `sources` into `dest_dir`, auto-renaming on conflict.
pub fn transfer(sources: &[PathBuf], dest_dir: &Path, do_move: bool, copy_suffix: bool) -> Result<Vec<PathBuf>> {
    if !dest_dir.is_dir() {
        return Err(Error::NotFound("Destination folder not found".into()));
    }
    let mut out = Vec::new();
    for src in sources {
        let meta = src.symlink_metadata()?;
        let name = src.file_name().ok_or_else(|| Error::Invalid("invalid item".into()))?.to_string_lossy().into_owned();
        if meta.is_dir() && is_inside(dest_dir, src) {
            return Err(Error::Invalid(format!("Can't put “{name}” inside itself")));
        }
        let same_parent = src.parent() == Some(dest_dir);
        if do_move && same_parent {
            out.push(src.clone());
            continue;
        }
        let target_name = if same_parent && copy_suffix {
            unique_name(dest_dir, &name, meta.is_dir(), Some("copy"))
        } else {
            unique_name(dest_dir, &name, meta.is_dir(), None)
        };
        let dst = dest_dir.join(&target_name);
        if do_move {
            move_tree(src, &dst)?;
        } else {
            copy_tree(src, &dst)?;
        }
        out.push(dst);
    }
    Ok(out)
}

pub fn copy_items(root: &Path, rels: &[String], dest: &str) -> Result<Vec<String>> {
    let srcs = rels.iter().map(|r| resolve(root, r)).collect::<Result<Vec<_>>>()?;
    let res = transfer(&srcs, &resolve(root, dest)?, false, true)?;
    Ok(res.iter().map(|p| rel_of(root, p)).collect())
}

pub fn move_items(root: &Path, rels: &[String], dest: &str) -> Result<Vec<String>> {
    let srcs = rels.iter().filter(|r| !r.is_empty()).map(|r| resolve(root, r)).collect::<Result<Vec<_>>>()?;
    let res = transfer(&srcs, &resolve(root, dest)?, true, false)?;
    Ok(res.iter().map(|p| rel_of(root, p)).collect())
}

pub fn duplicate(root: &Path, rels: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for rel in rels {
        let src = resolve(root, rel)?;
        let parent = src.parent().unwrap().to_path_buf();
        out.extend(transfer(&[src], &parent, false, true)?.iter().map(|p| rel_of(root, p)));
    }
    Ok(out)
}

/// Brings outside files into the chest (copy by default).
pub fn import(root: &Path, abs: &[String], dest: &str, do_move: bool) -> Result<Vec<String>> {
    let srcs: Vec<PathBuf> = abs.iter().map(PathBuf::from).collect();
    for s in &srcs {
        if !s.is_absolute() {
            return Err(Error::Invalid("invalid source path".into()));
        }
        if chest::is_chest(s) {
            return Err(Error::Invalid("You can't put a chest inside another chest".into()));
        }
    }
    let res = transfer(&srcs, &resolve(root, dest)?, do_move, false)?;
    Ok(res.iter().map(|p| rel_of(root, p)).collect())
}

pub fn export(root: &Path, rels: &[String], dest_abs: &str) -> Result<Vec<String>> {
    let srcs = rels.iter().map(|r| resolve(root, r)).collect::<Result<Vec<_>>>()?;
    let res = transfer(&srcs, Path::new(dest_abs), false, false)?;
    Ok(res.iter().map(|p| p.to_string_lossy().into_owned()).collect())
}

pub fn search(root: &Path, base: &str, query: &str, show_hidden: bool, limit: usize) -> Result<Vec<FileItem>> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let start = resolve(root, base)?;
    let mut out = Vec::new();
    let mut it = WalkDir::new(&start).follow_links(false).min_depth(1).into_iter();
    while let Some(e) = it.next() {
        let Ok(e) = e else { continue };
        let name = e.file_name().to_string_lossy();
        if is_ignored_name(&name) || (!show_hidden && name.starts_with('.')) {
            if e.file_type().is_dir() {
                it.skip_current_dir();
            }
            continue;
        }
        if name.to_lowercase().contains(&q) {
            if let Ok(item) = item_for(root, e.path()) {
                out.push(item);
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    Ok(out)
}

#[derive(Serialize)]
pub struct TextPreview {
    pub text: String,
    pub truncated: bool,
    pub binary: bool,
}

pub fn read_text(root: &Path, rel: &str, max: usize) -> Result<TextPreview> {
    use std::io::Read;
    let p = resolve(root, rel)?;
    let mut f = fs::File::open(&p)?;
    let mut buf = vec![0u8; max + 1];
    let mut n = 0;
    while n < buf.len() {
        let k = f.read(&mut buf[n..])?;
        if k == 0 {
            break;
        }
        n += k;
    }
    let truncated = n > max;
    buf.truncate(n.min(max));
    let binary = buf.iter().take(8000).any(|&b| b == 0);
    Ok(TextPreview { text: if binary { String::new() } else { String::from_utf8_lossy(&buf).into_owned() }, truncated, binary })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn naming_and_transfer() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        fs::write(root.join("a.txt"), b"x").unwrap();
        assert_eq!(unique_name(root, "a.txt", false, None), "a 2.txt");
        assert_eq!(unique_name(root, "a.txt", false, Some("copy")), "a copy.txt");
        assert_eq!(unique_name(root, "b.txt", false, None), "b.txt");
        let d = duplicate(root, &["a.txt".into()]).unwrap();
        assert_eq!(d, vec!["a copy.txt"]);
        let d = duplicate(root, &["a.txt".into()]).unwrap();
        assert_eq!(d, vec!["a copy 2.txt"]);
        let f = create_folder(root, "", None).unwrap();
        assert_eq!(f, "untitled folder");
        let moved = move_items(root, &["a.txt".into()], &f).unwrap();
        assert_eq!(moved, vec!["untitled folder/a.txt"]);
        assert!(move_items(root, &[f.clone()], &f).is_err());
        let r = rename(root, &f, "Docs").unwrap();
        assert_eq!(r, "Docs");
        assert!(rename(root, "Docs", "../x").is_err());
        assert_eq!(search(root, "", "A.TXT", false, 10).unwrap().len(), 1);
        delete(root, &["Docs".into()]).unwrap();
        assert!(!root.join("Docs").exists());
    }
}
