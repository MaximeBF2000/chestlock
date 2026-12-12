#[doc(hidden)]
pub mod chest; // public for examples/perf.rs
mod commands;
#[doc(hidden)]
pub mod crypto;
#[doc(hidden)]
pub mod error;
mod fsops;
mod library;
mod macos;
mod session;
#[cfg(debug_assertions)]
mod selftest;
mod tray;
mod windows;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager as _, RunEvent, WindowEvent, Wry};

use library::Library;
use session::Manager;

fn build_app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, label: &str, accel: Option<&str>| MenuItem::with_id(app, id, label, true, accel);
    let about = AboutMetadata {
        name: Some("Chestlock".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        comments: Some("Encrypted folders for macOS".into()),
        ..Default::default()
    };
    let app_menu = Submenu::with_items(
        app,
        "Chestlock",
        true,
        &[
            &PredefinedMenuItem::about(app, Some("About Chestlock"), Some(about))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::services(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::hide(app, None)?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit", "Quit Chestlock", Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    let file = Submenu::with_items(
        app,
        "File",
        true,
        &[
            &item("new_chest", "New Chest…", Some("CmdOrCtrl+N"))?,
            &item("protect", "Protect a Folder…", Some("CmdOrCtrl+Shift+P"))?,
            &item("open_chest", "Open Chest…", Some("CmdOrCtrl+Shift+O"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("new_folder", "New Folder", Some("CmdOrCtrl+Shift+N"))?,
            &item("import", "Add Files…", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("lock", "Lock Chest", Some("CmdOrCtrl+L"))?,
            &item("lock_all", "Lock All Chests", Some("CmdOrCtrl+Shift+L"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &item("view_grid", "as Icons", Some("CmdOrCtrl+1"))?,
            &item("view_list", "as List", Some("CmdOrCtrl+2"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("toggle_inspector", "Show/Hide Inspector", Some("CmdOrCtrl+Alt+I"))?,
            &item("toggle_sidebar", "Show/Hide Sidebar", Some("CmdOrCtrl+Alt+S"))?,
            &item("toggle_hidden", "Show/Hide Hidden Files", Some("CmdOrCtrl+Shift+."))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("library", "Chestlock Library", Some("CmdOrCtrl+0"))?,
        ],
    )?;
    Menu::with_items(app, &[&app_menu, &file, &edit, &view, &window])
}

pub fn quit(app: &AppHandle) {
    let mgr = app.state::<Arc<Manager>>().inner().clone();
    if mgr.quitting.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if !mgr.unlocked_ids().is_empty() {
            let _ = app.emit("app-quitting", ());
            mgr.lock_all("quit");
        }
        app.exit(0);
    });
}

fn focused_window_label(app: &AppHandle) -> Option<String> {
    app.webview_windows()
        .into_iter()
        .find(|(_, w)| w.is_focused().unwrap_or(false))
        .map(|(l, _)| l)
}

pub fn handle_menu(app: &AppHandle, id: &str) {
    let mgr = app.state::<Arc<Manager>>().inner().clone();
    match id {
        "quit" => quit(app),
        "library" => windows::show_main(app),
        "lock_all" => {
            std::thread::spawn(move || mgr.lock_all("manual"));
        }
        "new_chest" | "protect" | "open_chest" => {
            windows::show_main(app);
            let app = app.clone();
            let id = id.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(250));
                let _ = app.emit_to("main", "menu", id);
            });
        }
        _ if id.starts_with("tray-open:") => {
            let _ = windows::open_chest(app, &id["tray-open:".len()..]);
        }
        _ if id.starts_with("tray-lock:") => mgr.lock_async(&id["tray-lock:".len()..], "manual"),
        _ => {
            if let Some(label) = focused_window_label(app) {
                let _ = app.emit_to(label.as_str(), "menu", id.to_string());
            }
        }
    }
}

/// Documents opened before setup finished (cold launch from Finder).
static PENDING_OPEN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

fn handle_opened_paths(app: &AppHandle, paths: Vec<PathBuf>) {
    let Some(mgr) = app.try_state::<Arc<Manager>>().map(|s| s.inner().clone()) else {
        PENDING_OPEN.lock().unwrap().extend(paths);
        return;
    };
    for p in paths {
        if chest::is_chest(&p) {
            match mgr.library.upsert(&p, true) {
                Ok(id) => {
                    let _ = windows::open_chest(app, &id);
                    let _ = app.emit("library-changed", ());
                }
                Err(e) => {
                    windows::show_main(app);
                    let _ = app.emit("toast", e.to_string());
                }
            }
        } else if p.is_dir() {
            windows::show_main(app);
            let app = app.clone();
            let s = p.to_string_lossy().into_owned();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                let _ = app.emit_to("main", "protect-request", s);
            });
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .menu(|app| build_app_menu(app))
        .on_menu_event(|app, ev| handle_menu(app, ev.id().as_ref()))
        .setup(|app| {
            let handle = app.handle().clone();
            #[allow(unused_mut)]
            let mut data_dir = app.path().app_data_dir()?;
            #[cfg(debug_assertions)]
            if std::env::var("CHESTLOCK_SELFTEST").is_ok() {
                data_dir = std::env::temp_dir().join(format!("chestlock-selftest-data-{}", std::process::id()));
            }
            std::fs::create_dir_all(&data_dir)?;
            let library = Arc::new(Library::load(data_dir.join("library.json")));
            let root = data_dir.join("Unlocked.noindex");
            let mgr = Manager::new(handle.clone(), root.clone(), library);
            let _ = app.asset_protocol_scope().allow_directory(&root, true);
            app.manage(mgr.clone());
            mgr.run_ticker();

            #[cfg(debug_assertions)]
            if std::env::var("CHESTLOCK_SELFTEST").is_ok() {
                #[cfg(target_os = "macos")]
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                let h = handle.clone();
                std::thread::spawn(move || selftest::run(&h));
                return Ok(());
            }

            tray::create(&handle)?;

            let pending: Vec<PathBuf> = std::mem::take(&mut *PENDING_OPEN.lock().unwrap());
            if !pending.is_empty() {
                let h = handle.clone();
                let _ = handle.run_on_main_thread(move || handle_opened_paths(&h, pending));
            }

            // Show the library unless we were launched to open a chest.
            let h = handle.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                if windows::chest_window_count(&h) == 0 {
                    let h2 = h.clone();
                    let _ = h.run_on_main_thread(move || windows::show_main(&h2));
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                let label = window.label().to_string();
                if let Some(id) = label.strip_prefix("chest-") {
                    let mgr = window.app_handle().state::<Arc<Manager>>().inner().clone();
                    mgr.window_closed(id);
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::library_list,
            commands::library_add,
            commands::library_remove,
            commands::locate_chest,
            commands::open_chest_window,
            commands::open_chest_path,
            commands::show_library,
            commands::reveal_chest,
            commands::inspect_folder,
            commands::create_chest,
            commands::trash_paths,
            commands::chest_status,
            commands::unlock_chest,
            commands::lock_chest,
            commands::lock_all,
            commands::sync_chest,
            commands::update_settings,
            commands::restart_timer,
            commands::change_password,
            commands::remove_protection,
            commands::list_dir,
            commands::stat_item,
            commands::dir_stats,
            commands::create_folder,
            commands::create_file,
            commands::rename_item,
            commands::delete_items,
            commands::copy_items,
            commands::move_items,
            commands::duplicate_items,
            commands::import_paths,
            commands::export_items,
            commands::search_items,
            commands::read_text,
            commands::open_item,
            commands::reveal_item,
            commands::quicklook,
            commands::clipboard_copy,
            commands::clipboard_files,
            commands::clipboard_text,
            commands::apps_for_item,
            commands::app_info,
            commands::open_with,
            commands::clipboard_paste,
            commands::drag_icon_path,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Chestlock");

    app.run(|app, event| match event {
        RunEvent::Opened { urls } => {
            let paths = urls.into_iter().filter_map(|u| u.to_file_path().ok()).collect();
            handle_opened_paths(app, paths);
        }
        RunEvent::Reopen { has_visible_windows, .. } => {
            if !has_visible_windows {
                windows::show_main(app);
            }
        }
        RunEvent::ExitRequested { code, api, .. } => {
            // Closing the last window keeps Chestlock running in the menu bar
            // so unlock timers keep working.
            if code.is_none() {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            // Last chance (e.g. quit from the Dock or logout): lock everything.
            if let Some(mgr) = app.try_state::<Arc<Manager>>() {
                mgr.quitting.store(true, Ordering::SeqCst);
                mgr.lock_all("quit");
            }
        }
        _ => {}
    });
}
