//! Central Rust controller coordinating HID detection, settings persistence,
//! macOS HID/CFPreferences application, event tap remapping/scrolling, and UI state snapshots.

use crate::macos::autostart;
use crate::macos::event_tap::{ActiveTapConfig, EventTapEngine};
use crate::macos::hid::{self, RawHidButtonEvent, RawHidButtonListener};
use crate::macos::permissions::{self, SystemSettingsPane};
use crate::macos::settings::{self, ApplySettingReport, SettingScope, SystemMouseSnapshot};
use crate::mapping;
use crate::model::{
    AccessState, AppConfig, AppearanceMode, ButtonAction, ButtonLayout, CustomShortcut, DeviceKind,
    DeviceProfile, MouseDevice, PermissionStatus, SecondaryClickMode, SurfaceStyle, SwipePagesMode,
    TesterButtonEvent, TrackpadInfo, TrackpadSettings, WheelDirection,
};
use crate::storage::SettingsStore;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Complete state payload sent from Rust to the UI whenever anything changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiStateSnapshot {
    pub devices: Vec<MouseDevice>,
    pub selected_device_id: String,
    pub profile: DeviceProfile,
    pub shared_accessibility: crate::model::AccessibilitySettings,
    pub trackpad: TrackpadSettings,
    pub trackpad_info: TrackpadInfo,
    pub system_snapshot: SystemMouseSnapshot,
    pub permissions: PermissionStatus,
    pub tester_observing: bool,
    pub calibrating_slot: Option<String>,
    pub last_feedback: String,
    pub last_report: Option<ApplySettingReport>,
    pub settings_path: String,
    pub app_bundle_path: String,
    pub app_display_target: String,
    pub macos_min_version: String,
    pub surface_style: SurfaceStyle,
    pub appearance_mode: AppearanceMode,
    pub glass_opacity: u8,
    pub keep_running_in_menubar: bool,
    pub launch_at_login: bool,
}

fn default_true() -> bool {
    true
}

/// Commands invoked by the UI over the wry IPC bridge.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
pub enum UiCommand {
    GetState,
    SelectDevice {
        device_id: String,
    },
    SetSurfaceStyle {
        style: SurfaceStyle,
    },
    SetAppearanceMode {
        mode: AppearanceMode,
    },
    SetGlassOpacity {
        opacity: u8,
        #[serde(default = "default_true")]
        commit: bool,
    },
    SetKeepRunningInMenubar {
        enabled: bool,
    },
    SetLaunchAtLogin {
        enabled: bool,
    },
    CloseWindow,
    RevealSettingsFile,
    RevealAppBundle,
    CycleDpiNow,
    QuitApp,
    RelaunchApp,
    SetPointer {
        key: String,
        value: serde_json::Value,
        #[serde(default = "default_true")]
        commit: bool,
    },
    SetScroll {
        key: String,
        value: serde_json::Value,
        #[serde(default = "default_true")]
        commit: bool,
    },
    SetGesture {
        key: String,
        value: serde_json::Value,
    },
    SetAccessibility {
        key: String,
        value: serde_json::Value,
        #[serde(default = "default_true")]
        commit: bool,
    },
    SetTrackpad {
        key: String,
        value: serde_json::Value,
        #[serde(default = "default_true")]
        commit: bool,
    },
    SetButtonLayout { count: usize },
    SetButtonAction { slot: String, action: ButtonAction },
    SetCustomShortcut { slot: String, shortcut: CustomShortcut },
    SetButtonRemapping { enabled: bool },
    StartCalibration { slot: String },
    CancelCalibration,
    ResetCalibration,
    SetTesterObserving { observing: bool },
    ReportWindowButton { dom_button: i32, pressed: bool },
    ResetSection { section: String },
    ToggleEmergencyBypass { bypassed: bool },
    RecoverSafeDefaults,
    RequestInputMonitoring,
    RequestAccessibility,
    RefreshPermissions,
    OpenSystemSettings { pane: String },
    DragWindow,
}

pub struct AppController {
    store: SettingsStore,
    config: AppConfig,
    connected_mice: Vec<MouseDevice>,
    simulated_mice: Vec<MouseDevice>,
    trackpad_info: TrackpadInfo,
    selected_device_id: String,
    system_snapshot: SystemMouseSnapshot,
    calibrating_slot: Option<String>,
    last_feedback: String,
    last_report: Option<ApplySettingReport>,
    event_tap: EventTapEngine,
    hid_listener: Option<RawHidButtonListener>,
    tester_event_sink: Option<Arc<dyn Fn(TesterButtonEvent) + Send + Sync>>,
    state_changed_sink: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl AppController {
    pub fn new(
        store: SettingsStore,
        on_recovery_shortcut: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let mut config = store.load();
        let connected_mice = hid::enumerate_connected_mice();
        let simulated_mice = hid::simulated_preview_devices();
        let trackpad_info = hid::detect_trackpad();

        // Prefer the previously selected device if still available; otherwise first real connected mouse;
        // otherwise simulated Magic Mouse preview so the UI is immediately explorable.
        let selected_device_id = select_initial_device_id(
            config.last_selected_device_id.as_deref(),
            &connected_mice,
            &simulated_mice,
        );

        let initial_device = find_device(&connected_mice, &simulated_mice, &selected_device_id).cloned();
        let system_snapshot = settings::read_system_snapshot(initial_device.as_ref());

        // Seed shared accessibility from live macOS snapshot for fields macOS reports.
        config.shared_accessibility.double_click_speed = system_snapshot.double_click_speed;
        config.shared_accessibility.spring_loading = system_snapshot.spring_loading;
        config.shared_accessibility.spring_loading_speed = system_snapshot.spring_loading_speed;
        config.shared_accessibility.ignore_built_in_trackpad =
            system_snapshot.ignore_trackpad_readonly;
        config.shared_accessibility.mouse_keys = system_snapshot.mouse_keys_readonly;

        // When a physical MacBook Trackpad or Magic Trackpad is present, mirror its live macOS state.
        if trackpad_info.detected {
            config.trackpad.tap_to_click = system_snapshot.trackpad_tap_to_click;
            config.trackpad.two_finger_secondary_click =
                system_snapshot.trackpad_two_finger_right_click;
            config.trackpad.tracking_speed = system_snapshot.trackpad_speed;
        }

        // Ensure profile exists for the selected device, seeding defaults from live macOS where new.
        if let Some(dev) = &initial_device {
            if !config.devices.contains_key(&dev.id) {
                let profile = SettingsStore::ensure_device_profile(&mut config, &dev.id, &dev.name);
                if !dev.is_simulated {
                    profile.pointer.tracking_speed = system_snapshot.tracking_speed;
                    profile.pointer.pointer_acceleration = system_snapshot.pointer_acceleration;
                    profile.pointer.secondary_click = system_snapshot.secondary_click;
                    profile.pointer.smart_zoom = system_snapshot.magic_smart_zoom;
                    profile.scroll.scroll_speed = system_snapshot.scroll_speed;
                    profile.scroll.natural_scrolling = system_snapshot.natural_scrolling;
                    profile.scroll.mouse_scroll = system_snapshot.magic_mouse_scroll;
                    profile.scroll.inertia = system_snapshot.magic_scroll_inertia;
                    profile.gestures.swipe_pages = system_snapshot.magic_swipe_pages;
                    profile.gestures.swipe_full_screen_apps =
                        system_snapshot.magic_swipe_full_screen;
                    profile.gestures.mission_control = system_snapshot.magic_mission_control;
                }
            }
        }

        let event_tap = EventTapEngine::new(on_recovery_shortcut);

        let controller = Self {
            store,
            config,
            connected_mice,
            simulated_mice,
            trackpad_info,
            selected_device_id,
            system_snapshot,
            calibrating_slot: None,
            last_feedback: String::new(),
            last_report: None,
            event_tap,
            hid_listener: None,
            tester_event_sink: None,
            state_changed_sink: None,
        };

        controller.sync_event_tap_config();
        controller
    }

    pub fn set_sinks(
        &mut self,
        tester_sink: Arc<dyn Fn(TesterButtonEvent) + Send + Sync>,
        state_sink: Arc<dyn Fn() + Send + Sync>,
        dpi_cycle_sink: Arc<dyn Fn() + Send + Sync>,
    ) {
        self.tester_event_sink = Some(tester_sink);
        self.state_changed_sink = Some(state_sink);
        self.event_tap.set_dpi_cycle_callback(dpi_cycle_sink);
    }

    /// Starts raw HID button listening ONLY if Input Monitoring is ALREADY granted (never prompts).
    pub fn try_start_hid_listener_if_permitted(&mut self, shared_self: &Arc<Mutex<Self>>) {
        if self.hid_listener.is_some() {
            return;
        }
        if permissions::check_input_monitoring() != AccessState::Granted {
            return;
        }
        let weak = Arc::downgrade(shared_self);
        match RawHidButtonListener::start_if_permitted(move |raw_ev| {
            if let Some(ctrl_arc) = weak.upgrade() {
                if let Ok(mut ctrl) = ctrl_arc.lock() {
                    ctrl.handle_raw_hid_button(raw_ev);
                }
            }
        }) {
            Ok(Some(listener)) => {
                self.hid_listener = Some(listener);
            }
            Ok(None) => {}
            Err(err) => {
                self.last_feedback = format!("Raw HID listener unavailable: {err}");
            }
        }
    }

    pub fn update_connected_devices(&mut self, new_devices: Vec<MouseDevice>) {
        let prev_selected = self.selected_device_id.clone();
        let prev_was_connected = self.connected_mice.iter().any(|d| d.id == prev_selected);
        self.connected_mice = new_devices;

        // If a real mouse was newly plugged in while we were only showing simulated fallback,
        // or if the previously selected real mouse was unplugged, pick cleanly.
        let still_exists =
            find_device(&self.connected_mice, &self.simulated_mice, &prev_selected).is_some();
        if !still_exists {
            self.selected_device_id =
                select_initial_device_id(None, &self.connected_mice, &self.simulated_mice);
            if prev_was_connected {
                self.last_feedback =
                    "Previously selected mouse disconnected; switched to available device."
                        .to_string();
            }
        } else if !prev_was_connected && self.selected_device_id.starts_with("sim:") {
            if let Some(first_real) = self.connected_mice.first() {
                self.selected_device_id = first_real.id.clone();
                self.last_feedback = format!("Connected: {}", first_real.name);
            }
        }

        let dev = self.selected_device().cloned();
        if let Some(d) = &dev {
            SettingsStore::ensure_device_profile(&mut self.config, &d.id, &d.name);
        }
        self.trackpad_info = hid::detect_trackpad();
        self.system_snapshot = settings::read_system_snapshot(dev.as_ref());
        self.sync_event_tap_config();
    }

    pub fn selected_device(&self) -> Option<&MouseDevice> {
        find_device(&self.connected_mice, &self.simulated_mice, &self.selected_device_id)
    }

    pub fn all_devices(&self) -> Vec<MouseDevice> {
        let mut all = Vec::with_capacity(self.connected_mice.len() + self.simulated_mice.len());
        all.extend(self.connected_mice.iter().cloned());
        all.extend(self.simulated_mice.iter().cloned());
        all
    }

    pub fn snapshot(&self) -> UiStateSnapshot {
        let devices = self.all_devices();
        let profile = self
            .config
            .devices
            .get(&self.selected_device_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut p = DeviceProfile::default();
                if let Some(d) = self.selected_device() {
                    p.device_name = d.name.clone();
                }
                p
            });

        let perms = permissions::current_permission_status(
            self.event_tap.is_active(),
            self.hid_listener.as_ref().is_some_and(|l| l.is_active()),
            self.event_tap.is_emergency_bypass(),
        );

        let (app_bundle_path, app_display_target) = current_app_bundle_info();

        UiStateSnapshot {
            devices,
            selected_device_id: self.selected_device_id.clone(),
            profile,
            shared_accessibility: self.config.shared_accessibility.clone(),
            trackpad: self.config.trackpad.clone(),
            trackpad_info: self.trackpad_info.clone(),
            system_snapshot: self.system_snapshot.clone(),
            permissions: perms,
            tester_observing: self.event_tap.is_tester_observing(),
            calibrating_slot: self.calibrating_slot.clone(),
            last_feedback: self.last_feedback.clone(),
            last_report: self.last_report.clone(),
            settings_path: self.store.path().display().to_string(),
            app_bundle_path,
            app_display_target,
            macos_min_version: "macOS 13.0 Ventura (macOS 14.0+ for native linear acceleration)".to_string(),
            surface_style: self.config.surface_style,
            appearance_mode: self.config.appearance_mode,
            glass_opacity: self.config.glass_opacity,
            keep_running_in_menubar: self.config.keep_running_in_menubar,
            launch_at_login: autostart::is_enabled(),
        }
    }

    pub fn keep_running_in_menubar(&self) -> bool {
        self.config.keep_running_in_menubar
    }

    pub fn set_keep_running_in_menubar(&mut self, enabled: bool) {
        self.config.keep_running_in_menubar = enabled;
        self.save_config();
        self.last_feedback = if enabled {
            "Menu Bar background mode enabled — closing the window keeps remapping and scroll transforms active.".to_string()
        } else {
            "Menu Bar background mode disabled — closing the window will quit MacMouse.".to_string()
        };
    }

    pub fn set_launch_at_login(&mut self, enabled: bool) {
        match autostart::set_enabled(enabled) {
            Ok(()) => {
                self.last_feedback = if enabled {
                    "Launch at Login enabled — MacMouse will start silently in the Menu Bar.".to_string()
                } else {
                    "Launch at Login disabled.".to_string()
                };
            }
            Err(err) => {
                self.last_feedback = format!("Launch at Login error: {err}");
            }
        }
    }

    pub fn set_tester_observing_state(&mut self, observing: bool) {
        self.event_tap.set_tester_observing(observing);
        if !observing {
            self.calibrating_slot = None;
        }
    }

    pub fn handle_command(
        &mut self,
        cmd: UiCommand,
        shared_self: &Arc<Mutex<Self>>,
    ) -> UiStateSnapshot {
        match cmd {
            UiCommand::GetState => {
                self.refresh_permissions_internal(shared_self);
            }
            UiCommand::SelectDevice { device_id } => {
                if let Some(dev) =
                    find_device(&self.connected_mice, &self.simulated_mice, &device_id).cloned()
                {
                    self.selected_device_id = dev.id.clone();
                    self.config.last_selected_device_id = Some(dev.id.clone());
                    self.calibrating_slot = None;
                    let is_new = !self.config.devices.contains_key(&dev.id);
                    self.system_snapshot = settings::read_system_snapshot(Some(&dev));
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    if is_new && !dev.is_simulated {
                        profile.pointer.tracking_speed = self.system_snapshot.tracking_speed;
                        profile.pointer.pointer_acceleration =
                            self.system_snapshot.pointer_acceleration;
                        profile.pointer.secondary_click = self.system_snapshot.secondary_click;
                        profile.scroll.scroll_speed = self.system_snapshot.scroll_speed;
                        profile.scroll.natural_scrolling = self.system_snapshot.natural_scrolling;
                    }
                    self.save_config();
                    self.sync_event_tap_config();
                    self.last_feedback = format!("Selected {}", dev.name);
                }
            }
            UiCommand::SetSurfaceStyle { style } => {
                self.config.surface_style = style;
                self.save_config();
                self.last_feedback = match style {
                    SurfaceStyle::Liquid => "Switched to Liquid Glass theme.".to_string(),
                    SurfaceStyle::Frosted => "Switched to Frosted Glass theme.".to_string(),
                };
            }
            UiCommand::SetAppearanceMode { mode } => {
                self.config.appearance_mode = mode;
                self.save_config();
                self.last_feedback = match mode {
                    AppearanceMode::Auto => "Appearance set to Auto (follows macOS).".to_string(),
                    AppearanceMode::Light => "Appearance set to Light.".to_string(),
                    AppearanceMode::Dark => "Appearance set to Dark.".to_string(),
                };
            }
            UiCommand::SetGlassOpacity { opacity, commit } => {
                self.config.glass_opacity = opacity.clamp(15, 100);
                if commit {
                    self.save_config();
                    self.last_feedback = format!("Glass opacity set to {}%.", self.config.glass_opacity);
                }
            }
            UiCommand::SetKeepRunningInMenubar { enabled } => {
                self.set_keep_running_in_menubar(enabled);
            }
            UiCommand::SetLaunchAtLogin { enabled } => {
                self.set_launch_at_login(enabled);
            }
            UiCommand::CloseWindow => {}
            UiCommand::RevealSettingsFile => {
                let path = self.store.path().to_path_buf();
                if !path.exists() {
                    self.save_config();
                }
                let res = std::process::Command::new("/usr/bin/open")
                    .arg("-R")
                    .arg(&path)
                    .status();
                self.last_feedback = match res {
                    Ok(s) if s.success() => "Revealed settings.json in Finder.".to_string(),
                    _ => format!("Settings stored at {}", path.display()),
                };
            }
            UiCommand::RevealAppBundle => {
                let (bundle_path, label) = current_app_bundle_info();
                let res = std::process::Command::new("/usr/bin/open")
                    .arg("-R")
                    .arg(&bundle_path)
                    .status();
                self.last_feedback = match res {
                    Ok(s) if s.success() => format!("Revealed {label} in Finder — drag it into System Settings or select it with '+'."),
                    _ => format!("App location: {bundle_path}"),
                };
            }
            UiCommand::CycleDpiNow => {
                self.cycle_dpi_stage();
            }
            UiCommand::QuitApp | UiCommand::RelaunchApp => {}
            UiCommand::SetPointer { key, value, commit } => {
                if let Some(dev) = self.selected_device().cloned() {
                    let mut needs_tap_for_pacing = false;
                    let pointer_clone = {
                        let profile = SettingsStore::ensure_device_profile(
                            &mut self.config,
                            &dev.id,
                            &dev.name,
                        );
                        match key.as_str() {
                            "tracking" => {
                                if let Some(n) = value.as_u64() {
                                    profile.pointer.tracking_speed = (n as u8).clamp(1, 10);
                                }
                            }
                            "acceleration" => {
                                if let Some(b) = value.as_bool() {
                                    profile.pointer.pointer_acceleration = b;
                                }
                            }
                            "dpi" => {
                                if dev.capabilities.hardware_dpi {
                                    if let Some(s) = value.as_str() {
                                        if let Some(dpi_num) = crate::sensor::parse_dpi_label(s) {
                                            profile.pointer.target_dpi = dpi_num;
                                            profile.pointer.dpi_preset = format!("{dpi_num} DPI");
                                        }
                                    } else if let Some(n) = value.as_u64() {
                                        let dpi_num = (n as u32).clamp(200, 6400);
                                        profile.pointer.target_dpi = dpi_num;
                                        profile.pointer.dpi_preset = format!("{dpi_num} DPI");
                                    }
                                }
                            }
                            "targetDpi" => {
                                if dev.capabilities.hardware_dpi {
                                    if let Some(n) = value.as_u64() {
                                        let dpi_num = (n as u32).clamp(200, 6400);
                                        profile.pointer.target_dpi = dpi_num;
                                        profile.pointer.dpi_preset = format!("{dpi_num} DPI");
                                    }
                                }
                            }
                            "baseHardwareDpi" => {
                                if let Some(n) = value.as_u64() {
                                    profile.pointer.base_hardware_dpi = (n as u32).clamp(200, 16000);
                                } else if let Some(s) = value.as_str() {
                                    if let Some(dpi_num) = crate::sensor::parse_dpi_label(s) {
                                        profile.pointer.base_hardware_dpi = dpi_num;
                                    }
                                }
                            }
                            "polling" => {
                                if dev.capabilities.hardware_polling_rate {
                                    let ceiling = dev.sensor.hardware_polling_hz.unwrap_or(1000);
                                    let parsed = value
                                        .as_u64()
                                        .map(|v| v as u32)
                                        .or_else(|| value.as_str().and_then(crate::sensor::parse_polling_hz));
                                    if let Some(req_hz) = parsed {
                                        let hz = crate::sensor::clamp_polling_to_ceiling(req_hz, ceiling);
                                        profile.pointer.polling_rate_hz = hz;
                                        profile.pointer.polling_rate = format!("{hz} Hz");
                                        if hz < ceiling {
                                            needs_tap_for_pacing = true;
                                        }
                                    }
                                }
                            }
                            "secondary" => {
                                if let Ok(mode) = serde_json::from_value::<SecondaryClickMode>(value)
                                {
                                    profile.pointer.secondary_click = mode;
                                }
                            }
                            "zoom" => {
                                if let Some(b) = value.as_bool() {
                                    profile.pointer.smart_zoom = b;
                                }
                            }
                            _ => {}
                        }
                        profile.pointer.clone()
                    };
                    if needs_tap_for_pacing && !dev.is_simulated {
                        self.ensure_event_tap_with_prompt_if_needed();
                    }
                    self.sync_event_tap_config();
                    let report = settings::apply_pointer_setting(&dev, &key, &pointer_clone);
                    self.last_feedback = report.message.clone();
                    self.last_report = Some(report);
                    if commit {
                        self.save_config();
                    }
                }
            }
            UiCommand::SetScroll { key, value, commit } => {
                if let Some(dev) = self.selected_device().cloned() {
                    let mut requested_live_transform = false;
                    let scroll_clone = {
                        let profile = SettingsStore::ensure_device_profile(
                            &mut self.config,
                            &dev.id,
                            &dev.name,
                        );
                        match key.as_str() {
                            "mouseScroll" => {
                                if let Some(b) = value.as_bool() {
                                    profile.scroll.mouse_scroll = b;
                                }
                            }
                            "natural" => {
                                if let Some(b) = value.as_bool() {
                                    profile.scroll.natural_scrolling = b;
                                }
                            }
                            "verticalDirection" => {
                                if let Ok(dir) = serde_json::from_value::<WheelDirection>(value) {
                                    profile.scroll.vertical_direction = dir;
                                }
                            }
                            "horizontalDirection" => {
                                if let Ok(dir) = serde_json::from_value::<WheelDirection>(value) {
                                    profile.scroll.horizontal_direction = dir;
                                }
                            }
                            "swapAxes" => {
                                if let Some(b) = value.as_bool() {
                                    profile.scroll.swap_axes = b;
                                }
                            }
                            "scrollSpeed" => {
                                if let Some(n) = value.as_u64() {
                                    profile.scroll.scroll_speed = (n as u8).clamp(1, 10);
                                }
                            }
                            "verticalSpeed" => {
                                if let Some(n) = value.as_u64() {
                                    profile.scroll.vertical_speed = (n as u8).clamp(1, 10);
                                }
                            }
                            "horizontalSpeed" => {
                                if let Some(n) = value.as_u64() {
                                    profile.scroll.horizontal_speed = (n as u8).clamp(1, 10);
                                }
                            }
                            "inertia" => {
                                if let Some(b) = value.as_bool() {
                                    profile.scroll.inertia = b;
                                }
                            }
                            "enableCustomScrollTransform" => {
                                if let Some(b) = value.as_bool() {
                                    profile.scroll.enable_custom_scroll_transform = b;
                                    requested_live_transform = b;
                                }
                            }
                            "preserveTrackpadScroll" => {
                                if let Some(b) = value.as_bool() {
                                    profile.scroll.preserve_trackpad_scroll = b;
                                }
                            }
                            _ => {}
                        }
                        profile.scroll.clone()
                    };

                    if requested_live_transform && !dev.is_simulated {
                        self.ensure_event_tap_with_prompt_if_needed();
                    }
                    self.sync_event_tap_config();
                    let report = settings::apply_scroll_setting(
                        &dev,
                        &key,
                        &scroll_clone,
                        self.event_tap.is_active(),
                    );
                    self.last_feedback = report.message.clone();
                    self.last_report = Some(report);
                    if commit {
                        self.save_config();
                    }
                }
            }
            UiCommand::SetGesture { key, value } => {
                if let Some(dev) = self.selected_device().cloned() {
                    let gestures_clone = {
                        let profile = SettingsStore::ensure_device_profile(
                            &mut self.config,
                            &dev.id,
                            &dev.name,
                        );
                        match key.as_str() {
                            "pages" => {
                                if let Ok(mode) = serde_json::from_value::<SwipePagesMode>(value) {
                                    profile.gestures.swipe_pages = mode;
                                }
                            }
                            "fullScreen" => {
                                if let Some(b) = value.as_bool() {
                                    profile.gestures.swipe_full_screen_apps = b;
                                }
                            }
                            "mission" => {
                                if let Some(b) = value.as_bool() {
                                    profile.gestures.mission_control = b;
                                }
                            }
                            _ => {}
                        }
                        profile.gestures.clone()
                    };
                    let report = settings::apply_gesture_setting(&dev, &key, &gestures_clone);
                    self.last_feedback = report.message.clone();
                    self.last_report = Some(report);
                    self.save_config();
                }
            }
            UiCommand::SetAccessibility { key, value, commit } => {
                match key.as_str() {
                    "doubleClick" => {
                        if let Some(n) = value.as_u64() {
                            self.config.shared_accessibility.double_click_speed =
                                (n as u8).clamp(1, 10);
                        }
                    }
                    "spring" => {
                        if let Some(b) = value.as_bool() {
                            self.config.shared_accessibility.spring_loading = b;
                        }
                    }
                    "springSpeed" => {
                        if let Some(n) = value.as_u64() {
                            self.config.shared_accessibility.spring_loading_speed =
                                (n as u8).clamp(1, 10);
                        }
                    }
                    _ => {}
                }
                let report =
                    settings::apply_accessibility_setting(&key, &self.config.shared_accessibility);
                self.last_feedback = report.message.clone();
                self.last_report = Some(report);
                if commit {
                    self.save_config();
                }
            }
            UiCommand::SetTrackpad { key, value, commit } => {
                match key.as_str() {
                    "tapToClick" => {
                        if let Some(b) = value.as_bool() {
                            self.config.trackpad.tap_to_click = b;
                        }
                    }
                    "twoFingerRightClick" => {
                        if let Some(b) = value.as_bool() {
                            self.config.trackpad.two_finger_secondary_click = b;
                        }
                    }
                    "trackpadSpeed" => {
                        if let Some(n) = value.as_u64() {
                            self.config.trackpad.tracking_speed = (n as u8).clamp(1, 10);
                        }
                    }
                    _ => {}
                }
                let report = settings::apply_trackpad_setting(
                    &key,
                    &self.config.trackpad,
                    &self.trackpad_info,
                );
                self.last_feedback = report.message.clone();
                self.last_report = Some(report);
                if commit {
                    self.save_config();
                }
            }
            UiCommand::SetButtonLayout { count } => {
                if let Some(dev) = self.selected_device().cloned() {
                    let layout = ButtonLayout::from_count(count);
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    profile.buttons.active_layout = layout;
                    profile.buttons.current_assignments_mut();
                    self.calibrating_slot = None;
                    self.save_config();
                    self.sync_event_tap_config();
                    self.last_feedback = format!(
                        "Switched {} to {}-side-button layout (saved per device and layout).",
                        dev.name,
                        layout.count()
                    );
                }
            }
            UiCommand::SetButtonAction { slot, action } => {
                if let Some(dev) = self.selected_device().cloned() {
                    if action == ButtonAction::CycleDpi && !dev.capabilities.hardware_dpi {
                        self.last_feedback = "Cycle DPI levels is unavailable because this mouse does not support hardware DPI presets in v1.".to_string();
                        self.last_report = Some(ApplySettingReport {
                            applied_live: false,
                            persisted: false,
                            scope: SettingScope::Unsupported,
                            requires_system_settings: false,
                            message: self.last_feedback.clone(),
                        });
                    } else {
                        let profile = SettingsStore::ensure_device_profile(
                            &mut self.config,
                            &dev.id,
                            &dev.name,
                        );
                        profile
                            .buttons
                            .current_assignments_mut()
                            .actions
                            .insert(slot.clone(), action);
                        self.save_config();
                        self.sync_event_tap_config();
                        self.last_feedback = format!("Saved {slot} → {:?} for {}.", action, dev.name);
                    }
                }
            }
            UiCommand::SetCustomShortcut { slot, shortcut } => {
                if let Some(dev) = self.selected_device().cloned() {
                    let display = shortcut.display.clone();
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    let assignments = profile.buttons.current_assignments_mut();
                    assignments
                        .actions
                        .insert(slot.clone(), ButtonAction::CustomShortcut);
                    assignments
                        .custom_shortcuts
                        .insert(slot.clone(), shortcut);
                    self.save_config();
                    self.sync_event_tap_config();
                    self.last_feedback =
                        format!("Saved custom shortcut {display} on {slot} for {}.", dev.name);
                }
            }
            UiCommand::SetButtonRemapping { enabled } => {
                if let Some(dev) = self.selected_device().cloned() {
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    profile.buttons.remapping_enabled = enabled;
                    if enabled {
                        self.event_tap.set_emergency_bypass(false);
                    }
                    self.save_config();
                    if enabled && !dev.is_simulated {
                        self.ensure_event_tap_with_prompt_if_needed();
                    }
                    self.sync_event_tap_config();
                    self.last_feedback = if !enabled {
                        "Live button remapping turned off.".to_string()
                    } else if dev.is_simulated {
                        "Simulated remapping enabled (no physical mouse intercepted).".to_string()
                    } else if self.event_tap.is_active() {
                        "Live button remapping active. Press Cmd+Shift+0 or Cmd+Option+Shift+Delete anytime to bypass.".to_string()
                    } else {
                        "Remapping saved, awaiting Accessibility permission in System Settings → Privacy & Security → Accessibility.".to_string()
                    };
                }
            }
            UiCommand::StartCalibration { slot } => {
                self.calibrating_slot = Some(slot.clone());
                self.event_tap.set_tester_observing(true);
                self.last_feedback = format!(
                    "Calibrating {slot}: press the physical mouse button on the tester pad (Esc to cancel)."
                );
            }
            UiCommand::CancelCalibration => {
                self.calibrating_slot = None;
                self.last_feedback = "Calibration cancelled.".to_string();
            }
            UiCommand::ResetCalibration => {
                if let Some(dev) = self.selected_device().cloned() {
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    profile.buttons.calibration = crate::model::CalibrationMap::standard_defaults();
                    self.calibrating_slot = None;
                    self.save_config();
                    self.sync_event_tap_config();
                    self.last_feedback =
                        "Restored standard wheel/Back/Forward button calibration.".to_string();
                }
            }
            UiCommand::SetTesterObserving { observing } => {
                self.event_tap.set_tester_observing(observing);
                if !observing {
                    self.calibrating_slot = None;
                }
                // If user opens tester and already has Input Monitoring granted, start raw listener automatically
                // (never prompts unless user clicks RequestInputMonitoring).
                if observing {
                    self.try_start_hid_listener_if_permitted(shared_self);
                }
            }
            UiCommand::ReportWindowButton { dom_button, pressed } => {
                if let Some(hid_usage) = mapping::dom_button_to_hid_usage(dom_button) {
                    let (dev_id, dev_name) = self
                        .selected_device()
                        .map(|d| (d.id.clone(), d.name.clone()))
                        .unwrap_or_else(|| ("window".to_string(), "Active Mouse".to_string()));
                    self.process_observed_button(
                        dev_id,
                        dev_name,
                        "window".to_string(),
                        0x09,
                        hid_usage,
                        pressed,
                    );
                }
            }
            UiCommand::ResetSection { section } => {
                self.reset_section(&section);
            }
            UiCommand::ToggleEmergencyBypass { bypassed } => {
                self.event_tap.set_emergency_bypass(bypassed);
                self.last_feedback = if bypassed {
                    "Emergency bypass active: all mouse buttons pass through unmodified."
                        .to_string()
                } else {
                    "Emergency bypass cleared; active mappings resumed.".to_string()
                };
            }
            UiCommand::RecoverSafeDefaults => {
                self.recover_safe_defaults();
            }
            UiCommand::RequestInputMonitoring => {
                let state = permissions::request_input_monitoring();
                if state == AccessState::Granted {
                    self.try_start_hid_listener_if_permitted(shared_self);
                    self.last_feedback =
                        "Input Monitoring allowed: raw HID button codes active in Button Tester."
                            .to_string();
                } else {
                    // macOS suppresses repeat Input Monitoring popups once denied, so open
                    // System Settings → Privacy & Security → Input Monitoring directly!
                    let _ = permissions::open_system_settings(
                        SystemSettingsPane::PrivacyInputMonitoring,
                    );
                    let (_, label) = current_app_bundle_info();
                    self.last_feedback = format!(
                        "Opened Input Monitoring in System Settings. Click '+' and add {label} (or toggle it ON); status updates automatically when you return."
                    );
                }
            }
            UiCommand::RequestAccessibility => {
                let state = permissions::request_accessibility();
                if state == AccessState::Granted {
                    let _ = self.event_tap.start_if_trusted();
                    self.sync_event_tap_config();
                    self.last_feedback =
                        "Accessibility allowed: live button remapping and scroll transforms ready."
                            .to_string();
                } else {
                    let _ = permissions::open_system_settings(
                        SystemSettingsPane::PrivacyAccessibility,
                    );
                    let (_, label) = current_app_bundle_info();
                    self.last_feedback = format!(
                        "Opened Accessibility in System Settings. Add or toggle ON {label}; status updates automatically when you return."
                    );
                }
            }
            UiCommand::RefreshPermissions => {
                let changed = self.refresh_permissions_internal(shared_self);
                self.last_feedback = if changed {
                    "Permission status updated.".to_string()
                } else {
                    "Checked macOS permissions.".to_string()
                };
            }
            UiCommand::OpenSystemSettings { pane } => {
                let target = match pane.as_str() {
                    "mouse" => SystemSettingsPane::Mouse,
                    "trackpad" => SystemSettingsPane::Trackpad,
                    "accessibilityPointer" => SystemSettingsPane::AccessibilityPointerControl,
                    "inputMonitoring" => SystemSettingsPane::PrivacyInputMonitoring,
                    "accessibilityPrivacy" => SystemSettingsPane::PrivacyAccessibility,
                    _ => SystemSettingsPane::Mouse,
                };
                match permissions::open_system_settings(target) {
                    Ok(()) => {
                        self.last_feedback = "Opened System Settings.".to_string();
                    }
                    Err(err) => {
                        self.last_feedback = err;
                    }
                }
            }
            UiCommand::DragWindow => {}
        }

        self.snapshot()
    }

    pub fn handle_raw_hid_button(&mut self, ev: RawHidButtonEvent) {
        if !self.event_tap.is_tester_observing() && self.calibrating_slot.is_none() {
            return;
        }
        self.process_observed_button(
            ev.device_stable_id,
            ev.device_name,
            "hid".to_string(),
            ev.usage_page,
            ev.hid_usage,
            ev.pressed,
        );
    }

    fn process_observed_button(
        &mut self,
        device_id: String,
        device_name: String,
        source: String,
        usage_page: u32,
        hid_usage: u32,
        pressed: bool,
    ) {
        // If calibrating a slot and button is pressed down, bind the raw HID usage to that slot!
        let mut calibration_completed = false;
        if pressed {
            if let Some(slot_id) = self.calibrating_slot.clone() {
                if let Some(dev) = self.selected_device().cloned() {
                    let profile = SettingsStore::ensure_device_profile(
                        &mut self.config,
                        &dev.id,
                        &dev.name,
                    );
                    match mapping::calibrate_slot(&mut profile.buttons.calibration, &slot_id, hid_usage)
                    {
                        Ok(()) => {
                            self.calibrating_slot = None;
                            calibration_completed = true;
                            self.last_feedback = format!(
                                "Calibrated {slot_id} to HID 0x{usage_page:02X}:0x{hid_usage:02X} (CG button {}).",
                                hid_usage.saturating_sub(1)
                            );
                        }
                        Err(err) => {
                            self.last_feedback = err;
                        }
                    }
                }
            }
        }

        if calibration_completed {
            self.save_config();
            self.sync_event_tap_config();
            if let Some(sink) = &self.state_changed_sink {
                sink();
            }
        }

        let (calibration, layout) = self
            .config
            .devices
            .get(&self.selected_device_id)
            .map(|p| (p.buttons.calibration.clone(), p.buttons.active_layout))
            .unwrap_or_else(|| {
                (
                    crate::model::CalibrationMap::standard_defaults(),
                    ButtonLayout::Two,
                )
            });

        let event = mapping::build_tester_event(
            device_id,
            device_name,
            source,
            usage_page,
            hid_usage,
            pressed,
            &calibration,
            layout,
        );

        if let Some(sink) = &self.tester_event_sink {
            sink(event);
        }
    }

    /// Advances the active device to its next configured DPI stage and applies it live.
    pub fn cycle_dpi_stage(&mut self) {
        let Some(dev) = self.selected_device().cloned() else {
            return;
        };
        if !dev.capabilities.hardware_dpi {
            return;
        }
        let (stage_idx, new_dpi, pointer_clone) = {
            let profile = SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
            let stages = if profile.pointer.dpi_stages.is_empty() {
                crate::sensor::DEFAULT_DPI_STAGES.to_vec()
            } else {
                profile.pointer.dpi_stages.clone()
            };
            let (idx, next_dpi) = crate::sensor::next_dpi_stage(&stages, profile.pointer.target_dpi);
            profile.pointer.target_dpi = next_dpi;
            profile.pointer.dpi_preset = format!("{next_dpi} DPI");
            (idx, next_dpi, profile.pointer.clone())
        };
        let report = settings::apply_pointer_setting(&dev, "dpi", &pointer_clone);
        self.last_feedback = format!(
            "DPI Stage {} → {} DPI ({})",
            stage_idx + 1,
            new_dpi,
            if dev.is_simulated { "Simulated" } else { "Applied live" }
        );
        self.last_report = Some(report);
        self.save_config();
    }

    pub fn recover_safe_defaults(&mut self) {
        self.event_tap.set_emergency_bypass(true);
        self.calibrating_slot = None;
        if let Some(dev) = self.selected_device().cloned() {
            let profile =
                SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
            mapping::recover_profile_to_safe_defaults(&mut profile.buttons);
            profile.scroll.enable_custom_scroll_transform = false;
            self.save_config();
            self.sync_event_tap_config();
        }
        self.last_feedback =
            "Keyboard recovery applied: remapping disabled and button defaults restored."
                .to_string();
    }

    pub fn toggle_emergency_bypass_from_shortcut(&mut self) {
        let next = !self.event_tap.is_emergency_bypass();
        self.event_tap.set_emergency_bypass(next);
        self.last_feedback = if next {
            "Emergency bypass enabled via keyboard shortcut (all buttons pass through)."
                .to_string()
        } else {
            "Emergency bypass cleared via keyboard shortcut.".to_string()
        };
    }

    pub fn reset_section(&mut self, section: &str) {
        let Some(dev) = self.selected_device().cloned() else {
            return;
        };
        match section {
            "pointer" => {
                let pointer_defaults = {
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    profile.pointer = crate::model::PointerSettings::default();
                    profile.pointer.clone()
                };
                if !dev.is_simulated {
                    let _ = settings::apply_pointer_setting(&dev, "tracking", &pointer_defaults);
                    let _ =
                        settings::apply_pointer_setting(&dev, "acceleration", &pointer_defaults);
                    let _ = settings::apply_pointer_setting(&dev, "secondary", &pointer_defaults);
                    if dev.kind == DeviceKind::MagicMouse {
                        let _ = settings::apply_pointer_setting(&dev, "zoom", &pointer_defaults);
                    }
                }
            }
            "scroll" => {
                let scroll_defaults = {
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    profile.scroll = crate::model::ScrollSettings::default();
                    profile.scroll.clone()
                };
                if !dev.is_simulated {
                    let _ = settings::apply_scroll_setting(
                        &dev,
                        "scrollSpeed",
                        &scroll_defaults,
                        self.event_tap.is_active(),
                    );
                }
                self.sync_event_tap_config();
            }
            "gestures" => {
                let gesture_defaults = {
                    let profile =
                        SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                    profile.gestures = crate::model::GestureSettings::default();
                    profile.gestures.clone()
                };
                if !dev.is_simulated && dev.kind == DeviceKind::MagicMouse {
                    let _ = settings::apply_gesture_setting(&dev, "pages", &gesture_defaults);
                    let _ = settings::apply_gesture_setting(&dev, "fullScreen", &gesture_defaults);
                    let _ = settings::apply_gesture_setting(&dev, "mission", &gesture_defaults);
                }
            }
            "buttons" => {
                let profile =
                    SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                profile.buttons.reset_current_layout();
                self.sync_event_tap_config();
            }
            "accessibility" => {
                self.config.shared_accessibility = crate::model::AccessibilitySettings::default();
                let _ = settings::apply_accessibility_setting(
                    "doubleClick",
                    &self.config.shared_accessibility,
                );
                let _ = settings::apply_accessibility_setting(
                    "spring",
                    &self.config.shared_accessibility,
                );
                let _ = settings::apply_accessibility_setting(
                    "springSpeed",
                    &self.config.shared_accessibility,
                );
            }
            "trackpad" => {
                self.config.trackpad = TrackpadSettings::default();
                let profile =
                    SettingsStore::ensure_device_profile(&mut self.config, &dev.id, &dev.name);
                profile.scroll.preserve_trackpad_scroll = true;
                let _ = settings::apply_trackpad_setting(
                    "tapToClick",
                    &self.config.trackpad,
                    &self.trackpad_info,
                );
                let _ = settings::apply_trackpad_setting(
                    "twoFingerRightClick",
                    &self.config.trackpad,
                    &self.trackpad_info,
                );
                let _ = settings::apply_trackpad_setting(
                    "trackpadSpeed",
                    &self.config.trackpad,
                    &self.trackpad_info,
                );
                self.sync_event_tap_config();
            }
            "appSettings" => {
                self.config.surface_style = SurfaceStyle::default();
                self.config.appearance_mode = AppearanceMode::default();
                self.config.glass_opacity = 68;
            }
            _ => {}
        }
        self.save_config();
        self.last_feedback = "Section defaults restored".to_string();
    }

    fn ensure_event_tap_with_prompt_if_needed(&mut self) {
        if self.event_tap.is_active() {
            return;
        }
        if permissions::check_accessibility() != AccessState::Granted {
            // Request Accessibility ONLY when user explicitly activates a feature that needs it.
            let _ = permissions::request_accessibility();
        }
        if permissions::check_accessibility() == AccessState::Granted {
            if let Err(err) = self.event_tap.start_if_trusted() {
                self.last_feedback = err;
            }
        }
    }

    /// Silently re-checks macOS TCC permissions (e.g. on window focus or after opening Settings).
    /// Returns `true` if any permission or active engine state changed.
    pub fn refresh_permissions_silent(&mut self, shared_self: &Arc<Mutex<Self>>) -> bool {
        let changed = self.refresh_permissions_internal(shared_self);
        if changed {
            let im = permissions::check_input_monitoring();
            let ax = permissions::check_accessibility();
            if im == AccessState::Granted && ax == AccessState::Granted {
                self.last_feedback = "Input Monitoring and Accessibility are both Allowed.".to_string();
            } else if im == AccessState::Granted {
                self.last_feedback = "Input Monitoring is now Allowed — raw HID monitoring active.".to_string();
            } else if ax == AccessState::Granted {
                self.last_feedback = "Accessibility is now Allowed — live remapping and scroll transforms ready.".to_string();
            }
        }
        changed
    }

    fn refresh_permissions_internal(&mut self, shared_self: &Arc<Mutex<Self>>) -> bool {
        let prev_hid = self.hid_listener.as_ref().is_some_and(|l| l.is_active());
        let prev_tap = self.event_tap.is_active();

        // Handle granted or revoked Input Monitoring gracefully
        let im = permissions::check_input_monitoring();
        if im != AccessState::Granted {
            if let Some(listener) = self.hid_listener.take() {
                listener.stop();
            }
        } else if self.hid_listener.is_none() {
            // Start raw HID listener immediately once Input Monitoring is allowed!
            self.try_start_hid_listener_if_permitted(shared_self);
        }

        // Handle granted or revoked Accessibility gracefully
        let ax = permissions::check_accessibility();
        if ax != AccessState::Granted {
            if self.event_tap.is_active() {
                self.event_tap.stop();
            }
        } else {
            let needs_tap = self.selected_profile_needs_tap();
            if needs_tap && !self.event_tap.is_active() {
                let _ = self.event_tap.start_if_trusted();
            }
        }
        self.sync_event_tap_config();

        let now_hid = self.hid_listener.as_ref().is_some_and(|l| l.is_active());
        let now_tap = self.event_tap.is_active();
        now_hid != prev_hid || now_tap != prev_tap
    }

    fn selected_profile_needs_tap(&self) -> bool {
        let Some(dev) = self.selected_device() else {
            return false;
        };
        if dev.is_simulated {
            return false;
        }
        let ceiling = dev.sensor.hardware_polling_hz.unwrap_or(1000);
        self.config.devices.get(&dev.id).is_some_and(|p| {
            p.buttons.remapping_enabled
                || p.scroll.enable_custom_scroll_transform
                || (dev.capabilities.hardware_polling_rate && p.pointer.polling_rate_hz < ceiling)
        })
    }

    fn sync_event_tap_config(&self) {
        let Some(dev) = self.selected_device() else {
            return;
        };
        if dev.is_simulated {
            // Simulated devices never modify physical input.
            self.event_tap.update_config(ActiveTapConfig::default());
            return;
        }
        let profile = self
            .config
            .devices
            .get(&dev.id)
            .cloned()
            .unwrap_or_default();
        let ceiling = dev.sensor.hardware_polling_hz.unwrap_or(1000);
        self.event_tap.update_config(ActiveTapConfig {
            button_profile: profile.buttons,
            scroll_settings: profile.scroll,
            use_independent_scroll_axes: dev.kind != DeviceKind::MagicMouse,
            supports_hardware_dpi: dev.capabilities.hardware_dpi,
            target_polling_hz: profile.pointer.polling_rate_hz,
            hardware_polling_ceiling_hz: ceiling,
        });
    }

    fn save_config(&mut self) {
        if let Err(err) = self.store.save(&self.config) {
            self.last_feedback = format!("Warning: failed to save settings ({err})");
        }
    }
}

fn select_initial_device_id(
    preferred: Option<&str>,
    connected: &[MouseDevice],
    simulated: &[MouseDevice],
) -> String {
    if let Some(pref) = preferred {
        if connected.iter().any(|d| d.id == pref) {
            return pref.to_string();
        }
    }
    if let Some(first_real) = connected.first() {
        return first_real.id.clone();
    }
    if let Some(pref) = preferred {
        if simulated.iter().any(|d| d.id == pref) {
            return pref.to_string();
        }
    }
    simulated
        .first()
        .map(|d| d.id.clone())
        .unwrap_or_else(|| "sim:magic-mouse".to_string())
}

fn find_device<'a>(
    connected: &'a [MouseDevice],
    simulated: &'a [MouseDevice],
    id: &str,
) -> Option<&'a MouseDevice> {
    connected
        .iter()
        .find(|d| d.id == id)
        .or_else(|| simulated.iter().find(|d| d.id == id))
}

/// Resolves the enclosing `.app` bundle path if launched from `MacMouse.app`,
/// or the executable path otherwise, along with a concise user-facing name.
pub fn current_app_bundle_info() -> (String, String) {
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors() {
            if ancestor.extension().and_then(|e| e.to_str()) == Some("app") {
                let name = ancestor
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("MacMouse.app")
                    .to_string();
                return (ancestor.display().to_string(), name);
            }
        }
        let name = exe
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("macmouse")
            .to_string();
        return (exe.display().to_string(), format!("{name} (or your Terminal app)"));
    }
    ("MacMouse.app".to_string(), "MacMouse.app".to_string())
}
