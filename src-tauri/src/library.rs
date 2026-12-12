//! Persistent list of chests the user has opened or created.

use std::fs;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::chest;
use crate::error::Result;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryItem {
    pub id: String,
    pub path: String,
    pub added: i64,
    pub last_opened: i64,
}

pub struct Library {
    file: PathBuf,
    items: Mutex<Vec<LibraryItem>>,
}

pub fn chest_name(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Chest".into())
}

impl Library {
    pub fn load(file: PathBuf) -> Self {
        let items = fs::read(&file).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        Library { file, items: Mutex::new(items) }
    }

    fn save(&self, items: &[LibraryItem]) {
        if let Ok(data) = serde_json::to_vec_pretty(items) {
            let _ = chest::write_atomic(&self.file, &data);
        }
    }

    pub fn list(&self) -> Vec<LibraryItem> {
        let mut v = self.items.lock().clone();
        v.sort_by(|a, b| b.last_opened.cmp(&a.last_opened));
        v
    }

    pub fn get(&self, id: &str) -> Option<LibraryItem> {
        self.items.lock().iter().find(|i| i.id == id).cloned()
    }

    /// Adds or refreshes a chest. Returns the chest id.
    pub fn upsert(&self, path: &Path, touch: bool) -> Result<String> {
        // Normalise (drops trailing slashes from package paths).
        let norm: std::path::PathBuf = path.components().collect();
        let path = norm.as_path();
        let header = chest::read_header(path)?;
        let path_s = path.to_string_lossy().into_owned();
        let now = chest::now_unix();
        let mut items = self.items.lock();
        // The same chest may have been moved: match by id first.
        if let Some(it) = items.iter_mut().find(|i| i.id == header.id) {
            it.path = path_s;
            if touch {
                it.last_opened = now;
            }
        } else {
            items.retain(|i| i.path != path_s);
            items.push(LibraryItem { id: header.id.clone(), path: path_s, added: now, last_opened: if touch { now } else { 0 } });
        }
        self.save(&items);
        Ok(header.id)
    }

    pub fn set_path(&self, id: &str, path: &Path) {
        let norm: std::path::PathBuf = path.components().collect();
        let path = norm.as_path();
        let mut items = self.items.lock();
        if let Some(it) = items.iter_mut().find(|i| i.id == id) {
            it.path = path.to_string_lossy().into_owned();
        }
        self.save(&items);
    }

    pub fn remove(&self, id: &str) {
        let mut items = self.items.lock();
        items.retain(|i| i.id != id);
        self.save(&items);
    }
}
