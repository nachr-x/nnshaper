use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State};

use crate::icon_extract;
use crate::pipe_client::{self, SnapshotPayload};
use crate::system::{self, ResolvedExe, UiSettings};

pub struct AppState {
    pub latest_payload: Arc<Mutex<SnapshotPayload>>,
    pub settings: Arc<Mutex<UiSettings>>,
    pub popover_pinned: Arc<Mutex<bool>>,
    pub last_popover_open: Arc<Mutex<Option<Instant>>>,
}

#[derive(Serialize)]
pub struct InitialState {
    pub payload: SnapshotPayload,
    pub settings: UiSettings,
    pub popover_pinned: bool,
}

#[tauri::command]
pub fn get_initial_state(state: State<'_, AppState>) -> InitialState {
    let payload = state.latest_payload.lock().unwrap().clone();
    let settings = state.settings.lock().unwrap().clone();
    let popover_pinned = *state.popover_pinned.lock().unwrap();
    InitialState {
        payload,
        settings,
        popover_pinned,
    }
}

#[tauri::command]
pub fn set_rule(
    app_id: String,
    download_limit_bps: Option<u64>,
    upload_limit_bps: Option<u64>,
    blocked: bool,
) -> Result<(), String> {
    pipe_client::set_rule(app_id, download_limit_bps, upload_limit_bps, blocked)
}

#[tauri::command]
pub fn reset_all() -> Result<(), String> {
    pipe_client::reset_all()
}

#[tauri::command]
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    pipe_client::set_enabled(enabled)
}

#[tauri::command]
pub fn get_app_icon(path: String) -> Option<String> {
    icon_extract::get_app_icon_data_url(&path)
}

#[tauri::command]
pub fn resolve_exe_paths(paths: Vec<String>) -> Vec<ResolvedExe> {
    system::resolve_exe_paths(&paths)
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> UiSettings {
    state.settings.lock().unwrap().clone()
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: UiSettings,
) -> Result<UiSettings, String> {
    let mut current = state.settings.lock().unwrap();
    if current.launch_at_login != settings.launch_at_login {
        system::set_launch_at_login(settings.launch_at_login)?;
    }
    let show_pill_changed = current.show_pill != settings.show_pill;
    let mut updated = settings;
    updated.pill_x = current.pill_x;
    updated.pill_y = current.pill_y;
    system::save_settings(&updated);
    *current = updated.clone();
    drop(current);

    if show_pill_changed {
        if let Some(pill) = app.get_webview_window("pill") {
            if updated.show_pill {
                let _ = pill.show();
            } else {
                let _ = pill.hide();
            }
        }
    }
    let _ = app.emit("nnshaper:settings", &updated);
    Ok(updated)
}

#[tauri::command]
pub fn set_popover_pinned(
    app: AppHandle,
    state: State<'_, AppState>,
    pinned: bool,
) {
    *state.popover_pinned.lock().unwrap() = pinned;
    let _ = app.emit("nnshaper:pinned", pinned);
}

#[tauri::command]
pub fn toggle_popover_near_pill(app: AppHandle, state: State<'_, AppState>) {
    toggle_popover_window(&app, &state, true);
}

#[tauri::command]
pub fn toggle_popover_from_tray(app: AppHandle, state: State<'_, AppState>) {
    toggle_popover_window(&app, &state, false);
}

pub fn toggle_popover_window(app: &AppHandle, state: &AppState, anchor_to_pill: bool) {
    let Some(pop) = app.get_webview_window("popover") else {
        return;
    };
    if pop.is_visible().unwrap_or(false) {
        let _ = pop.hide();
        return;
    }

    position_popover(&pop, app, anchor_to_pill);
    *state.last_popover_open.lock().unwrap() = Some(Instant::now());
    let _ = pop.show();
    let _ = pop.set_focus();
}

pub fn position_popover(
    pop: &tauri::WebviewWindow,
    app: &AppHandle,
    anchor_to_pill: bool,
) {
    let pop_size = pop.outer_size().unwrap_or(tauri::PhysicalSize::new(380, 560));
    let margin = 10i32;

    if anchor_to_pill {
        if let Some(pill) = app.get_webview_window("pill") {
            if pill.is_visible().unwrap_or(false) {
                if let (Ok(ppos), Ok(psize)) = (pill.outer_position(), pill.outer_size()) {
                    let monitor = pill
                        .current_monitor()
                        .ok()
                        .flatten()
                        .or_else(|| app.primary_monitor().ok().flatten());
                    if let Some(mon) = monitor {
                        let mpos = mon.position();
                        let msize = mon.size();
                        let mut x = ppos.x + (psize.width as i32) - (pop_size.width as i32);
                        let min_x = mpos.x + margin;
                        let max_x = mpos.x + msize.width as i32 - pop_size.width as i32 - margin;
                        if max_x >= min_x {
                            x = x.clamp(min_x, max_x);
                        }
                        let above_y = ppos.y - pop_size.height as i32 - 8;
                        let below_y = ppos.y + psize.height as i32 + 8;
                        let y = if above_y >= mpos.y + margin {
                            above_y
                        } else {
                            below_y.min(mpos.y + msize.height as i32 - pop_size.height as i32 - 48)
                        };
                        let _ = pop.set_position(PhysicalPosition::new(x, y));
                        return;
                    }
                }
            }
        }
    }

    if let Ok(Some(mon)) = app.primary_monitor() {
        let mpos = mon.position();
        let msize = mon.size();
        let x = mpos.x + msize.width as i32 - pop_size.width as i32 - 16;
        let y = mpos.y + msize.height as i32 - pop_size.height as i32 - 58;
        let _ = pop.set_position(PhysicalPosition::new(x.max(mpos.x), y.max(mpos.y)));
    }
}

#[tauri::command]
pub fn open_settings_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[tauri::command]
pub fn install_daemon() -> Result<(), String> {
    system::run_daemon_admin_action("--install-service")
}

#[tauri::command]
pub fn uninstall_daemon() -> Result<(), String> {
    system::run_daemon_admin_action("--uninstall-service")
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn hide_pill(app: AppHandle, state: State<'_, AppState>) {
    let mut updated = state.settings.lock().unwrap().clone();
    updated.show_pill = false;
    system::save_settings(&updated);
    *state.settings.lock().unwrap() = updated.clone();
    if let Some(pill) = app.get_webview_window("pill") {
        let _ = pill.hide();
    }
    let _ = app.emit("nnshaper:settings", &updated);
}
