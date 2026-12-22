use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State};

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
    let target_mon = if anchor_to_pill {
        app.get_webview_window("pill")
            .and_then(|pill| pill.current_monitor().ok().flatten())
            .or_else(|| app.primary_monitor().ok().flatten())
    } else {
        app.primary_monitor().ok().flatten()
    };

    // Ensure logical size matches design after RDP / DPI transitions (e.g. 1080p <-> 4K).
    let _ = pop.set_size(LogicalSize::new(380.0, 560.0));

    let Some(mon) = target_mon else {
        return;
    };
    let scale = mon.scale_factor();
    let wa = mon.work_area();
    let wa_left = wa.position.x;
    let wa_top = wa.position.y;
    let wa_right = wa_left + wa.size.width as i32;
    let wa_bottom = wa_top + wa.size.height as i32;

    let margin = (10.0 * scale).round() as i32;
    let gap = (8.0 * scale).round() as i32;
    let pop_w = (380.0 * scale).round() as i32;
    let pop_h = (560.0 * scale).round() as i32;

    let clamp_xy = |x: i32, y: i32| -> (i32, i32) {
        let max_x = (wa_right - pop_w - margin).max(wa_left);
        let max_y = (wa_bottom - pop_h - margin).max(wa_top);
        let cx = x.clamp((wa_left + margin).min(max_x), max_x);
        let cy = y.clamp((wa_top + margin).min(max_y), max_y);
        (cx, cy)
    };

    if anchor_to_pill {
        if let Some(pill) = app.get_webview_window("pill") {
            if pill.is_visible().unwrap_or(false) {
                if let (Ok(ppos), Ok(psize)) = (pill.outer_position(), pill.outer_size()) {
                    let x = ppos.x + (psize.width as i32) - pop_w;
                    let above_y = ppos.y - pop_h - gap;
                    let below_y = ppos.y + (psize.height as i32) + gap;
                    let y = if above_y >= wa_top + margin {
                        above_y
                    } else {
                        below_y
                    };
                    let (cx, cy) = clamp_xy(x, y);
                    let _ = pop.set_position(PhysicalPosition::new(cx, cy));
                    return;
                }
            }
        }
    }

    // Tray anchor: sit flush above the taskbar work area with a DPI-scaled margin.
    let (cx, cy) = clamp_xy(wa_right - pop_w - margin, wa_bottom - pop_h - margin);
    let _ = pop.set_position(PhysicalPosition::new(cx, cy));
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
