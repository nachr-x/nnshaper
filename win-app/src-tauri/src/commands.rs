use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State};

use crate::icon_extract;
use crate::pipe_client::{self, SnapshotPayload, StatsRange, TrafficStatsResponse};
use crate::system::{self, ResolvedExe, UiSettings};

pub struct AppState {
    pub latest_payload: Arc<Mutex<SnapshotPayload>>,
    pub settings: Arc<Mutex<UiSettings>>,
    pub popover_pinned: Arc<Mutex<bool>>,
    pub last_popover_open: Arc<Mutex<Option<Instant>>>,
    pub pill_drag_offset: Arc<Mutex<Option<(i32, i32)>>>,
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

fn emit_fresh_snapshot(app: &AppHandle, state: &AppState) {
    if let Ok(snap) = pipe_client::get_snapshot() {
        let payload = SnapshotPayload {
            daemon_connected: true,
            snapshot: snap,
        };
        if let Ok(mut slot) = state.latest_payload.lock() {
            *slot = payload.clone();
        }
        let _ = app.emit("nnshaper:snapshot", &payload);
    }
}

#[tauri::command]
pub fn set_rule(
    app: AppHandle,
    state: State<'_, AppState>,
    app_id: String,
    download_limit_bps: Option<u64>,
    upload_limit_bps: Option<u64>,
    blocked: bool,
) -> Result<(), String> {
    pipe_client::set_rule(app_id, download_limit_bps, upload_limit_bps, blocked)?;
    emit_fresh_snapshot(&app, &state);
    Ok(())
}

#[tauri::command]
pub fn set_global_rule(
    app: AppHandle,
    state: State<'_, AppState>,
    download_limit_bps: Option<u64>,
    upload_limit_bps: Option<u64>,
) -> Result<(), String> {
    pipe_client::set_global_rule(download_limit_bps, upload_limit_bps)?;
    emit_fresh_snapshot(&app, &state);
    Ok(())
}

#[tauri::command]
pub fn reset_all(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    pipe_client::reset_all()?;
    emit_fresh_snapshot(&app, &state);
    Ok(())
}

#[tauri::command]
pub fn set_enabled(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    pipe_client::set_enabled(enabled)?;
    emit_fresh_snapshot(&app, &state);
    Ok(())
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
    let language_changed = current.language != settings.language;
    let show_pill_changed = current.show_pill != settings.show_pill;
    let hide_fullscreen_changed =
        current.hide_pill_in_fullscreen != settings.hide_pill_in_fullscreen;
    let mut updated = settings;
    updated.noise_threshold = system::normalize_noise_threshold(updated.noise_threshold);
    updated.pill_x = current.pill_x;
    updated.pill_y = current.pill_y;
    system::save_settings(&updated);
    *current = updated.clone();
    drop(current);

    if language_changed {
        crate::refresh_localized_native_ui(&app, &updated.language);
    } else if show_pill_changed {
        crate::refresh_tray_menu(&app);
    }
    if show_pill_changed || hide_fullscreen_changed {
        crate::sync_pill_visibility(&app, &updated);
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
        crate::refresh_tray_menu_with_panel(app, Some(false));
        return;
    }

    position_popover(&pop, app, anchor_to_pill);
    *state.last_popover_open.lock().unwrap() = Some(Instant::now());
    let _ = pop.show();
    let _ = pop.set_focus();
    crate::refresh_tray_menu_with_panel(app, Some(true));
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
            if crate::is_pill_visible(&pill) {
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
pub fn open_stats_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("stats") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit("nnshaper:stats-opened", ());
    }
}

#[tauri::command]
pub fn get_traffic_stats(
    range: StatsRange,
    app_key: Option<String>,
    top_n: Option<usize>,
) -> Result<TrafficStatsResponse, String> {
    pipe_client::get_traffic_stats(range, app_key, top_n)
}

#[tauri::command]
pub fn clear_traffic_history(app_key: Option<String>) -> Result<(), String> {
    pipe_client::clear_traffic_history(app_key)
}

#[tauri::command]
pub fn write_csv_file(path: String, content: String) -> Result<(), String> {
    let mut payload = String::with_capacity(content.len() + 3);
    payload.push('\u{FEFF}');
    payload.push_str(&content);
    std::fs::write(&path, payload.as_bytes()).map_err(|e| format!("failed to write csv: {e}"))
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
        crate::hide_pill_window(&pill);
    }
    crate::refresh_tray_menu(&app);
    let _ = app.emit("nnshaper:settings", &updated);
}

#[tauri::command]
pub fn show_pill_context_menu(app: AppHandle, lang: String) -> Result<(), String> {
    let Some(pill) = app.get_webview_window("pill") else {
        return Ok(());
    };
    let is_zh = lang == "zh-Hans";
    let panel_visible = app
        .get_webview_window("popover")
        .and_then(|pop| pop.is_visible().ok())
        .unwrap_or(false);
    let panel_label = match (is_zh, panel_visible) {
        (true, true) => "隐藏主面板",
        (true, false) => "显示主面板",
        (false, true) => "Hide Panel",
        (false, false) => "Show Panel",
    };
    let settings_label = if is_zh { "打开设置..." } else { "Settings..." };
    let hide_label = if is_zh {
        "隐藏悬浮网速条"
    } else {
        "Hide Speed Pill"
    };

    let item_panel = MenuItemBuilder::with_id("pill_toggle_panel", panel_label)
        .build(&app)
        .map_err(|e| e.to_string())?;
    let item_settings = MenuItemBuilder::with_id("pill_open_settings", settings_label)
        .build(&app)
        .map_err(|e| e.to_string())?;
    let item_hide = MenuItemBuilder::with_id("pill_hide", hide_label)
        .build(&app)
        .map_err(|e| e.to_string())?;

    let menu = MenuBuilder::new(&app)
        .items(&[&item_panel, &item_settings])
        .separator()
        .item(&item_hide)
        .build()
        .map_err(|e| e.to_string())?;

    pill.popup_menu(&menu).map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
fn get_cursor_pos() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt).ok()? };
    Some((pt.x, pt.y))
}

#[cfg(not(target_os = "windows"))]
fn get_cursor_pos() -> Option<(i32, i32)> {
    None
}

#[cfg(target_os = "windows")]
fn move_window_no_activate(window: &tauri::WebviewWindow, x: i32, y: i32) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    };
    if let Ok(hwnd_raw) = window.hwnd() {
        unsafe {
            let _ = SetWindowPos(
                HWND(hwnd_raw.0),
                HWND::default(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn move_window_no_activate(window: &tauri::WebviewWindow, x: i32, y: i32) {
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

#[tauri::command]
pub fn begin_pill_drag(app: AppHandle, state: State<'_, AppState>) {
    let Some(pill) = app.get_webview_window("pill") else {
        return;
    };
    if let (Some((cx, cy)), Ok(pos)) = (get_cursor_pos(), pill.outer_position()) {
        *state.pill_drag_offset.lock().unwrap() = Some((cx - pos.x, cy - pos.y));
    }
}

#[tauri::command]
pub fn move_pill_drag(app: AppHandle, state: State<'_, AppState>) {
    let Some(pill) = app.get_webview_window("pill") else {
        return;
    };
    let Some((cx, cy)) = get_cursor_pos() else {
        return;
    };
    let offset = {
        let mut guard = state.pill_drag_offset.lock().unwrap();
        match *guard {
            Some(off) => off,
            None => {
                let Ok(pos) = pill.outer_position() else {
                    return;
                };
                let off = (cx - pos.x, cy - pos.y);
                *guard = Some(off);
                off
            }
        }
    };
    move_window_no_activate(&pill, cx - offset.0, cy - offset.1);
}

#[tauri::command]
pub fn end_pill_drag(app: AppHandle, state: State<'_, AppState>) {
    *state.pill_drag_offset.lock().unwrap() = None;
    let Some(pill) = app.get_webview_window("pill") else {
        return;
    };
    let (Ok(pos), Ok(size)) = (pill.outer_position(), pill.outer_size()) else {
        return;
    };
    let mut nx = pos.x;
    let mut ny = pos.y;

    let mon = pill
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(mon) = mon {
        let scale = mon.scale_factor();
        let wa = mon.work_area();
        let wa_left = wa.position.x;
        let wa_top = wa.position.y;
        let wa_right = wa_left + wa.size.width as i32;
        let wa_bottom = wa_top + wa.size.height as i32;

        let pw = size.width as i32;
        let ph = size.height as i32;
        let margin = (12.0 * scale).round() as i32;
        let snap_dist = (22.0 * scale).round() as i32;

        let min_x = wa_left + margin;
        let max_x = (wa_right - pw - margin).max(min_x);
        let min_y = wa_top + margin;
        let max_y = (wa_bottom - ph - margin).max(min_y);

        nx = pos.x.clamp(min_x, max_x);
        ny = pos.y.clamp(min_y, max_y);

        if (nx - min_x).abs() <= snap_dist {
            nx = min_x;
        } else if (max_x - nx).abs() <= snap_dist {
            nx = max_x;
        }

        if (ny - min_y).abs() <= snap_dist {
            ny = min_y;
        } else if (max_y - ny).abs() <= snap_dist {
            ny = max_y;
        }

        if nx != pos.x || ny != pos.y {
            move_window_no_activate(&pill, nx, ny);
        }
    }

    if let Ok(mut s) = state.settings.lock() {
        s.pill_x = Some(nx);
        s.pill_y = Some(ny);
        system::save_settings(&s);
    }
}
