mod commands;
mod icon_extract;
mod pipe_client;
mod system;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, PhysicalPosition, WindowEvent};

use commands::{toggle_popover_window, AppState};
use pipe_client::{DaemonSnapshot, LocalMonitor, SnapshotPayload, SpeedPoint};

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
        },
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let loaded_settings = system::load_settings();
    let app_state = AppState {
        latest_payload: Arc::new(Mutex::new(initial_empty_payload())),
        settings: Arc::new(Mutex::new(loaded_settings.clone())),
        popover_pinned: Arc::new(Mutex::new(false)),
        last_popover_open: Arc::new(Mutex::new(None)),
    };

    let payload_for_poller = Arc::clone(&app_state.latest_payload);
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
                apply_dwm_rounded_corners(&pill);
                let pill_size = pill.outer_size().unwrap_or(tauri::PhysicalSize::new(118, 42));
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
                    let margin = (10.0 * scale).round() as i32;
                    let w = (118.0 * scale).round() as i32;
                    let h = (42.0 * scale).round() as i32;
                    let x = wa.position.x + wa.size.width as i32 - w - margin;
                    let y = wa.position.y + wa.size.height as i32 - h - margin;
                    let _ = pill.set_position(PhysicalPosition::new(
                        x.max(wa.position.x),
                        y.max(wa.position.y),
                    ));
                }
                if !loaded_settings.show_pill {
                    let _ = pill.hide();
                }
            }

            // Build system tray
            let item_toggle =
                MenuItemBuilder::with_id("toggle_panel", "Show / Hide Panel").build(app)?;
            let item_pill =
                MenuItemBuilder::with_id("toggle_pill", "Show / Hide Speed Pill").build(app)?;
            let item_settings =
                MenuItemBuilder::with_id("open_settings", "Settings...").build(app)?;
            let item_quit = MenuItemBuilder::with_id("quit", "Quit nnShaper").build(app)?;

            let menu = MenuBuilder::new(app)
                .items(&[&item_toggle, &item_pill, &item_settings])
                .separator()
                .item(&item_quit)
                .build()?;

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
                        if let Some(pill) = app_handle.get_webview_window("pill") {
                            if updated.show_pill {
                                let _ = pill.show();
                            } else {
                                let _ = pill.hide();
                            }
                        }
                        let _ = app_handle.emit("nnshaper:settings", &updated);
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
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app_handle = tray.app_handle();
                        let st = app_handle.state::<AppState>();
                        toggle_popover_window(app_handle, &st, false);
                    }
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
                    std::thread::sleep(Duration::from_secs(1));
                }
            });

            Ok(())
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
                }
            }
            ("settings", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
            }
            ("popover", WindowEvent::CloseRequested { api, .. }) => {
                api.prevent_close();
                let _ = window.hide();
            }
            ("pill", WindowEvent::Moved(pos)) => {
                if let Ok(mut s) = settings_for_move.lock() {
                    s.pill_x = Some(pos.x);
                    s.pill_y = Some(pos.y);
                    system::save_settings(&s);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_initial_state,
            commands::set_rule,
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
            commands::install_daemon,
            commands::uninstall_daemon,
            commands::quit_app,
            commands::hide_pill,
        ])
        .run(tauri::generate_context!())
        .expect("error while running nnShaper");
}
