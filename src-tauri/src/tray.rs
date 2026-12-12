//! Menu-bar (tray) icon listing unlocked chests.

use std::sync::Arc;

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager as _, Wry};

use crate::session::Manager;

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    let mgr = app.try_state::<Arc<Manager>>().map(|s| s.inner().clone());
    let mut unlocked = vec![];
    if let Some(m) = &mgr {
        for id in m.unlocked_ids() {
            if let Ok(s) = m.status(&id) {
                unlocked.push(s);
            }
        }
    }
    unlocked.sort_by(|a, b| a.name.cmp(&b.name));
    if unlocked.is_empty() {
        menu.append(&MenuItem::with_id(app, "noop", "All chests are locked", false, None::<&str>)?)?;
    } else {
        menu.append(&MenuItem::with_id(app, "noop", "Unlocked chests", false, None::<&str>)?)?;
        for s in &unlocked {
            let sub = Submenu::with_items(
                app,
                format!("🔓  {}", s.name),
                true,
                &[
                    &MenuItem::with_id(app, format!("tray-open:{}", s.id), "Open", true, None::<&str>)?,
                    &MenuItem::with_id(app, format!("tray-lock:{}", s.id), "Lock Now", true, None::<&str>)?,
                ],
            )?;
            menu.append(&sub)?;
        }
        menu.append(&PredefinedMenuItem::separator(app)?)?;
        menu.append(&MenuItem::with_id(app, "lock_all", "Lock All Chests", true, None::<&str>)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "library", "Open Chestlock", true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit Chestlock", true, None::<&str>)?)?;
    Ok(menu)
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .icon_as_template(true)
        .tooltip("Chestlock")
        .menu(&build_menu(app)?)
        .show_menu_on_left_click(true)
        .on_menu_event(|app, ev| crate::handle_menu(app, ev.id().as_ref()))
        .build(app)?;
    Ok(())
}

pub fn refresh(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = h.tray_by_id("main") {
            if let Ok(m) = build_menu(&h) {
                let _ = tray.set_menu(Some(m));
            }
            let n = h.try_state::<Arc<Manager>>().map(|m| m.unlocked_ids().len()).unwrap_or(0);
            let _ = tray.set_title(if n > 0 { Some(n.to_string()) } else { None });
            let _ = tray.set_tooltip(Some(if n > 0 { format!("Chestlock — {n} unlocked") } else { "Chestlock".into() }));
        }
    });
}
