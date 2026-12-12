//! Small macOS integrations: pasteboard file URLs, screen-lock detection,
//! "Open With" application lookup.

use std::path::{Path, PathBuf};

/// An application that can open a given file, as Launch Services reports it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AppInfo {
    pub name: String,
    pub path: String,
    pub is_default: bool,
    /// PNG data URL of the app icon (64 px), when available.
    pub icon: Option<String>,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSArray, NSString, NSURL};

    fn pasteboard() -> Option<Retained<AnyObject>> {
        let cls = AnyClass::get(c"NSPasteboard")?;
        unsafe { msg_send![cls, generalPasteboard] }
    }

    pub fn write_files(paths: &[PathBuf]) -> bool {
        let Some(pb) = pasteboard() else { return false };
        let urls: Vec<Retained<NSURL>> = paths
            .iter()
            .filter_map(|p| p.to_str())
            .map(|s| NSURL::fileURLWithPath(&NSString::from_str(s)))
            .collect();
        if urls.is_empty() {
            return false;
        }
        let arr = NSArray::from_retained_slice(&urls);
        unsafe {
            let _: isize = msg_send![&*pb, clearContents];
            msg_send![&*pb, writeObjects: &*arr]
        }
    }

    pub fn write_text(text: &str) -> bool {
        let Some(pb) = pasteboard() else { return false };
        let s = NSString::from_str(text);
        let ty = NSString::from_str("public.utf8-plain-text");
        unsafe {
            let _: isize = msg_send![&*pb, clearContents];
            msg_send![&*pb, setString: &*s, forType: &*ty]
        }
    }

    pub fn read_files() -> Vec<PathBuf> {
        let mut out = Vec::new();
        let Some(pb) = pasteboard() else { return out };
        unsafe {
            let items: Option<Retained<AnyObject>> = msg_send![&*pb, pasteboardItems];
            let Some(items) = items else { return out };
            let count: usize = msg_send![&*items, count];
            let ty = NSString::from_str("public.file-url");
            for i in 0..count {
                let item: Retained<AnyObject> = msg_send![&*items, objectAtIndex: i];
                let s: Option<Retained<NSString>> = msg_send![&*item, stringForType: &*ty];
                let Some(s) = s else { continue };
                let Some(url) = NSURL::URLWithString(&s) else { continue };
                let resolved: Option<Retained<NSURL>> = msg_send![&*url, filePathURL];
                let url = resolved.unwrap_or(url);
                if let Some(p) = url.path() {
                    out.push(PathBuf::from(p.to_string()));
                }
            }
        }
        out
    }

    fn display_name(app: &Path) -> String {
        let fallback = || app.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(cls) = AnyClass::get(c"NSFileManager") else { return fallback() };
        let Some(s) = app.to_str() else { return fallback() };
        unsafe {
            let fm: Retained<AnyObject> = msg_send![cls, defaultManager];
            let name: Option<Retained<NSString>> = msg_send![&*fm, displayNameAtPath: &*NSString::from_str(s)];
            match name {
                Some(n) => {
                    let n = n.to_string();
                    n.strip_suffix(".app").map(str::to_string).unwrap_or(n)
                }
                None => fallback(),
            }
        }
    }

    /// 64 px PNG of the Finder icon of `path`, as a data URL. Cached per path.
    pub fn icon_data_url(path: &Path) -> Option<String> {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        use std::collections::HashMap;
        use std::sync::Mutex;
        static CACHE: Mutex<Option<HashMap<PathBuf, Option<String>>>> = Mutex::new(None);
        if let Some(hit) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(path) {
            return hit.clone();
        }
        let url = (|| unsafe {
            let ws: Retained<AnyObject> = msg_send![AnyClass::get(c"NSWorkspace")?, sharedWorkspace];
            let img: Option<Retained<AnyObject>> = msg_send![&*ws, iconForFile: &*NSString::from_str(path.to_str()?)];
            let img = img?;
            let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(64.0, 64.0));
            let none: Option<&AnyObject> = None;
            let cg: *const std::ffi::c_void = msg_send![&*img, CGImageForProposedRect: &mut rect, context: none, hints: none];
            if cg.is_null() {
                return None;
            }
            let alloc: objc2::rc::Allocated<AnyObject> = msg_send![AnyClass::get(c"NSBitmapImageRep")?, alloc];
            let rep: Option<Retained<AnyObject>> = msg_send![alloc, initWithCGImage: cg];
            let rep = rep?;
            let props: Retained<AnyObject> = msg_send![AnyClass::get(c"NSDictionary")?, dictionary];
            // NSBitmapImageFileTypePNG = 4
            let data: Option<Retained<AnyObject>> = msg_send![&*rep, representationUsingType: 4usize, properties: &*props];
            let data = data?;
            let len: usize = msg_send![&*data, length];
            let bytes: *const u8 = msg_send![&*data, bytes];
            if bytes.is_null() || len == 0 {
                return None;
            }
            let png = std::slice::from_raw_parts(bytes, len);
            Some(format!("data:image/png;base64,{}", crate::crypto::b64(png)))
        })();
        CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(path.to_path_buf(), url.clone());
        url
    }

    /// Applications that can open `path`: the default one first, then the
    /// others alphabetically, one entry per app name.
    pub fn apps_for(path: &Path) -> Vec<AppInfo> {
        use core_foundation::array::{CFArray, CFArrayRef};
        use core_foundation::base::TCFType;
        use core_foundation::error::CFErrorRef;
        use core_foundation::url::{CFURL, CFURLRef};
        #[link(name = "CoreServices", kind = "framework")]
        extern "C" {
            fn LSCopyApplicationURLsForURL(url: CFURLRef, roles: u32) -> CFArrayRef;
            fn LSCopyDefaultApplicationURLForURL(url: CFURLRef, roles: u32, err: *mut CFErrorRef) -> CFURLRef;
        }
        const ROLES_ALL: u32 = 0xFFFF_FFFF;
        let Some(url) = CFURL::from_path(path, path.is_dir()) else { return vec![] };
        let default = unsafe {
            let u = LSCopyDefaultApplicationURLForURL(url.as_concrete_TypeRef(), ROLES_ALL, std::ptr::null_mut());
            (!u.is_null()).then(|| CFURL::wrap_under_create_rule(u)).and_then(|u| u.to_path())
        };
        let mut apps: Vec<PathBuf> = unsafe {
            let a = LSCopyApplicationURLsForURL(url.as_concrete_TypeRef(), ROLES_ALL);
            if a.is_null() {
                vec![]
            } else {
                CFArray::<CFURL>::wrap_under_create_rule(a).iter().filter_map(|u| u.to_path()).collect()
            }
        };
        if let Some(d) = &default {
            if !apps.contains(d) {
                apps.push(d.clone());
            }
        }
        // Prefer installed copies over build products or app-internal helpers.
        let rank = |p: &Path| {
            let s = p.to_string_lossy();
            if s.starts_with("/Applications/") || s.starts_with("/System/Applications/") { 0 }
            else if s.contains("/Applications/") { 1 }
            else { 2 }
        };
        let mut best: std::collections::HashMap<String, PathBuf> = std::collections::HashMap::new();
        for p in apps {
            if p.extension().map(|e| e != "app").unwrap_or(true) || p.to_string_lossy().contains(".app/") {
                continue; // nested helpers
            }
            // Skip stray copies (build products, apps bundled in node_modules…).
            let s = p.to_string_lossy();
            if rank(&p) == 2 && !s.starts_with("/System/") && default.as_ref() != Some(&p) {
                continue;
            }
            let name = display_name(&p);
            let keep = match best.get(&name) {
                Some(cur) => Some(cur) == default.as_ref() || (rank(cur) <= rank(&p) && default.as_ref() != Some(&p)),
                None => false,
            };
            if !keep {
                best.insert(name, p);
            }
        }
        let mut out: Vec<AppInfo> = best
            .into_iter()
            .map(|(name, p)| AppInfo {
                is_default: Some(&p) == default.as_ref(),
                icon: icon_data_url(&p),
                path: p.to_string_lossy().into_owned(),
                name,
            })
            .collect();
        out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        out
    }

    pub fn screen_locked() -> bool {
        use core_foundation::base::{CFType, TCFType};
        use core_foundation::boolean::CFBoolean;
        use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
        use core_foundation::string::CFString;
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
        }
        unsafe {
            let d = CGSessionCopyCurrentDictionary();
            if d.is_null() {
                return false;
            }
            let dict: CFDictionary<CFString, CFType> = CFDictionary::wrap_under_create_rule(d);
            let key = CFString::from_static_string("CGSSessionScreenIsLocked");
            dict.find(&key).and_then(|v| v.downcast::<CFBoolean>()).map(bool::from).unwrap_or(false)
        }
    }
}

#[cfg(target_os = "macos")]
pub use imp::*;

#[cfg(not(target_os = "macos"))]
pub fn write_files(_: &[PathBuf]) -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
pub fn write_text(_: &str) -> bool {
    false
}
#[cfg(not(target_os = "macos"))]
pub fn read_files() -> Vec<PathBuf> {
    vec![]
}
#[cfg(not(target_os = "macos"))]
pub fn apps_for(_: &Path) -> Vec<AppInfo> {
    vec![]
}
#[cfg(not(target_os = "macos"))]
pub fn icon_data_url(_: &Path) -> Option<String> {
    None
}
#[cfg(not(target_os = "macos"))]
pub fn screen_locked() -> bool {
    false
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn lists_apps_with_icons() {
        let dir = tempfile::tempdir().unwrap();
        let md = dir.path().join("notes.md");
        std::fs::write(&md, "# hi").unwrap();
        for p in [md.as_path(), dir.path()] {
            let apps = apps_for(p);
            for a in &apps {
                println!("{} {:<28} {} icon={}", if a.is_default { "*" } else { " " }, a.name, a.path, a.icon.as_ref().map(|i| i.len()).unwrap_or(0));
            }
            println!("--");
        }
        let apps = apps_for(&md);
        assert!(!apps.is_empty());
        assert!(apps.iter().any(|a| a.icon.as_deref().is_some_and(|i| i.starts_with("data:image/png;base64,"))));
    }
}
