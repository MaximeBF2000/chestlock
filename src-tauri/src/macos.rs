//! Small macOS integrations: pasteboard file URLs, screen-lock detection.

use std::path::PathBuf;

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
pub fn screen_locked() -> bool {
    false
}
