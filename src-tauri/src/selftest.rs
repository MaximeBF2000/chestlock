//! Headless end-to-end test of the real session manager, run inside the app
//! process with `CHESTLOCK_SELFTEST=1` (debug builds only). Creates no windows.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager as _};

use crate::chest::{self, ChestSettings, CloseBehavior};
use crate::fsops;
use crate::session::{Manager, State};

fn check(cond: bool, what: &str) -> Result<(), String> {
    if cond {
        println!("  ✓ {what}");
        Ok(())
    } else {
        Err(format!("FAILED: {what}"))
    }
}

fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

pub fn run(app: &AppHandle) {
    let mgr = app.state::<Arc<Manager>>().inner().clone();
    let result = steps(&mgr);
    match result {
        Ok(()) => {
            println!("SELFTEST PASSED");
            app.exit(0);
        }
        Err(e) => {
            println!("{e}");
            println!("SELFTEST FAILED");
            app.exit(1);
        }
    }
}

fn steps(mgr: &Arc<Manager>) -> Result<(), String> {
    let base = std::env::temp_dir().join(format!("chestlock-selftest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let src = base.join("Secret Stuff");
    fs::create_dir_all(src.join("docs/deep")).map_err(|e| e.to_string())?;
    fs::write(src.join("hello.txt"), b"hello").unwrap();
    fs::write(src.join("docs/report.md"), b"# report").unwrap();
    fs::write(src.join("docs/deep/big.bin"), vec![42u8; 5 * 1024 * 1024]).unwrap();

    println!("1. create chest from folder");
    let dest = base.join("Secret Stuff.chest");
    let header = chest::create_chest(&dest, "pw-123", Some("hint".into()), Some(&src), chest::no_progress()).map_err(|e| e.to_string())?;
    let id = mgr.library.upsert(&dest, true).map_err(|e| e.to_string())?;
    check(id == header.id, "library registers chest")?;
    check(!fs::read(dest.join("manifest.bin")).unwrap().windows(9).any(|w| w == b"hello.txt"), "file names are not visible in manifest")?;

    println!("2. wrong password is rejected");
    check(matches!(mgr.unlock(&id, "nope"), Err(crate::error::Error::WrongPassword)), "wrong password error")?;
    check(mgr.status(&id).unwrap().state == State::Locked, "still locked")?;
    check(matches!(mgr.unlock(&id, "pw-123"), Err(crate::error::Error::CoolDown(_))), "cooldown refuses even the right password")?;
    std::thread::sleep(crate::session::WRONG_PASSWORD_COOLDOWN + Duration::from_millis(200));

    println!("3. unlock (window open)");
    mgr.window_opened(&id);
    let st = mgr.unlock(&id, "pw-123").map_err(|e| e.to_string())?;
    check(st.state == State::Unlocked, "state unlocked")?;
    let ws = mgr.workspace(&id).map_err(|e| e.to_string())?;
    check(fs::read(ws.join("hello.txt")).unwrap() == b"hello", "workspace has decrypted content")?;
    check(ws.starts_with(&mgr.root), "workspace lives in private root")?;

    println!("4. edits through explorer ops + checkpoint");
    fsops::create_folder(&ws, "", Some("New Folder")).map_err(|e| e.to_string())?;
    fs::write(ws.join("New Folder/note.txt"), b"added while unlocked").unwrap();
    fsops::rename(&ws, "hello.txt", "hi.txt").map_err(|e| e.to_string())?;
    fsops::delete(&ws, &["docs/report.md".into()]).map_err(|e| e.to_string())?;
    mgr.checkpoint(&id).map_err(|e| e.to_string())?;
    let key = chest::unlock_key(&header, "pw-123").unwrap();
    let m = chest::read_manifest(&dest, &header, &key).unwrap();
    check(m.entries.iter().any(|e| e.path == "New Folder/note.txt"), "checkpoint wrote new file to chest")?;
    check(!m.entries.iter().any(|e| e.path == "docs/report.md"), "checkpoint removed deleted file")?;

    println!("5. settings persist encrypted");
    let mut s = ChestSettings::default();
    s.auto_lock_secs = Some(3);
    s.close_behavior = CloseBehavior::Delay(2);
    mgr.update_settings(&id, s.clone()).map_err(|e| e.to_string())?;
    check(chest::read_manifest(&dest, &header, &key).unwrap().settings == s, "settings stored in manifest")?;

    println!("6. auto-lock after max duration (3s)");
    mgr.restart_timer(&id).map_err(|e| e.to_string())?;
    let locked = wait_until(Duration::from_secs(10), || mgr.status(&id).map(|s| s.state == State::Locked).unwrap_or(false));
    check(locked, "ticker locked chest after timeout")?;
    check(!ws.exists(), "plaintext workspace deleted on lock")?;

    println!("7. re-unlock shows edits; grace period after closing (2s)");
    mgr.unlock(&id, "pw-123").map_err(|e| e.to_string())?;
    let ws = mgr.workspace(&id).map_err(|e| e.to_string())?;
    check(fs::read(ws.join("New Folder/note.txt")).unwrap() == b"added while unlocked", "edit survived lock/unlock")?;
    check(ws.join("hi.txt").exists() && !ws.join("hello.txt").exists(), "rename survived")?;
    check(fs::metadata(ws.join("docs/deep/big.bin")).unwrap().len() == 5 * 1024 * 1024, "big file intact")?;
    let mut s2 = s.clone();
    s2.auto_lock_secs = None;
    mgr.update_settings(&id, s2).map_err(|e| e.to_string())?;
    mgr.window_closed(&id);
    std::thread::sleep(Duration::from_millis(800));
    check(mgr.status(&id).unwrap().state == State::Unlocked, "still unlocked during grace period")?;
    check(mgr.status(&id).unwrap().grace_lock_at.is_some(), "status reports grace deadline")?;
    let locked = wait_until(Duration::from_secs(8), || mgr.status(&id).map(|s| s.state == State::Locked).unwrap_or(false));
    check(locked, "locked after grace period")?;

    println!("8. immediate lock on window close");
    mgr.window_opened(&id);
    mgr.unlock(&id, "pw-123").map_err(|e| e.to_string())?;
    let mut s3 = ChestSettings::default();
    s3.close_behavior = CloseBehavior::Immediate;
    mgr.update_settings(&id, s3).map_err(|e| e.to_string())?;
    mgr.window_closed(&id);
    let locked = wait_until(Duration::from_secs(8), || mgr.status(&id).map(|s| s.state == State::Locked).unwrap_or(false));
    check(locked, "locked right after window closed")?;

    println!("9. crash recovery");
    mgr.window_opened(&id);
    mgr.unlock(&id, "pw-123").map_err(|e| e.to_string())?;
    let ws = mgr.workspace(&id).map_err(|e| e.to_string())?;
    fs::write(ws.join("unsaved.txt"), b"written just before a crash").unwrap();
    // Simulate a crash: copy the workspace aside, lock (which deletes it), then put it back.
    let saved = base.join("ws-copy");
    chest::copy_tree(&ws, &saved).unwrap();
    mgr.lock(&id, "test").map_err(|e| e.to_string())?;
    fs::create_dir_all(ws.parent().unwrap()).unwrap();
    fs::write(saved.join("after-crash.txt"), b"only in stale copy").unwrap();
    chest::move_tree(&saved, &ws).unwrap();
    check(mgr.status(&id).unwrap().needs_recovery, "stale workspace detected")?;
    let st = mgr.unlock(&id, "pw-123").map_err(|e| e.to_string())?;
    check(st.recovered, "unlock resumes stale workspace")?;
    mgr.lock(&id, "test").map_err(|e| e.to_string())?;
    let m = chest::read_manifest(&dest, &header, &key).unwrap();
    check(m.entries.iter().any(|e| e.path == "after-crash.txt"), "recovered changes encrypted into chest")?;

    println!("10. change password + remove protection");
    mgr.change_password(&id, "pw-123", "new-pw", None).map_err(|e| e.to_string())?;
    check(matches!(mgr.unlock(&id, "pw-123"), Err(crate::error::Error::WrongPassword)), "old password rejected")?;
    std::thread::sleep(crate::session::WRONG_PASSWORD_COOLDOWN + Duration::from_millis(200));
    mgr.unlock(&id, "new-pw").map_err(|e| e.to_string())?;
    let out = mgr.remove_protection(&id).map_err(|e| e.to_string())?;
    check(!dest.exists(), "chest deleted")?;
    check(fs::read(out.join("hi.txt")).unwrap() == b"hello", "folder restored as plain files")?;
    check(Path::new(&out).file_name().unwrap() == "Secret Stuff 2" || Path::new(&out).file_name().unwrap() == "Secret Stuff", "restored next to chest")?;
    check(mgr.library.get(&id).is_none(), "removed from library")?;

    let _ = fs::remove_dir_all(&base);
    Ok(())
}
