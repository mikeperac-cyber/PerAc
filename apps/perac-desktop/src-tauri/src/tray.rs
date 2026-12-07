use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::commands;
use crate::state::AppState;
use crate::watcher::{self, HealthSnapshot};

/// Identifier of the PerAc system tray icon.
pub const TRAY_ID: &str = "perac-tray";

const MENU_OPEN_ID: &str = "open";
const MENU_SYNC_ID: &str = "sync";
const MENU_DOCTOR_ID: &str = "doctor";
const MENU_QUIT_ID: &str = "quit";

/// Builds and registers the PerAc system tray icon and quick-action menu.
pub fn setup(app: &tauri::App) -> Result<(), tauri::Error> {
    let menu = MenuBuilder::new(app)
        .text(MENU_OPEN_ID, "Open PerAc")
        .text(MENU_SYNC_ID, "Sync All Harnesses")
        .text(MENU_DOCTOR_ID, "Run Doctor")
        .separator()
        .text(MENU_QUIT_ID, "Quit")
        .build()?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("PerAc")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            MENU_OPEN_ID => show_main_window(app),
            MENU_SYNC_ID => trigger_sync(app.clone()),
            MENU_DOCTOR_ID => trigger_doctor(app.clone()),
            MENU_QUIT_ID => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

/// Updates the tray icon tooltip from a [`HealthSnapshot`].
pub fn update_status(app: &AppHandle, snapshot: &HealthSnapshot) {
    set_tooltip(
        app,
        format!("PerAc — {}: {}", snapshot.level, snapshot.summary),
    );
}

pub(crate) fn set_uninitialized_tooltip(app: &AppHandle) {
    set_tooltip(app, "PerAc — workspace not initialized".to_string());
}

fn set_tooltip(app: &AppHandle, tooltip: String) {
    if let Some(tray) = app.tray_by_id(TRAY_ID)
        && let Err(err) = tray.set_tooltip(Some(tooltip))
    {
        eprintln!("perac tray: failed to update tooltip: {err}");
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn trigger_sync(app: AppHandle) {
    let state = app.state::<AppState>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(err) = commands::sync_harnesses_core(&state, None, None, true) {
            eprintln!("perac tray: sync failed: {err}");
        }
        watcher::refresh_health(&app, &state);
    });
}

fn trigger_doctor(app: AppHandle) {
    let state = app.state::<AppState>().inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        watcher::refresh_health(&app, &state);
    });
}
