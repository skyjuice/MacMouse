//! Native macOS AppKit window (`tao`) + behind-window frosted `NSVisualEffectView`
//! + transparent `WKWebView` (`wry`) hosting the MacMouse interface.
//!
//! Includes:
//! - Native macOS Menu Bar status item (`tray-icon`) so closing the window (`×` / `⌘W`)
//!   hides MacMouse into the Menu Bar while live button remapping, custom shortcuts,
//!   independent scroll transforms, and DPI cycling stay active.
//! - Single-instance Unix socket wakeup so re-opening `MacMouse.app` while hidden in the
//!   Menu Bar immediately brings the existing window back to the foreground.
//! - Native macOS menu bar (`⌘Q` Quit, `⌘W` Close, Edit Copy/Paste), automatic TCC
//!   permission re-check on window focus + short live watch after opening System Settings,
//!   and smooth zero-flash transparency control.

use crate::controller::{AppController, UiCommand, UiStateSnapshot, current_app_bundle_info};
use crate::macos::autostart;
use crate::macos::hid::HotplugMonitor;
use crate::macos::permissions;
use crate::model::{AccessState, AppearanceMode, MouseDevice, SurfaceStyle, TesterButtonEvent};
use crate::storage::SettingsStore;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSView, NSVisualEffectBlendingMode,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowOrderingMode,
};
use objc2_foundation::{MainThreadMarker, NSString};
use std::ffi::c_long;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{WindowBuilderExtMacOS, WindowExtMacOS};
use tao::window::WindowBuilder;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIconBuilder};
use wry::WebViewBuilder;

const INDEX_HTML: &str = include_str!("index.html");

static EFFECT_VIEW_PTR: AtomicUsize = AtomicUsize::new(0);
static PERM_WATCHER_RUNNING: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
enum UserEvent {
    Ipc(String),
    Hotplug(Vec<MouseDevice>),
    Tester(TesterButtonEvent),
    PushState,
    PollPermissions,
    EmergencyBypassShortcut,
    DpiCycleTriggered,
    TrayMenu(String),
    ShowWindow,
}

struct TrayHandles {
    _tray: Option<tray_icon::TrayIcon>,
    item_status: MenuItem,
    item_bypass: CheckMenuItem,
    item_menubar: CheckMenuItem,
    item_autostart: CheckMenuItem,
}

impl TrayHandles {
    fn sync_from_snapshot(&self, snap: &UiStateSnapshot) {
        let dev_name = snap
            .devices
            .iter()
            .find(|d| d.id == snap.selected_device_id)
            .map(|d| d.name.as_str())
            .unwrap_or("MacMouse");
        let status = if snap.permissions.remapping_bypassed {
            format!("{dev_name} · Remapping Paused")
        } else if snap.permissions.event_tap_active {
            format!("{dev_name} · {} DPI · Active", snap.profile.pointer.target_dpi)
        } else {
            format!("{dev_name} · Ready")
        };
        self.item_status.set_text(status);
        self.item_bypass
            .set_checked(snap.permissions.remapping_bypassed);
        self.item_menubar.set_checked(snap.keep_running_in_menubar);
        self.item_autostart.set_checked(snap.launch_at_login);
    }
}

struct InstanceSocketGuard {
    path: PathBuf,
}

impl Drop for InstanceSocketGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn instance_socket_path() -> PathBuf {
    let dir = dirs::data_local_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("MacMouse");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("macmouse.sock")
}

/// If another MacMouse instance is already running, asks it to show its window (unless `--background`)
/// and returns `Ok(None)` so this duplicate launch exits immediately.
/// Otherwise binds the socket listener and wakes the event loop on future launches.
fn acquire_single_instance_or_wake(
    start_in_background: bool,
    proxy: EventLoopProxy<UserEvent>,
) -> Option<InstanceSocketGuard> {
    let sock_path = instance_socket_path();
    if let Ok(mut stream) = UnixStream::connect(&sock_path) {
        if !start_in_background {
            let _ = stream.write_all(b"show\n");
        }
        return None;
    }
    let _ = std::fs::remove_file(&sock_path);
    if let Ok(listener) = UnixListener::bind(&sock_path) {
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0u8; 32];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 || buf[..n].starts_with(b"show") {
                    let _ = proxy.send_event(UserEvent::ShowWindow);
                }
            }
        });
        return Some(InstanceSocketGuard { path: sock_path });
    }
    None
}

/// Launches the native MacMouse macOS GUI window (or starts hidden in Menu Bar when `start_in_background` is true).
/// If `smoke_exit_ms` is `Some(ms)`, exits cleanly after verifying window + WebView initialization.
pub fn run_gui(smoke_exit_ms: Option<u64>, start_in_background: bool) -> Result<(), String> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // Prevent duplicate MacMouse instances; re-launching MacMouse.app wakes the existing Menu Bar instance.
    let _instance_guard = if smoke_exit_ms.is_none() {
        match acquire_single_instance_or_wake(start_in_background, proxy.clone()) {
            Some(guard) => Some(guard),
            None => return Ok(()),
        }
    } else {
        None
    };

    let recovery_proxy = proxy.clone();
    let controller = Arc::new(Mutex::new(AppController::new(
        SettingsStore::default_location(),
        Some(Arc::new(move || {
            let _ = recovery_proxy.send_event(UserEvent::EmergencyBypassShortcut);
        })),
    )));

    let initial_snap = controller.lock().map(|c| c.snapshot()).ok();
    let (initial_surface, initial_appearance) = initial_snap
        .as_ref()
        .map(|s| (s.surface_style, s.appearance_mode))
        .unwrap_or((SurfaceStyle::Liquid, AppearanceMode::Auto));

    {
        let tester_proxy = proxy.clone();
        let state_proxy = proxy.clone();
        let dpi_proxy = proxy.clone();
        if let Ok(mut ctrl) = controller.lock() {
            ctrl.set_sinks(
                Arc::new(move |ev| {
                    let _ = tester_proxy.send_event(UserEvent::Tester(ev));
                }),
                Arc::new(move || {
                    let _ = state_proxy.send_event(UserEvent::PushState);
                }),
                Arc::new(move || {
                    let _ = dpi_proxy.send_event(UserEvent::DpiCycleTriggered);
                }),
            );
        }
    }

    let hotplug_proxy = proxy.clone();
    let _hotplug_monitor = HotplugMonitor::start(move |devices| {
        let _ = hotplug_proxy.send_event(UserEvent::Hotplug(devices));
    });

    let start_visible = !start_in_background || smoke_exit_ms.is_some();
    let window = WindowBuilder::new()
        .with_title("MacMouse")
        .with_inner_size(LogicalSize::new(1080.0, 728.0))
        .with_min_inner_size(LogicalSize::new(820.0, 580.0))
        .with_visible(start_visible)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true)
        .with_traffic_light_inset(LogicalPosition::new(18.0, 18.0))
        .build(&event_loop)
        .map_err(|e| format!("Failed to create macOS window: {e}"))?;

    // Install native macOS menu bar (`⌘Q`, `⌘W`, Edit).
    // Note: NSStatusItem tray icon is created inside `StartCause::Init` after NSApplication finishes launching.
    install_macos_menu_bar();
    install_native_frosted_backdrop(&window, initial_surface, initial_appearance);
    let tray_proxy = proxy.clone();
    let initial_keep_menubar = initial_snap
        .as_ref()
        .map(|s| s.keep_running_in_menubar)
        .unwrap_or(true);
    let mut tray_handles: Option<TrayHandles> = None;

    if start_in_background && smoke_exit_ms.is_none() {
        set_macos_activation_policy(false);
    }

    let ipc_proxy = proxy.clone();
    let webview = WebViewBuilder::new()
        .with_transparent(true)
        .with_html(INDEX_HTML)
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(req.body().to_string()));
        })
        .build(&window)
        .map_err(|e| format!("Failed to create WKWebView: {e}"))?;

    force_embedded_webview_transparent(&window);

    if let Some(ms) = smoke_exit_ms {
        let quit_proxy = proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            let _ = quit_proxy.send_event(UserEvent::PushState);
        });
    }

    let smoke_deadline = smoke_exit_ms
        .map(|ms| std::time::Instant::now() + std::time::Duration::from_millis(ms));

    let watch_proxy = proxy.clone();

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        if let Some(deadline) = smoke_deadline {
            if std::time::Instant::now() >= deadline {
                *control_flow = ControlFlow::Exit;
                return;
            }
        }

        if matches!(event, Event::NewEvents(StartCause::Init))
            && smoke_exit_ms.is_none()
            && tray_handles.is_none()
        {
            tray_handles = Some(setup_tray_icon(tray_proxy.clone(), initial_keep_menubar));
        }

        let sync_ui_and_tray = |snap: &UiStateSnapshot| {
            push_state_to_webview(&webview, snap);
            if let Some(ref tray) = tray_handles {
                tray.sync_from_snapshot(snap);
            }
        };

        let hide_or_exit = |control_flow: &mut ControlFlow| {
            let keep_in_menubar = controller
                .lock()
                .map(|c| c.keep_running_in_menubar())
                .unwrap_or(true);
            if keep_in_menubar && smoke_exit_ms.is_none() {
                // Ensure Button Tester observational pause clears so live remapping works immediately while hidden!
                if let Ok(mut ctrl) = controller.lock() {
                    ctrl.set_tester_observing_state(false);
                    let snap = ctrl.snapshot();
                    if let Some(ref tray) = tray_handles {
                        tray.sync_from_snapshot(&snap);
                    }
                }
                window.set_visible(false);
                set_macos_activation_policy(false);
            } else {
                let _ = std::fs::remove_file(instance_socket_path());
                *control_flow = ControlFlow::Exit;
            }
        };

        let show_and_focus_window = || {
            set_macos_activation_policy(true);
            window.set_visible(true);
            window.set_minimized(false);
            window.set_focus();
            activate_macos_app_foreground();
            if let Ok(mut ctrl) = controller.lock() {
                ctrl.refresh_permissions_silent(&controller);
                let snap = ctrl.snapshot();
                sync_ui_and_tray(&snap);
            }
        };

        match event {
            Event::NewEvents(StartCause::Init) => {
                if let Ok(mut ctrl) = controller.lock() {
                    // Activate live remapping / scroll transforms immediately on launch (including --background login!)
                    ctrl.refresh_permissions_silent(&controller);
                    let snap = ctrl.snapshot();
                    sync_ui_and_tray(&snap);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                hide_or_exit(control_flow);
            }
            // Automatically re-check TCC permissions every time the user returns to MacMouse!
            Event::WindowEvent {
                event: WindowEvent::Focused(true),
                ..
            } => {
                let snapshot = {
                    if let Ok(mut ctrl) = controller.lock() {
                        ctrl.refresh_permissions_silent(&controller);
                        Some(ctrl.snapshot())
                    } else {
                        None
                    }
                };
                if let Some(snap) = snapshot {
                    sync_ui_and_tray(&snap);
                }
            }
            Event::UserEvent(user_event) => match user_event {
                UserEvent::ShowWindow => {
                    show_and_focus_window();
                }
                UserEvent::TrayMenu(id) => match id.as_str() {
                    "open" => {
                        show_and_focus_window();
                    }
                    "cycle_dpi" => {
                        let snapshot = controller.lock().ok().map(|mut ctrl| {
                            ctrl.cycle_dpi_stage();
                            ctrl.snapshot()
                        });
                        if let Some(snap) = snapshot {
                            sync_ui_and_tray(&snap);
                        }
                    }
                    "toggle_bypass" => {
                        let snapshot = controller.lock().ok().map(|mut ctrl| {
                            ctrl.toggle_emergency_bypass_from_shortcut();
                            ctrl.snapshot()
                        });
                        if let Some(snap) = snapshot {
                            sync_ui_and_tray(&snap);
                        }
                    }
                    "toggle_menubar" => {
                        let snapshot = controller.lock().ok().map(|mut ctrl| {
                            let next = !ctrl.keep_running_in_menubar();
                            ctrl.set_keep_running_in_menubar(next);
                            ctrl.snapshot()
                        });
                        if let Some(snap) = snapshot {
                            sync_ui_and_tray(&snap);
                        }
                    }
                    "toggle_autostart" => {
                        let snapshot = controller.lock().ok().map(|mut ctrl| {
                            let next = !autostart::is_enabled();
                            ctrl.set_launch_at_login(next);
                            ctrl.snapshot()
                        });
                        if let Some(snap) = snapshot {
                            sync_ui_and_tray(&snap);
                        }
                    }
                    "quit" => {
                        let _ = std::fs::remove_file(instance_socket_path());
                        *control_flow = ControlFlow::Exit;
                    }
                    _ => {}
                },
                UserEvent::Ipc(raw) => match serde_json::from_str::<UiCommand>(&raw) {
                    Ok(UiCommand::DragWindow) => {
                        let _ = window.drag_window();
                    }
                    Ok(UiCommand::CloseWindow) => {
                        hide_or_exit(control_flow);
                    }
                    Ok(UiCommand::QuitApp) => {
                        let _ = std::fs::remove_file(instance_socket_path());
                        *control_flow = ControlFlow::Exit;
                    }
                    Ok(UiCommand::RelaunchApp) => {
                        let _ = std::fs::remove_file(instance_socket_path());
                        relaunch_current_app();
                        *control_flow = ControlFlow::Exit;
                    }
                    Ok(cmd) => {
                        let is_live_preview = matches!(
                            &cmd,
                            UiCommand::SetPointer { commit: false, .. }
                                | UiCommand::SetScroll { commit: false, .. }
                                | UiCommand::SetAccessibility { commit: false, .. }
                                | UiCommand::SetTrackpad { commit: false, .. }
                                | UiCommand::SetGlassOpacity { commit: false, .. }
                        );
                        let visual_change = matches!(
                            &cmd,
                            UiCommand::SetSurfaceStyle { .. }
                                | UiCommand::SetAppearanceMode { .. }
                                | UiCommand::ResetSection { .. }
                        );
                        let should_watch_perms = matches!(
                            &cmd,
                            UiCommand::RequestInputMonitoring
                                | UiCommand::RequestAccessibility
                                | UiCommand::OpenSystemSettings { .. }
                                | UiCommand::RevealAppBundle
                        );

                        let snapshot = {
                            if let Ok(mut ctrl) = controller.lock() {
                                Some(ctrl.handle_command(cmd, &controller))
                            } else {
                                None
                            }
                        };
                        if should_watch_perms {
                            spawn_permission_watcher(watch_proxy.clone());
                        }
                        if let Some(snap) = snapshot {
                            if visual_change {
                                apply_native_window_appearance(
                                    &window,
                                    snap.surface_style,
                                    snap.appearance_mode,
                                );
                            }
                            if let Some(ref tray) = tray_handles {
                                tray.sync_from_snapshot(&snap);
                            }
                            if !is_live_preview {
                                push_state_to_webview(&webview, &snap);
                            }
                        }
                    }
                    Err(err) => {
                        eprintln!("MacMouse IPC parse error: {err} (payload: {raw})");
                    }
                },
                UserEvent::PollPermissions => {
                    let snapshot = {
                        if let Ok(mut ctrl) = controller.lock() {
                            ctrl.refresh_permissions_silent(&controller);
                            Some(ctrl.snapshot())
                        } else {
                            None
                        }
                    };
                    if let Some(snap) = snapshot {
                        sync_ui_and_tray(&snap);
                    }
                }
                UserEvent::Hotplug(devices) => {
                    let snapshot = {
                        if let Ok(mut ctrl) = controller.lock() {
                            ctrl.update_connected_devices(devices);
                            Some(ctrl.snapshot())
                        } else {
                            None
                        }
                    };
                    if let Some(snap) = snapshot {
                        sync_ui_and_tray(&snap);
                    }
                }
                UserEvent::Tester(ev) => {
                    if let Ok(json) = serde_json::to_string(&ev) {
                        let js = format!(
                            "window.__macmouseOnTesterEvent && window.__macmouseOnTesterEvent({json});"
                        );
                        let _ = webview.evaluate_script(&js);
                    }
                }
                UserEvent::PushState => {
                    if let Ok(ctrl) = controller.lock() {
                        sync_ui_and_tray(&ctrl.snapshot());
                    }
                }
                UserEvent::EmergencyBypassShortcut => {
                    let snapshot = {
                        if let Ok(mut ctrl) = controller.lock() {
                            ctrl.toggle_emergency_bypass_from_shortcut();
                            Some(ctrl.snapshot())
                        } else {
                            None
                        }
                    };
                    if let Some(snap) = snapshot {
                        sync_ui_and_tray(&snap);
                    }
                }
                UserEvent::DpiCycleTriggered => {
                    let snapshot = {
                        if let Ok(mut ctrl) = controller.lock() {
                            ctrl.cycle_dpi_stage();
                            Some(ctrl.snapshot())
                        } else {
                            None
                        }
                    };
                    if let Some(snap) = snapshot {
                        sync_ui_and_tray(&snap);
                    }
                }
            },
            _ => {}
        }
    });
}

fn setup_tray_icon(proxy: EventLoopProxy<UserEvent>, keep_in_menubar: bool) -> TrayHandles {
    let menu = Menu::new();
    let item_status = MenuItem::with_id("status", "MacMouse · Ready", false, None);
    let item_open = MenuItem::with_id("open", "Open MacMouse", true, None);
    let item_dpi = MenuItem::with_id("cycle_dpi", "Cycle DPI Stage", true, None);
    let item_bypass = CheckMenuItem::with_id(
        "toggle_bypass",
        "Pause Remapping (⌘⇧0)",
        true,
        false,
        None,
    );
    let item_menubar = CheckMenuItem::with_id(
        "toggle_menubar",
        "Keep Running in Menu Bar",
        true,
        keep_in_menubar,
        None,
    );
    let item_autostart = CheckMenuItem::with_id(
        "toggle_autostart",
        "Launch at Login",
        true,
        autostart::is_enabled(),
        None,
    );
    let item_quit = MenuItem::with_id("quit", "Quit MacMouse", true, None);

    let _ = menu.append_items(&[
        &item_status,
        &item_open,
        &PredefinedMenuItem::separator(),
        &item_dpi,
        &item_bypass,
        &PredefinedMenuItem::separator(),
        &item_menubar,
        &item_autostart,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]);

    MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
        let _ = proxy.send_event(UserEvent::TrayMenu(ev.id.0));
    }));

    let icon = build_template_mouse_tray_icon();
    let tray = match TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("MacMouse — Native macOS Mouse Utility")
        .with_icon(icon)
        .with_icon_as_template(true)
        .build()
    {
        Ok(t) => Some(t),
        Err(err) => {
            eprintln!("MacMouse tray icon init failed: {err}");
            None
        }
    };

    TrayHandles {
        _tray: tray,
        item_status,
        item_bypass,
        item_menubar,
        item_autostart,
    }
}

/// Draws a crisp 36×36 (@2x Retina -> 18pt) monochrome template mouse silhouette for the macOS Menu Bar
/// (macOS automatically tints template icons black/white to match Light & Dark menu bars).
fn build_template_mouse_tray_icon() -> Icon {
    let size = 36usize;
    let mut rgba = vec![0u8; size * size * 4];
    let cx = 17.5_f32;
    let cy = 17.5_f32;
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 - cx) / 9.8;
            let ny = (y as f32 - cy) / 13.6;
            // Bold squircle mouse body outline + top parting line + scroll wheel
            let r = (nx.abs().powf(2.4) + ny.abs().powf(2.4)).powf(1.0 / 2.4);
            let is_outline = (0.76..=1.02).contains(&r);
            let is_wheel = (16..=19).contains(&x) && (8..=15).contains(&y);
            let is_seam = (15..=16).contains(&y) && r <= 0.86 && !(15..=20).contains(&x);

            if is_outline || is_wheel || is_seam {
                let idx = (y * size + x) * 4;
                rgba[idx] = 255;
                rgba[idx + 1] = 255;
                rgba[idx + 2] = 255;
                rgba[idx + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).expect("valid template mouse tray icon")
}

/// Switches between Regular (Dock icon visible while window is open) and Accessory
/// (Menu Bar only, zero Dock clutter while running silently in the background).
fn set_macos_activation_policy(show_in_dock: bool) {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            // NSApplicationActivationPolicyRegular = 0, NSApplicationActivationPolicyAccessory = 1
            let policy: c_long = if show_in_dock { 0 } else { 1 };
            let _: Bool = msg_send![app, setActivationPolicy: policy];
        }
    }
}

fn activate_macos_app_foreground() {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
        }
    }
}

/// Polls TCC permissions every 1.2s for up to 60s after the user opens System Settings
/// so the UI flips to `Allowed` immediately when they toggle MacMouse ON side-by-side!
fn spawn_permission_watcher(proxy: EventLoopProxy<UserEvent>) {
    if PERM_WATCHER_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    std::thread::spawn(move || {
        let mut last_im = permissions::check_input_monitoring();
        let mut last_ax = permissions::check_accessibility();

        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            let im = permissions::check_input_monitoring();
            let ax = permissions::check_accessibility();
            if im != last_im || ax != last_ax {
                last_im = im;
                last_ax = ax;
                let _ = proxy.send_event(UserEvent::PollPermissions);
            }
            if im == AccessState::Granted && ax == AccessState::Granted {
                break;
            }
        }
        PERM_WATCHER_RUNNING.store(false, Ordering::SeqCst);
    });
}

fn relaunch_current_app() {
    let (bundle_path, _) = current_app_bundle_info();
    if bundle_path.ends_with(".app") {
        let _ = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("sleep 0.35 && open -n \"$1\"")
            .arg("sh")
            .arg(&bundle_path)
            .spawn();
    } else if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).spawn();
    }
}

fn push_state_to_webview(webview: &wry::WebView, snapshot: &UiStateSnapshot) {
    if let Ok(json) = serde_json::to_string(snapshot) {
        let js = format!("window.__macmouseOnState && window.__macmouseOnState({json});");
        let _ = webview.evaluate_script(&js);
    }
}

/// Installs a standard native macOS Menu Bar so `⌘Q` (Quit), `⌘W` (Close/Hide), `⌘H` (Hide),
/// `⌘M` (Minimize), and Edit shortcuts (`⌘C`/`⌘V`/`⌘A`) behave like a first-class Mac app.
fn install_macos_menu_bar() {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }

        let menubar_alloc: *mut AnyObject = msg_send![class!(NSMenu), alloc];
        let menubar: *mut AnyObject = msg_send![menubar_alloc, init];

        // 1. App Menu (MacMouse)
        let app_menu_item_alloc: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
        let app_menu_item: *mut AnyObject = msg_send![app_menu_item_alloc, init];
        let app_title = NSString::from_str("MacMouse");
        let app_menu_alloc: *mut AnyObject = msg_send![class!(NSMenu), alloc];
        let app_menu: *mut AnyObject = msg_send![app_menu_alloc, initWithTitle: &*app_title];

        add_menu_item(app_menu, "Hide MacMouse", sel!(hide:), "h");
        add_menu_item(app_menu, "Show All", sel!(unhideAllApplications:), "");
        let sep: *mut AnyObject = msg_send![class!(NSMenuItem), separatorItem];
        let _: () = msg_send![app_menu, addItem: sep];
        add_menu_item(app_menu, "Quit MacMouse", sel!(terminate:), "q");

        let _: () = msg_send![app_menu_item, setSubmenu: app_menu];
        let _: () = msg_send![menubar, addItem: app_menu_item];

        // 2. Edit Menu (enables standard copy/paste/select-all inside WebView)
        let edit_item_alloc: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
        let edit_item: *mut AnyObject = msg_send![edit_item_alloc, init];
        let edit_title = NSString::from_str("Edit");
        let edit_menu_alloc: *mut AnyObject = msg_send![class!(NSMenu), alloc];
        let edit_menu: *mut AnyObject = msg_send![edit_menu_alloc, initWithTitle: &*edit_title];

        add_menu_item(edit_menu, "Cut", sel!(cut:), "x");
        add_menu_item(edit_menu, "Copy", sel!(copy:), "c");
        add_menu_item(edit_menu, "Paste", sel!(paste:), "v");
        add_menu_item(edit_menu, "Select All", sel!(selectAll:), "a");

        let _: () = msg_send![edit_item, setSubmenu: edit_menu];
        let _: () = msg_send![menubar, addItem: edit_item];

        // 3. Window Menu
        let win_item_alloc: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
        let win_item: *mut AnyObject = msg_send![win_item_alloc, init];
        let win_title = NSString::from_str("Window");
        let win_menu_alloc: *mut AnyObject = msg_send![class!(NSMenu), alloc];
        let win_menu: *mut AnyObject = msg_send![win_menu_alloc, initWithTitle: &*win_title];

        add_menu_item(win_menu, "Minimize", sel!(performMiniaturize:), "m");
        add_menu_item(win_menu, "Close Window", sel!(performClose:), "w");

        let _: () = msg_send![win_item, setSubmenu: win_menu];
        let _: () = msg_send![menubar, addItem: win_item];

        let _: () = msg_send![app, setMainMenu: menubar];
    }
}

unsafe fn add_menu_item(menu: *mut AnyObject, title: &str, action: objc2::runtime::Sel, key: &str) {
    let t = NSString::from_str(title);
    let k = NSString::from_str(key);
    let item_alloc: *mut AnyObject = msg_send![class!(NSMenuItem), alloc];
    let item: *mut AnyObject =
        msg_send![item_alloc, initWithTitle: &*t, action: action, keyEquivalent: &*k];
    if !item.is_null() {
        let _: () = msg_send![menu, addItem: item];
    }
}

fn install_native_frosted_backdrop(
    window: &tao::window::Window,
    surface: SurfaceStyle,
    appearance: AppearanceMode,
) {
    unsafe {
        let ns_win_ptr = window.ns_window() as *mut NSWindow;
        if ns_win_ptr.is_null() {
            return;
        }
        let ns_window: &NSWindow = &*ns_win_ptr;
        ns_window.setOpaque(false);
        ns_window.setBackgroundColor(Some(&NSColor::clearColor()));

        let Some(content_view) = ns_window.contentView() else {
            return;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let bounds = content_view.bounds();
        let alloc = mtm.alloc::<NSVisualEffectView>();
        let effect_view: Retained<NSVisualEffectView> =
            NSVisualEffectView::initWithFrame(alloc, bounds);
        effect_view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        effect_view.setState(NSVisualEffectState::Active);
        effect_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::NSViewWidthSizable
                | NSAutoresizingMaskOptions::NSViewHeightSizable,
        );
        EFFECT_VIEW_PTR.store(Retained::as_ptr(&effect_view) as usize, Ordering::SeqCst);

        let effect_as_view: &NSView = &effect_view;
        content_view.addSubview_positioned_relativeTo(
            effect_as_view,
            NSWindowOrderingMode::NSWindowBelow,
            None,
        );
    }
    apply_native_window_appearance(window, surface, appearance);
}

fn apply_native_window_appearance(
    window: &tao::window::Window,
    surface: SurfaceStyle,
    appearance: AppearanceMode,
) {
    unsafe {
        let ns_win = window.ns_window() as *mut AnyObject;
        if !ns_win.is_null() {
            match appearance {
                AppearanceMode::Auto => {
                    let nil: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![ns_win, setAppearance: nil];
                }
                AppearanceMode::Light => {
                    let name = NSString::from_str("NSAppearanceNameVibrantLight");
                    let ap: *mut AnyObject =
                        msg_send![class!(NSAppearance), appearanceNamed: &*name];
                    if !ap.is_null() {
                        let _: () = msg_send![ns_win, setAppearance: ap];
                    }
                }
                AppearanceMode::Dark => {
                    let name = NSString::from_str("NSAppearanceNameVibrantDark");
                    let ap: *mut AnyObject =
                        msg_send![class!(NSAppearance), appearanceNamed: &*name];
                    if !ap.is_null() {
                        let _: () = msg_send![ns_win, setAppearance: ap];
                    }
                }
            }
        }

        let vev_ptr = EFFECT_VIEW_PTR.load(Ordering::SeqCst) as *const NSVisualEffectView;
        if !vev_ptr.is_null() {
            let vev = &*vev_ptr;
            let mat = match surface {
                SurfaceStyle::Liquid => NSVisualEffectMaterial::HUDWindow,
                SurfaceStyle::Frosted => NSVisualEffectMaterial::Sidebar,
            };
            vev.setMaterial(mat);
        }
    }
}

fn force_embedded_webview_transparent(window: &tao::window::Window) {
    unsafe {
        let ns_win = window.ns_window() as *mut AnyObject;
        if ns_win.is_null() {
            return;
        }
        let content_view: *mut AnyObject = msg_send![ns_win, contentView];
        if content_view.is_null() {
            return;
        }
        let subviews: *mut AnyObject = msg_send![content_view, subviews];
        if subviews.is_null() {
            return;
        }
        let enumerator: *mut AnyObject = msg_send![subviews, objectEnumerator];
        let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
        let false_num: *mut AnyObject = msg_send![class!(NSNumber), numberWithBool: Bool::NO];
        let key_str = NSString::from_str("drawsBackground");

        while !enumerator.is_null() {
            let sub: *mut AnyObject = msg_send![enumerator, nextObject];
            if sub.is_null() {
                break;
            }
            let responds_under: Bool =
                msg_send![sub, respondsToSelector: sel!(setUnderPageBackgroundColor:)];
            if responds_under.as_bool() {
                let _: () = msg_send![sub, setUnderPageBackgroundColor: clear];
                let _: () = msg_send![sub, setValue: false_num, forKey: &*key_str];
                let _: () = msg_send![sub, setWantsLayer: Bool::YES];
                let layer: *mut AnyObject = msg_send![sub, layer];
                if !layer.is_null() {
                    let cg_clear: *mut AnyObject = msg_send![clear, CGColor];
                    let _: () = msg_send![layer, setBackgroundColor: cg_clear];
                    let _: () = msg_send![layer, setOpaque: Bool::NO];
                }
            }
        }
    }
}
