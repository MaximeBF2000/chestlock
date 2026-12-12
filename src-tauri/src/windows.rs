//! Window creation helpers.

use std::sync::Arc;

use tauri::{AppHandle, LogicalPosition, Manager as _, TitleBarStyle, WebviewUrl, WebviewWindowBuilder};

use crate::error::Result;
use crate::library::chest_name;
use crate::session::Manager;

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let _ = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Chestlock")
        .inner_size(1000.0, 680.0)
        .min_inner_size(760.0, 520.0)
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(LogicalPosition::new(18.0, 24.0))
        .build();
}

pub fn open_chest(app: &AppHandle, id: &str) -> Result<()> {
    let label = format!("chest-{id}");
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    let mgr = app.state::<Arc<Manager>>().inner().clone();
    let path = mgr.chest_path(id)?;
    mgr.window_opened(id);
    let built = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title(chest_name(&path))
        .inner_size(1140.0, 740.0)
        .min_inner_size(760.0, 480.0)
        .title_bar_style(TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(LogicalPosition::new(18.0, 24.0))
        .build();
    if let Err(e) = built {
        mgr.window_closed(id);
        return Err(e.into());
    }
    Ok(())
}

pub fn chest_window_count(app: &AppHandle) -> usize {
    app.webview_windows().keys().filter(|l| l.starts_with("chest-")).count()
}
