mod commands;
mod icon_extract;
mod pipe_client;
mod system;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::menu::{MenuBuilder, MenuItem, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, LogicalSize, Manager, PhysicalPosition, WindowEvent};

use commands::{toggle_popover_window, AppState};
use pipe_client::{DaemonSnapshot, LocalMonitor, SnapshotPayload, SpeedPoint};

pub(crate) const PILL_LOGICAL_WIDTH: f64 = 80.0;
pub(crate) const PILL_LOGICAL_HEIGHT: f64 = 36.0;

#[cfg(target_os = "windows")]
pub(crate) fn is_pill_visible(window: &tauri::WebviewWindow) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    window
        .hwnd()
        .map(|h| unsafe { IsWindowVisible(HWND(h.0)).as_bool() })
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_pill_visible(window: &tauri::WebviewWindow) -> bool {
    window.is_visible().unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub(crate) fn show_pill_no_activate(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_SHOWNOACTIVATE};
    if let Ok(hwnd_raw) = window.hwnd() {
        unsafe {
            let _ = ShowWindowAsync(HWND(hwnd_raw.0), SW_SHOWNOACTIVATE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn show_pill_no_activate(window: &tauri::WebviewWindow) {
    let _ = window.show();
}

#[cfg(target_os = "windows")]
pub(crate) fn hide_pill_window(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_HIDE};
    if let Ok(hwnd_raw) = window.hwnd() {
        unsafe {
            let _ = ShowWindowAsync(HWND(hwnd_raw.0), SW_HIDE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn hide_pill_window(window: &tauri::WebviewWindow) {
    let _ = window.hide();
}

#[cfg(target_os = "windows")]
fn pill_hwnd_raw(window: &tauri::WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|h| h.0 as isize)
}

#[cfg(not(target_os = "windows"))]
fn pill_hwnd_raw(_window: &tauri::WebviewWindow) -> Option<isize> {
    None
}

pub(crate) fn sync_pill_visibility(app: &tauri::AppHandle, settings: &system::UiSettings) {
    let Some(pill) = app.get_webview_window("pill") else {
        return;
    };
    let should_show = settings.show_pill
        && !(settings.hide_pill_in_fullscreen
            && system::is_fullscreen_app_active(pill_hwnd_raw(&pill)));
    let is_visible = is_pill_visible(&pill);
    if should_show && !is_visible {
        show_pill_no_activate(&pill);
    } else if !should_show && is_visible {
        hide_pill_window(&pill);
    }
}

#[cfg(target_os = "windows")]
static FULLSCREEN_EVENT_CTX: std::sync::OnceLock<(
    tauri::AppHandle,
    Arc<Mutex<system::UiSettings>>,
)> = std::sync::OnceLock::new();

#[cfg(target_os = "windows")]
unsafe extern "system" fn win_event_fullscreen_proc(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    event: u32,
    hwnd: windows::Win32::Foundation::HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, EVENT_OBJECT_LOCATIONCHANGE, OBJID_WINDOW,
    };
    if event == EVENT_OBJECT_LOCATIONCHANGE
        && (id_object != OBJID_WINDOW.0
            || id_child != 0
            || hwnd.0.is_null()
            || hwnd != GetForegroundWindow())
    {
        return;
    }
    if let Some((app, settings)) = FULLSCREEN_EVENT_CTX.get() {
        if let Ok(guard) = settings.try_lock() {
            if guard.show_pill && guard.hide_pill_in_fullscreen {
                let snap = guard.clone();
                drop(guard);
                sync_pill_visibility(app, &snap);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn install_fullscreen_event_hooks(app: tauri::AppHandle, settings: Arc<Mutex<system::UiSettings>>) {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT,
        WINEVENT_SKIPOWNPROCESS,
    };
    if FULLSCREEN_EVENT_CTX.set((app, settings)).is_err() {
        return;
    }
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    unsafe {
        let _ = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            HMODULE::default(),
            Some(win_event_fullscreen_proc),
            0,
            0,
            flags,
        );
        let _ = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            HMODULE::default(),
            Some(win_event_fullscreen_proc),
            0,
            0,
            flags,
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn install_fullscreen_event_hooks(
    _app: tauri::AppHandle,
    _settings: Arc<Mutex<system::UiSettings>>,
) {
}

#[cfg(target_os = "windows")]
static PILL_ORIG_WNDPROC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

#[cfg(target_os = "windows")]
unsafe extern "system" fn pill_wnd_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::{LPARAM, LRESULT};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GWL_STYLE, STYLESTRUCT, WM_NCACTIVATE, WM_NCPAINT,
        WM_STYLECHANGING, WNDPROC, WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME,
    };

    match msg {
        WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => {
            let orig = PILL_ORIG_WNDPROC.load(std::sync::atomic::Ordering::SeqCst);
            if orig != 0 {
                let proc_fn: WNDPROC = std::mem::transmute(orig);
                return CallWindowProcW(proc_fn, hwnd, msg, wparam, LPARAM(-1));
            }
            return DefWindowProcW(hwnd, msg, wparam, LPARAM(-1));
        }
        WM_STYLECHANGING => {
            if wparam.0 == GWL_STYLE.0 as usize && lparam.0 != 0 {
                let ss = &mut *(lparam.0 as *mut STYLESTRUCT);
                let strip = (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_BORDER | WS_DLGFRAME).0;
                ss.styleNew = (ss.styleNew & !strip) | WS_POPUP.0;
            }
        }
        _ => {}
    }

    let orig = PILL_ORIG_WNDPROC.load(std::sync::atomic::Ordering::SeqCst);
    if orig != 0 {
        let proc_fn: WNDPROC = std::mem::transmute(orig);
        CallWindowProcW(proc_fn, hwnd, msg, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

#[cfg(target_os = "windows")]
fn configure_shadowless_transparent_pill(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWCP_DONOTROUND, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, GWLP_WNDPROC, GWL_STYLE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_BORDER,
        WS_CAPTION, WS_DLGFRAME, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };
    if let Ok(hwnd_raw) = window.hwnd() {
        let hwnd = HWND(hwnd_raw.0);
        let corner_pref = DWMWCP_DONOTROUND.0;
        unsafe {
            if PILL_ORIG_WNDPROC.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                let prev =
                    SetWindowLongPtrW(hwnd, GWLP_WNDPROC, pill_wnd_proc as *const () as isize);
                if prev != 0 {
                    PILL_ORIG_WNDPROC.store(prev, std::sync::atomic::Ordering::SeqCst);
                }
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let strip =
                (WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_BORDER | WS_DLGFRAME).0 as i32;
            let new_style = (style & !strip) | (WS_POPUP.0 as i32);
            SetWindowLongW(hwnd, GWL_STYLE, new_style);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_pref as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn configure_shadowless_transparent_pill(_window: &tauri::WebviewWindow) {}

#[cfg(target_os = "windows")]
fn apply_dwm_rounded_corners(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWCP_ROUND, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    if let Ok(hwnd_raw) = window.hwnd() {
        let pref = DWMWCP_ROUND.0;
        unsafe {
            let _ = DwmSetWindowAttribute(
                HWND(hwnd_raw.0),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &pref as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn apply_dwm_rounded_corners(_window: &tauri::WebviewWindow) {}

fn is_point_inside_any_work_area(app: &tauri::App, x: i32, y: i32, w: i32, h: i32) -> bool {
    let monitors = app.available_monitors().unwrap_or_default();
    monitors.iter().any(|mon| {
        let wa = mon.work_area();
        let left = wa.position.x;
        let top = wa.position.y;
        let right = left + wa.size.width as i32;
        let bottom = top + wa.size.height as i32;
        x >= left && y >= top && (x + w) <= right && (y + h) <= bottom
    })
}

fn initial_empty_payload() -> SnapshotPayload {
    SnapshotPayload {
        daemon_connected: false,
        snapshot: DaemonSnapshot {
            primary_interface: "--".to_string(),
            global_rx_bps: 0,
            global_tx_bps: 0,
            session_rx_bytes: 0,
            session_tx_bytes: 0,
            shaper_enabled: false,
            shaper_available: false,
            history: vec![SpeedPoint { rx_bps: 0, tx_bps: 0 }; 60],
            apps: Vec::new(),
            global_rule: None,
        },
    }
}

struct TrayMenuHandles {
    toggle_panel: MenuItem<tauri::Wry>,
    toggle_pill: MenuItem<tauri::Wry>,
    open_stats: MenuItem<tauri::Wry>,
    open_settings: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}

fn tray_labels(
    is_zh: bool,
    panel_visible: bool,
    show_pill: bool,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    let toggle_panel_label = match (is_zh, panel_visible) {
        (true, true) => "隐藏主面板",
        (true, false) => "显示主面板",
        (false, true) => "Hide Panel",
        (false, false) => "Show Panel",
    };
    let toggle_pill_label = match (is_zh, show_pill) {
        (true, true) => "隐藏悬浮网速条",
        (true, false) => "显示悬浮网速条",
        (false, true) => "Hide Speed Pill",
        (false, false) => "Show Speed Pill",
    };
    let stats_label = if is_zh {
        "流量统计..."
    } else {
        "Traffic Statistics..."
    };
    let settings_label = if is_zh { "设置..." } else { "Settings..." };
    let quit_label = if is_zh {
        "退出 nnShaper"
    } else {
        "Quit nnShaper"
    };
    (
        toggle_panel_label,
        toggle_pill_label,
        stats_label,
        settings_label,
        quit_label,
    )
}

fn build_tray_menu(
    app: &tauri::AppHandle,
    lang_pref: &str,
    panel_visible: bool,
    show_pill: bool,
) -> tauri::Result<(tauri::menu::Menu<tauri::Wry>, TrayMenuHandles)> {
    let is_zh = system::is_zh_language(lang_pref);
    let (toggle_panel_label, toggle_pill_label, stats_label, settings_label, quit_label) =
        tray_labels(is_zh, panel_visible, show_pill);

    let item_toggle =
        MenuItemBuilder::with_id("toggle_panel", toggle_panel_label).build(app)?;
    let item_pill =
        MenuItemBuilder::with_id("toggle_pill", toggle_pill_label).build(app)?;
    let item_stats = MenuItemBuilder::with_id("open_stats", stats_label).build(app)?;
    let item_settings =
        MenuItemBuilder::with_id("open_settings", settings_label).build(app)?;
    let item_quit = MenuItemBuilder::with_id("quit", quit_label).build(app)?;

    let menu = MenuBuilder::new(app)
        .items(&[&item_toggle, &item_pill, &item_stats, &item_settings])
        .separator()
        .item(&item_quit)
        .build()?;

    let handles = TrayMenuHandles {
        toggle_panel: item_toggle,
        toggle_pill: item_pill,
        open_stats: item_stats,
        open_settings: item_settings,
        quit: item_quit,
    };

    Ok((menu, handles))
}

pub(crate) fn apply_settings_window_title(app: &tauri::AppHandle, lang_pref: &str) {
    if let Some(win) = app.get_webview_window("settings") {
        let title = if system::is_zh_language(lang_pref) {
            "nnShaper 设置"
        } else {
            "nnShaper Settings"
        };
        let _ = win.set_title(title);
    }
}

pub(crate) fn apply_stats_window_title(app: &tauri::AppHandle, lang_pref: &str) {
    if let Some(win) = app.get_webview_window("stats") {
        let title = if system::is_zh_language(lang_pref) {
            "nnShaper 流量统计"
        } else {
            "nnShaper Traffic Statistics"
        };
        let _ = win.set_title(title);
    }
}

pub(crate) fn refresh_tray_menu_with_panel(
    app: &tauri::AppHandle,
    panel_visible_override: Option<bool>,
) {
    let Some(handles) = app.try_state::<TrayMenuHandles>() else {
        return;
    };
    let (lang_pref, show_pill) = {
        let st = app.state::<AppState>();
        let guard = st.settings.lock().unwrap();
        (guard.language.clone(), guard.show_pill)
    };
    let panel_visible = panel_visible_override.unwrap_or_else(|| {
        app.get_webview_window("popover")
            .and_then(|p| p.is_visible().ok())
            .unwrap_or(false)
    });
    let (toggle_panel_label, toggle_pill_label, stats_label, settings_label, quit_label) =
        tray_labels(system::is_zh_language(&lang_pref), panel_visible, show_pill);
    let _ = handles.toggle_panel.set_text(toggle_panel_label);
    let _ = handles.toggle_pill.set_text(toggle_pill_label);
    let _ = handles.open_stats.set_text(stats_label);
    let _ = handles.open_settings.set_text(settings_label);
    let _ = handles.quit.set_text(quit_label);
}

pub(crate) fn refresh_tray_menu(app: &tauri::AppHandle) {
    refresh_tray_menu_with_panel(app, None);
}

pub(crate) fn refresh_localized_native_ui(app: &tauri::AppHandle, lang_pref: &str) {
    refresh_tray_menu(app);
    apply_settings_window_title(app, lang_pref);
    apply_stats_window_title(app, lang_pref);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let loaded_settings = system::load_settings();
    let app_state = AppState {
        latest_payload: Arc::new(Mutex::new(initial_empty_payload())),
        settings: Arc::new(Mutex::new(loaded_settings.clone())),
        popover_pinned: Arc::new(Mutex::new(false)),
        last_popover_open: Arc::new(Mutex::new(None)),
        pill_drag_offset: Arc::new(Mutex::new(None)),
    };

    let payload_for_poller = Arc::clone(&app_state.latest_payload);
    let settings_for_poller = Arc::clone(&app_state.settings);
    let settings_for_hooks = Arc::clone(&app_state.settings);
    let settings_for_move = Arc::clone(&app_state.settings);
    let pinned_for_blur = Arc::clone(&app_state.popover_pinned);
    let last_open_for_blur = Arc::clone(&app_state.last_popover_open);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state)
        .setup(move |app| {
            // Enable native Win11 DWM rounded corners on borderless opaque windows
            // (preserving WebView2 ClearType subpixel font rendering on 4K HiDPI).
            if let Some(pop) = app.get_webview_window("popover") {
                apply_dwm_rounded_corners(&pop);
            }

            // Configure floating pill initial position & visibility using monitor work_area()
            if let Some(pill) = app.get_webview_window("pill") {
                configure_shadowless_transparent_pill(&pill);
                let _ = pill.set_size(LogicalSize::new(PILL_LOGICAL_WIDTH, PILL_LOGICAL_HEIGHT));
                let pill_size = pill.outer_size().unwrap_or_else(|_| {
                    let scale = app
                        .primary_monitor()
                        .ok()
                        .flatten()
                        .map(|m| m.scale_factor())
                        .unwrap_or(1.0);
                    tauri::PhysicalSize::new(
                        (PILL_LOGICAL_WIDTH * scale).round() as u32,
                        (PILL_LOGICAL_HEIGHT * scale).round() as u32,
                    )
                });
                let pw = pill_size.width as i32;
                let ph = pill_size.height as i32;

                let restored = match (loaded_settings.pill_x, loaded_settings.pill_y) {
                    (Some(x), Some(y)) if is_point_inside_any_work_area(app, x, y, pw, ph) => {
                        Some((x, y))
                    }
                    _ => None,
                };

                if let Some((x, y)) = restored {
                    let _ = pill.set_position(PhysicalPosition::new(x, y));
                } else if let Ok(Some(mon)) = app.primary_monitor() {
                    let scale = mon.scale_factor();
                    let wa = mon.work_area();
                    let margin = (12.0 * scale).round() as i32;
                    let w = (PILL_LOGICAL_WIDTH * scale).round() as i32;
                    let h = (PILL_LOGICAL_HEIGHT * scale).round() as i32;
                    let x = wa.position.x + wa.size.width as i32 - w - margin;
                    let y = wa.position.y + wa.size.height as i32 - h - margin;
                    let _ = pill.set_position(PhysicalPosition::new(
                        x.max(wa.position.x),
                        y.max(wa.position.y),
                    ));
                }
                sync_pill_visibility(app.handle(), &loaded_settings);
            }

            install_fullscreen_event_hooks(app.handle().clone(), Arc::clone(&settings_for_hooks));

            // Build system tray
            let (menu, tray_handles) = build_tray_menu(
                app.handle(),
                &loaded_settings.language,
                false,
                loaded_settings.show_pill,
            )?;
            app.manage(tray_handles);
            apply_settings_window_title(app.handle(), &loaded_settings.language);
            apply_stats_window_title(app.handle(), &loaded_settings.language);

            let icon = app
                .default_window_icon()
                .cloned()
                .expect("missing default window icon");

            TrayIconBuilder::with_id("main-tray")
                .icon(icon)
                .tooltip("nnShaper")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app_handle, event| match event.id().as_ref() {
                    "toggle_panel" => {
                        let st = app_handle.state::<AppState>();
                        toggle_popover_window(app_handle, &st, false);
                    }
                    "toggle_pill" => {
                        let st = app_handle.state::<AppState>();
                        let mut updated = st.settings.lock().unwrap().clone();
                        updated.show_pill = !updated.show_pill;
                        system::save_settings(&updated);
                        *st.settings.lock().unwrap() = updated.clone();
                        sync_pill_visibility(app_handle, &updated);
                        refresh_tray_menu(app_handle);
                        let _ = app_handle.emit("nnshaper:settings", &updated);
                    }
                    "open_stats" => {
                        commands::open_stats_window(app_handle.clone());
                    }
                    "open_settings" => {
                        if let Some(win) = app_handle.get_webview_window("settings") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => app_handle.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } => {
                        let app_handle = tray.app_handle();
                        let st = app_handle.state::<AppState>();
                        toggle_popover_window(app_handle, &st, false);
                    }
                    TrayIconEvent::Click {
                        button: MouseButton::Right,
                        button_state: MouseButtonState::Down,
                        ..
                    } => {
                        refresh_tray_menu(tray.app_handle());
                    }
                    _ => {}
                })
                .build(app)?;

            // Single 1s background snapshot poller shared across all windows
            let app_handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut local_mon = LocalMonitor::new();
                loop {
                    let payload = match pipe_client::get_snapshot() {
                        Ok(snap) => SnapshotPayload {
                            daemon_connected: true,
                            snapshot: snap,
                        },
                        Err(_) => SnapshotPayload {
                            daemon_connected: false,
                            snapshot: local_mon.sample_snapshot(),
                        },
                    };
                    if let Ok(mut slot) = payload_for_poller.lock() {
                        *slot = payload.clone();
                    }
                    let _ = app_handle.emit("nnshaper:snapshot", &payload);
                    let current_settings = settings_for_poller.lock().unwrap().clone();
                    sync_pill_visibility(&app_handle, &current_settings);
                    std::thread::sleep(Duration::from_secs(1));
                }
            });

            Ok(())
        })
        .on_menu_event(|app_handle, event| match event.id().as_ref() {
            "pill_toggle_panel" => {
                let st = app_handle.state::<AppState>();
                toggle_popover_window(app_handle, &st, true);
            }
            "pill_open_settings" => {
                if let Some(win) = app_handle.get_webview_window("settings") {
                    let _ = win.show();
                    let _ = win.set_focus();
                }
            }
            "pill_hide" => {
                let st = app_handle.state::<AppState>();
                let mut updated = st.settings.lock().unwrap().clone();
                updated.show_pill = false;
                system::save_settings(&updated);
                *st.settings.lock().unwrap() = updated.clone();
                if let Some(pill) = app_handle.get_webview_window("pill") {
                    hide_pill_window(&pill);
                }
                refresh_tray_menu(app_handle);
                let _ = app_handle.emit("nnshaper:settings", &updated);
            }
            _ => {}
        })
        .on_window_event(move |window, event| match (window.label(), event) {
            ("popover", WindowEvent::Focused(false)) => {
                let pinned = *pinned_for_blur.lock().unwrap();
                let just_opened = last_open_for_blur
                    .lock()
                    .unwrap()
                    .map(|t| t.elapsed() < Duration::from_millis(250))
                    .unwrap_or(false);
                if !pinned && !just_opened {
                    let _ = window.hide();
                    refresh_tray_menu_with_panel(window.app_handle(), Some(false));
                }
            }
            ("settings", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
            }
            ("stats", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
                let _ = window.app_handle().emit("nnshaper:stats-closed", ());
            }
            ("popover", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
                refresh_tray_menu_with_panel(window.app_handle(), Some(false));
            }
            ("pill", WindowEvent::Moved(pos)) => {
                if let Ok(mut s) = settings_for_move.lock() {
                    s.pill_x = Some(pos.x);
                    s.pill_y = Some(pos.y);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_initial_state,
            commands::set_rule,
            commands::set_global_rule,
            commands::reset_all,
            commands::set_enabled,
            commands::get_app_icon,
            commands::resolve_exe_paths,
            commands::get_settings,
            commands::update_settings,
            commands::set_popover_pinned,
            commands::toggle_popover_near_pill,
            commands::toggle_popover_from_tray,
            commands::open_settings_window,
            commands::open_stats_window,
            commands::get_traffic_stats,
            commands::clear_traffic_history,
            commands::write_csv_file,
            commands::install_daemon,
            commands::uninstall_daemon,
            commands::quit_app,
            commands::hide_pill,
            commands::show_pill_context_menu,
            commands::begin_pill_drag,
            commands::move_pill_drag,
            commands::end_pill_drag,
        ])
        .run(tauri::generate_context!())
        .expect("error while running nnShaper");
}

#[cfg(test)]
mod tests {
    use super::tray_labels;

    #[test]
    fn tray_labels_reflect_language_and_visibility() {
        assert_eq!(
            tray_labels(true, false, false),
            ("显示主面板", "显示悬浮网速条", "流量统计...", "设置...", "退出 nnShaper")
        );
        assert_eq!(
            tray_labels(true, true, true),
            ("隐藏主面板", "隐藏悬浮网速条", "流量统计...", "设置...", "退出 nnShaper")
        );
        assert_eq!(
            tray_labels(false, false, false),
            ("Show Panel", "Show Speed Pill", "Traffic Statistics...", "Settings...", "Quit nnShaper")
        );
        assert_eq!(
            tray_labels(false, true, true),
            ("Hide Panel", "Hide Speed Pill", "Traffic Statistics...", "Settings...", "Quit nnShaper")
        );
    }
}
