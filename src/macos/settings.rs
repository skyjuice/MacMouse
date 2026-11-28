//! Documented public macOS system mouse settings reader and writer.
//!
//! Uses:
//! - `<IOKit/hidsystem/IOHIDEventSystemClient.h>` & `<IOKit/hidsystem/IOHIDServiceClient.h>`
//!   for live HID properties (`HIDMouseAcceleration`, `HIDMouseScrollAcceleration`,
//!   `HIDPointerButtonMode`, `HIDClickTime`, `HIDUseLinearScalingMouseAcceleration`).
//! - `CFPreferences` for documented user preference domains (`.GlobalPreferences`,
//!   `com.apple.AppleMultitouchMouse`, `com.apple.driver.AppleBluetoothMultitouch.mouse`).
//! - Explicit read-only reflection + System Settings links for TCC-protected Accessibility settings.

use crate::macos::ffi;
use crate::model::{
    AccessibilitySettings, DeviceKind, GestureSettings, MouseDevice, PointerSettings,
    ScrollSettings, SecondaryClickMode, SwipePagesMode, TrackpadInfo, TrackpadSettings,
};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFRelease, kCFAllocatorDefault};
use serde::{Deserialize, Serialize};
use std::ffi::c_void;

const GLOBAL_PREFS_DOMAIN: &str = ".GlobalPreferences";
const MAGIC_MOUSE_DOMAIN: &str = "com.apple.AppleMultitouchMouse";
const MAGIC_MOUSE_BT_DOMAIN: &str = "com.apple.driver.AppleBluetoothMultitouch.mouse";
const TRACKPAD_DOMAIN: &str = "com.apple.AppleMultitouchTrackpad";
const TRACKPAD_BT_DOMAIN: &str = "com.apple.driver.AppleBluetoothMultitouch.trackpad";

/// Indicates whether a setting applies per device, system-wide, or requires System Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SettingScope {
    PerDevice,
    SystemWide,
    SystemSettingsOnly,
    Simulated,
    Unsupported,
}

/// Structured result reported back to the UI after applying a setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplySettingReport {
    pub applied_live: bool,
    pub persisted: bool,
    pub scope: SettingScope,
    pub requires_system_settings: bool,
    pub message: String,
}

/// Snapshot of live macOS system settings read directly from HID Event System & CFPreferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemMouseSnapshot {
    pub tracking_speed: u8,
    pub tracking_raw_q16: Option<i64>,
    pub pointer_acceleration: bool,
    pub linear_scaling_supported: bool,
    pub secondary_click: SecondaryClickMode,
    pub double_click_speed: u8,
    pub double_click_ns: Option<i64>,
    pub scroll_speed: u8,
    pub natural_scrolling: bool,
    pub spring_loading: bool,
    pub spring_loading_speed: u8,
    pub magic_mouse_scroll: bool,
    pub magic_scroll_inertia: bool,
    pub magic_smart_zoom: bool,
    pub magic_swipe_pages: SwipePagesMode,
    pub magic_swipe_full_screen: bool,
    pub magic_mission_control: bool,
    pub ignore_trackpad_readonly: bool,
    pub mouse_keys_readonly: bool,
    pub trackpad_tap_to_click: bool,
    pub trackpad_two_finger_right_click: bool,
    pub trackpad_speed: u8,
}

// Standard macOS tracking speed Q16.16 curve steps corresponding to UI slider 1..=10.
// Matches macOS default 45056 (0.6875) at slider 6, up to 196608 (3.0) at slider 10.
const TRACKING_Q16_TABLE: [i64; 10] = [
    0,      // 1 (0.0)
    8192,   // 2 (0.125)
    20480,  // 3 (0.3125)
    32768,  // 4 (0.5)
    45056,  // 5 (0.6875)
    57344,  // 6 (0.875)
    65536,  // 7 (1.0)
    98304,  // 8 (1.5)
    131072, // 9 (2.0)
    196608, // 10 (3.0)
];

// Scroll acceleration Q16.16 steps (default 20480 = 0.3125 at slider 5).
const SCROLL_Q16_TABLE: [i64; 10] = [
    4096,  // 1
    8192,  // 2
    12288, // 3
    16384, // 4
    20480, // 5 (default 0.3125)
    32768, // 6 (0.5)
    49152, // 7 (0.75)
    65536, // 8 (1.0)
    98304, // 9 (1.5)
    131072,// 10 (2.0)
];

// Double-click threshold in nanoseconds (slider 1 = slowest 1.1s, slider 10 = fastest 0.2s, default 0.5s at 7).
const DOUBLE_CLICK_NS_TABLE: [i64; 10] = [
    1_100_000_000, // 1 Slow
    950_000_000,   // 2
    800_000_000,   // 3
    680_000_000,   // 4
    500_000_000,   // 5 Default 0.5s
    420_000_000,   // 6
    350_000_000,   // 7
    290_000_000,   // 8
    240_000_000,   // 9
    180_000_000,   // 10 Fast
];

// Spring-loading delay in seconds (slider 1 = slow 1.0s, slider 10 = fast 0.1s, default 0.5s at 5).
const SPRING_DELAY_TABLE: [f64; 10] = [1.0, 0.85, 0.72, 0.60, 0.50, 0.42, 0.34, 0.26, 0.18, 0.10];

pub fn slider_to_tracking_q16(slider: u8) -> i64 {
    TRACKING_Q16_TABLE[(slider.clamp(1, 10) - 1) as usize]
}

pub fn tracking_q16_to_slider(q16: i64) -> u8 {
    nearest_index_i64(&TRACKING_Q16_TABLE, q16)
}

pub fn slider_to_scroll_q16(slider: u8) -> i64 {
    SCROLL_Q16_TABLE[(slider.clamp(1, 10) - 1) as usize]
}

pub fn scroll_q16_to_slider(q16: i64) -> u8 {
    nearest_index_i64(&SCROLL_Q16_TABLE, q16)
}

pub fn slider_to_double_click_ns(slider: u8) -> i64 {
    DOUBLE_CLICK_NS_TABLE[(slider.clamp(1, 10) - 1) as usize]
}

pub fn double_click_ns_to_slider(ns: i64) -> u8 {
    nearest_index_i64(&DOUBLE_CLICK_NS_TABLE, ns)
}

pub fn slider_to_spring_delay_secs(slider: u8) -> f64 {
    SPRING_DELAY_TABLE[(slider.clamp(1, 10) - 1) as usize]
}

pub fn spring_delay_secs_to_slider(secs: f64) -> u8 {
    let mut best_idx = 4usize;
    let mut best_diff = f64::MAX;
    for (idx, &val) in SPRING_DELAY_TABLE.iter().enumerate() {
        let diff = (val - secs).abs();
        if diff < best_diff {
            best_diff = diff;
            best_idx = idx;
        }
    }
    (best_idx + 1) as u8
}

fn nearest_index_i64(table: &[i64; 10], target: i64) -> u8 {
    let mut best_idx = 4usize;
    let mut best_diff = i64::MAX;
    for (idx, &val) in table.iter().enumerate() {
        let diff = (val - target).abs();
        if diff < best_diff {
            best_diff = diff;
            best_idx = idx;
        }
    }
    (best_idx + 1) as u8
}

/// Reads live mouse settings from macOS HID Event System and CFPreferences without side effects.
pub fn read_system_snapshot(device: Option<&MouseDevice>) -> SystemMouseSnapshot {
    let tracking_raw_q16 = read_hid_i64_for_device(device, "HIDMouseAcceleration")
        .or_else(|| {
            read_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.mouse.scaling")
                .map(|v| (v * 65536.0).round() as i64)
        });
    let tracking_speed = tracking_raw_q16
        .map(tracking_q16_to_slider)
        .unwrap_or(5);

    let linear_prop = read_hid_i64_for_device(device, "HIDUseLinearScalingMouseAcceleration")
        .or_else(|| read_pref_bool(GLOBAL_PREFS_DOMAIN, "com.apple.mouse.linear").map(|b| i64::from(b)));
    let pointer_acceleration = linear_prop.map(|v| v == 0).unwrap_or(true);
    let linear_scaling_supported = true; // Documented on macOS 14+ (Sonoma and later).

    let button_mode = read_hid_i64_for_device(device, "HIDPointerButtonMode").unwrap_or(2) as i32;
    let secondary_click = match button_mode {
        ffi::kIOHIDButtonMode_BothLeftClicks => SecondaryClickMode::Off,
        ffi::kIOHIDButtonMode_ReverseLeftRightClicks => SecondaryClickMode::ClickLeftSide,
        _ => SecondaryClickMode::ClickRightSide,
    };

    let double_click_ns = read_hid_i64_for_device(device, "HIDClickTime")
        .or_else(|| read_hid_i64_global("HIDClickTime"))
        .or_else(|| {
            read_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.mouse.doubleClickThreshold")
                .map(|secs| (secs * 1_000_000_000.0).round() as i64)
        })
        .or_else(|| {
            let secs = unsafe { objc2_app_kit::NSEvent::doubleClickInterval() };
            if secs.is_finite() && secs > 0.0 {
                Some((secs * 1_000_000_000.0).round() as i64)
            } else {
                None
            }
        });
    let double_click_speed = double_click_ns
        .map(double_click_ns_to_slider)
        .unwrap_or(5);

    let scroll_q16 = read_hid_i64_for_device(device, "HIDMouseScrollAcceleration").or_else(|| {
        read_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.scrollwheel.scaling")
            .map(|v| (v * 65536.0).round() as i64)
    });
    let scroll_speed = scroll_q16.map(scroll_q16_to_slider).unwrap_or(5);

    let natural_scrolling =
        read_pref_bool(GLOBAL_PREFS_DOMAIN, "com.apple.swipescrolldirection").unwrap_or(true);

    let spring_loading =
        read_pref_bool(GLOBAL_PREFS_DOMAIN, "com.apple.springing.enabled").unwrap_or(true);
    let spring_loading_speed = read_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.springing.delay")
        .map(spring_delay_secs_to_slider)
        .unwrap_or(5);

    // Magic Mouse preferences
    let magic_mouse_scroll =
        read_pref_bool(MAGIC_MOUSE_DOMAIN, "MouseVerticalScroll").unwrap_or(true);
    let magic_scroll_inertia =
        read_pref_bool(MAGIC_MOUSE_DOMAIN, "MouseMomentumScroll").unwrap_or(true);
    let magic_smart_zoom =
        read_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseOneFingerDoubleTapGesture").unwrap_or(0) != 0;
    let magic_mission_control =
        read_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseTwoFingerDoubleTapGesture").unwrap_or(3) != 0;
    let magic_swipe_full_screen =
        read_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseTwoFingerHorizSwipeGesture").unwrap_or(2) != 0;
    let swipe_nav = read_pref_bool(GLOBAL_PREFS_DOMAIN, "AppleEnableMouseSwipeNavigateWithScrolls")
        .unwrap_or(true);
    let magic_swipe_pages = if swipe_nav {
        SwipePagesMode::OneFinger
    } else {
        SwipePagesMode::Off
    };

    let ignore_trackpad_readonly = read_hid_i64_global("USBMouseStopsTrackpad").unwrap_or(0) != 0;
    let mouse_keys_readonly = read_hid_i64_global("HIDMouseKeysOn").unwrap_or(0) != 0;

    // MacBook built-in Trackpad / Magic Trackpad preferences
    let trackpad_tap_to_click = read_pref_bool(TRACKPAD_DOMAIN, "Clicking")
        .or_else(|| read_pref_bool(TRACKPAD_BT_DOMAIN, "Clicking"))
        .or_else(|| read_pref_i64(GLOBAL_PREFS_DOMAIN, "com.apple.mouse.tapBehavior").map(|v| v != 0))
        .unwrap_or(true);
    let trackpad_two_finger_right_click = read_pref_bool(TRACKPAD_DOMAIN, "TrackpadRightClick")
        .or_else(|| read_pref_bool(TRACKPAD_BT_DOMAIN, "TrackpadRightClick"))
        .unwrap_or(true);
    let trackpad_q16 = read_hid_i64_for_trackpad("HIDTrackpadAcceleration")
        .or_else(|| read_hid_i64_global("HIDTrackpadAcceleration"))
        .or_else(|| {
            read_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.trackpad.scaling")
                .map(|v| (v * 65536.0).round() as i64)
        });
    let trackpad_speed = trackpad_q16.map(tracking_q16_to_slider).unwrap_or(5);

    SystemMouseSnapshot {
        tracking_speed,
        tracking_raw_q16,
        pointer_acceleration,
        linear_scaling_supported,
        secondary_click,
        double_click_speed,
        double_click_ns,
        scroll_speed,
        natural_scrolling,
        spring_loading,
        spring_loading_speed,
        magic_mouse_scroll,
        magic_scroll_inertia,
        magic_smart_zoom,
        magic_swipe_pages,
        magic_swipe_full_screen,
        magic_mission_control,
        ignore_trackpad_readonly,
        mouse_keys_readonly,
        trackpad_tap_to_click,
        trackpad_two_finger_right_click,
        trackpad_speed,
    }
}

/// Applies pointer settings to macOS where supported for the given device.
pub fn apply_pointer_setting(
    device: &MouseDevice,
    setting_id: &str,
    settings: &PointerSettings,
) -> ApplySettingReport {
    if device.is_simulated {
        return ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::Simulated,
            requires_system_settings: false,
            message: format!("Simulated preview updated ({setting_id}); no physical hardware modified."),
        };
    }

    match setting_id {
        "tracking" | "dpi" | "targetDpi" | "baseHardwareDpi" => {
            let (effective_scale, effective_q16) = if device.capabilities.hardware_dpi {
                crate::sensor::compute_effective_tracking_q16(
                    settings.tracking_speed,
                    settings.base_hardware_dpi,
                    settings.target_dpi,
                )
            } else {
                let q16 = slider_to_tracking_q16(settings.tracking_speed);
                ((q16 as f64) / 65536.0, q16)
            };

            let live_service =
                set_hid_i64_for_device(Some(device), "HIDMouseAcceleration", effective_q16);
            let live_global = set_hid_i64_global("HIDMouseAcceleration", effective_q16);
            write_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.mouse.scaling", effective_scale);

            let message = match setting_id {
                "dpi" | "targetDpi" => format!(
                    "Sensor sensitivity set to {} DPI (base {} DPI · effective {:.2}× via macOS Sensor Engine).",
                    settings.target_dpi, settings.base_hardware_dpi, effective_scale
                ),
                "baseHardwareDpi" => format!(
                    "Calibrated physical mouse base DPI to {} DPI (target {} DPI · effective {:.2}×).",
                    settings.base_hardware_dpi, settings.target_dpi, effective_scale
                ),
                _ => format!(
                    "Tracking speed set to {} (effective {:.2}×; kept distinct from {} DPI preset).",
                    settings.tracking_speed, effective_scale, settings.target_dpi
                ),
            };

            ApplySettingReport {
                applied_live: live_service || live_global,
                persisted: true,
                scope: if live_service {
                    SettingScope::PerDevice
                } else {
                    SettingScope::SystemWide
                },
                requires_system_settings: false,
                message,
            }
        }
        "polling" => {
            let ceiling = device.sensor.hardware_polling_hz.unwrap_or(1000);
            let clamped = crate::sensor::clamp_polling_to_ceiling(settings.polling_rate_hz, ceiling);
            let msg = if clamped >= ceiling {
                format!(
                    "Polling rate set to {} Hz (native full-speed USB hardware pass-through).",
                    clamped
                )
            } else {
                format!(
                    "Software polling rate pacing set to {} Hz (stepping down from {} Hz USB ceiling; requires Accessibility).",
                    clamped, ceiling
                )
            };
            ApplySettingReport {
                applied_live: clamped >= ceiling,
                persisted: true,
                scope: SettingScope::PerDevice,
                requires_system_settings: false,
                message: msg,
            }
        }
        "acceleration" => {
            let linear_flag: i64 = if settings.pointer_acceleration { 0 } else { 1 };
            let live_service = set_hid_i64_for_device(
                Some(device),
                "HIDUseLinearScalingMouseAcceleration",
                linear_flag,
            );
            let live_global = set_hid_i64_global("HIDUseLinearScalingMouseAcceleration", linear_flag);
            write_pref_bool(
                GLOBAL_PREFS_DOMAIN,
                "com.apple.mouse.linear",
                !settings.pointer_acceleration,
            );
            ApplySettingReport {
                applied_live: live_service || live_global,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: false,
                message: if settings.pointer_acceleration {
                    "Pointer acceleration enabled (system-wide macOS curve).".to_string()
                } else {
                    "Pointer acceleration disabled (linear tracking mode, macOS 14+).".to_string()
                },
            }
        }
        "secondary" => {
            let mode = match settings.secondary_click {
                SecondaryClickMode::Off => ffi::kIOHIDButtonMode_BothLeftClicks as i64,
                SecondaryClickMode::ClickLeftSide => {
                    ffi::kIOHIDButtonMode_ReverseLeftRightClicks as i64
                }
                SecondaryClickMode::ClickRightSide => ffi::kIOHIDButtonMode_EnableRightClick as i64,
            };
            let live_service = set_hid_i64_for_device(Some(device), "HIDPointerButtonMode", mode);
            let live_global = set_hid_i64_global("HIDPointerButtonMode", mode);
            if device.kind == DeviceKind::MagicMouse {
                let magic_mode = match settings.secondary_click {
                    SecondaryClickMode::Off => "OneButton",
                    SecondaryClickMode::ClickRightSide => "TwoButton",
                    SecondaryClickMode::ClickLeftSide => "TwoButtonSwapped",
                };
                write_pref_string(MAGIC_MOUSE_DOMAIN, "MouseButtonMode", magic_mode);
                write_pref_string(MAGIC_MOUSE_BT_DOMAIN, "MouseButtonMode", magic_mode);
            }
            ApplySettingReport {
                applied_live: live_service || live_global,
                persisted: true,
                scope: if live_service {
                    SettingScope::PerDevice
                } else {
                    SettingScope::SystemWide
                },
                requires_system_settings: false,
                message: format!("Secondary click updated to {:?}.", settings.secondary_click),
            }
        }
        "zoom" => {
            if device.kind != DeviceKind::MagicMouse {
                return ApplySettingReport {
                    applied_live: false,
                    persisted: false,
                    scope: SettingScope::Unsupported,
                    requires_system_settings: false,
                    message: "Smart zoom is only supported on Apple Magic Mouse.".to_string(),
                };
            }
            let val = if settings.smart_zoom { 1 } else { 0 };
            write_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseOneFingerDoubleTapGesture", val);
            write_pref_i64(MAGIC_MOUSE_BT_DOMAIN, "MouseOneFingerDoubleTapGesture", val);
            let live = set_hid_i64_for_device(Some(device), "MouseOneFingerDoubleTapGesture", val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: !live,
                message: "Magic Mouse Smart zoom preference saved. Open System Settings → Mouse if macOS does not reload the Multi-Touch driver immediately.".to_string(),
            }
        }
        _ => ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::PerDevice,
            requires_system_settings: false,
            message: format!("Saved {setting_id}."),
        },
    }
}

/// Applies scrolling settings to macOS where exposed, and saves per-device scroll transform state.
pub fn apply_scroll_setting(
    device: &MouseDevice,
    setting_id: &str,
    settings: &ScrollSettings,
    event_tap_active: bool,
) -> ApplySettingReport {
    if device.is_simulated {
        return ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::Simulated,
            requires_system_settings: false,
            message: format!("Simulated scroll setting updated ({setting_id})."),
        };
    }

    match setting_id {
        "scrollSpeed" => {
            let q16 = slider_to_scroll_q16(settings.scroll_speed);
            let float_val = (q16 as f64) / 65536.0;
            let live_service =
                set_hid_i64_for_device(Some(device), "HIDMouseScrollAcceleration", q16);
            let live_global = set_hid_i64_global("HIDMouseScrollAcceleration", q16);
            write_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.scrollwheel.scaling", float_val);
            ApplySettingReport {
                applied_live: live_service || live_global,
                persisted: true,
                scope: if live_service {
                    SettingScope::PerDevice
                } else {
                    SettingScope::SystemWide
                },
                requires_system_settings: false,
                message: format!("Scroll speed updated to {}.", settings.scroll_speed),
            }
        }
        "natural" => {
            write_pref_bool(
                GLOBAL_PREFS_DOMAIN,
                "com.apple.swipescrolldirection",
                settings.natural_scrolling,
            );
            ApplySettingReport {
                applied_live: false,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: true,
                message: "Natural scrolling preference saved (system-wide). macOS WindowServer applies system-wide toggle immediately via System Settings → Mouse, or enable MacMouse's live scroll transform for per-device control.".to_string(),
            }
        }
        "mouseScroll" => {
            let val = if settings.mouse_scroll { 1 } else { 0 };
            write_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseVerticalScroll", val);
            write_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseHorizontalScroll", val);
            write_pref_i64(MAGIC_MOUSE_BT_DOMAIN, "MouseVerticalScroll", val);
            write_pref_i64(MAGIC_MOUSE_BT_DOMAIN, "MouseHorizontalScroll", val);
            let live = set_hid_i64_for_device(Some(device), "MouseVerticalScroll", val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: !live,
                message: "Magic Mouse scrolling preference saved.".to_string(),
            }
        }
        "inertia" => {
            let val = if settings.inertia { 1 } else { 0 };
            write_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseMomentumScroll", val);
            write_pref_i64(MAGIC_MOUSE_BT_DOMAIN, "MouseMomentumScroll", val);
            let live = set_hid_i64_for_device(Some(device), "MouseMomentumScroll", val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: !live,
                message: "Magic Mouse scroll inertia preference saved.".to_string(),
            }
        }
        "preserveTrackpadScroll" => ApplySettingReport {
            applied_live: settings.enable_custom_scroll_transform && event_tap_active,
            persisted: true,
            scope: SettingScope::PerDevice,
            requires_system_settings: false,
            message: if settings.preserve_trackpad_scroll {
                if settings.enable_custom_scroll_transform && event_tap_active {
                    "MacBook Trackpad scrolling isolated live — two-finger touchpad gestures stay on native macOS Natural Scrolling while your external mouse scrolls independently.".to_string()
                } else {
                    "MacBook Trackpad isolation enabled — continuous touchpad scrolling will remain untouched whenever live scroll transforms run.".to_string()
                }
            } else {
                "MacBook Trackpad isolation disabled — continuous touchpad scroll events will also use your custom axis transform.".to_string()
            },
        },
        "verticalDirection" | "horizontalDirection" | "swapAxes" | "verticalSpeed"
        | "horizontalSpeed" | "enableCustomScrollTransform" => ApplySettingReport {
            applied_live: settings.enable_custom_scroll_transform && event_tap_active,
            persisted: true,
            scope: SettingScope::PerDevice,
            requires_system_settings: false,
            message: if settings.enable_custom_scroll_transform && event_tap_active {
                "Per-device scroll transform updated live.".to_string()
            } else if settings.enable_custom_scroll_transform {
                "Saved per device. Grant Accessibility access to run the live scroll transform."
                    .to_string()
            } else {
                "Saved per device. Enable Live scroll transform above (requires Accessibility) to intercept wheel events.".to_string()
            },
        },
        _ => ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::PerDevice,
            requires_system_settings: false,
            message: format!("Saved {setting_id}."),
        },
    }
}

/// Applies Magic Mouse gesture settings where exposed.
pub fn apply_gesture_setting(
    device: &MouseDevice,
    setting_id: &str,
    gestures: &GestureSettings,
) -> ApplySettingReport {
    if device.is_simulated {
        return ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::Simulated,
            requires_system_settings: false,
            message: format!("Simulated Magic Mouse gesture updated ({setting_id})."),
        };
    }
    if device.kind != DeviceKind::MagicMouse {
        return ApplySettingReport {
            applied_live: false,
            persisted: false,
            scope: SettingScope::Unsupported,
            requires_system_settings: false,
            message: "Multi-Touch gestures require an Apple Magic Mouse.".to_string(),
        };
    }

    match setting_id {
        "pages" => {
            let enabled = gestures.swipe_pages != SwipePagesMode::Off;
            write_pref_bool(
                GLOBAL_PREFS_DOMAIN,
                "AppleEnableMouseSwipeNavigateWithScrolls",
                enabled,
            );
            ApplySettingReport {
                applied_live: false,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: true,
                message: "Saved Swipe between pages preference. Open System Settings → Mouse to refresh Multi-Touch gesture selection immediately.".to_string(),
            }
        }
        "fullScreen" => {
            let val = if gestures.swipe_full_screen_apps { 2 } else { 0 };
            write_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseTwoFingerHorizSwipeGesture", val);
            write_pref_i64(MAGIC_MOUSE_BT_DOMAIN, "MouseTwoFingerHorizSwipeGesture", val);
            let live = set_hid_i64_for_device(Some(device), "MouseTwoFingerHorizSwipeGesture", val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: !live,
                message: "Saved Swipe between full-screen apps preference.".to_string(),
            }
        }
        "mission" => {
            let val = if gestures.mission_control { 3 } else { 0 };
            write_pref_i64(MAGIC_MOUSE_DOMAIN, "MouseTwoFingerDoubleTapGesture", val);
            write_pref_i64(MAGIC_MOUSE_BT_DOMAIN, "MouseTwoFingerDoubleTapGesture", val);
            let live = set_hid_i64_for_device(Some(device), "MouseTwoFingerDoubleTapGesture", val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: !live,
                message: "Saved Mission Control double-tap preference.".to_string(),
            }
        }
        _ => ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::SystemWide,
            requires_system_settings: true,
            message: format!("Saved {setting_id}."),
        },
    }
}

/// Applies shared/system-wide Accessibility settings where publicly supported, and clearly guides
/// the user to System Settings for TCC-protected assistive features.
pub fn apply_accessibility_setting(
    setting_id: &str,
    settings: &AccessibilitySettings,
) -> ApplySettingReport {
    match setting_id {
        "doubleClick" => {
            let ns = slider_to_double_click_ns(settings.double_click_speed);
            let secs = (ns as f64) / 1_000_000_000.0;
            let live = set_hid_i64_global("HIDClickTime", ns);
            write_pref_f64(
                GLOBAL_PREFS_DOMAIN,
                "com.apple.mouse.doubleClickThreshold",
                secs,
            );
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: false,
                message: format!(
                    "Double-click speed set to {} ({:.0} ms threshold, system-wide).",
                    settings.double_click_speed,
                    secs * 1000.0
                ),
            }
        }
        "spring" => {
            write_pref_bool(
                GLOBAL_PREFS_DOMAIN,
                "com.apple.springing.enabled",
                settings.spring_loading,
            );
            ApplySettingReport {
                applied_live: true,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: false,
                message: if settings.spring_loading {
                    "Spring-loading enabled (system-wide Finder preference).".to_string()
                } else {
                    "Spring-loading disabled (system-wide Finder preference).".to_string()
                },
            }
        }
        "springSpeed" => {
            let delay = slider_to_spring_delay_secs(settings.spring_loading_speed);
            write_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.springing.delay", delay);
            ApplySettingReport {
                applied_live: true,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: false,
                message: format!(
                    "Spring-loading delay set to {:.2}s (system-wide Finder preference).",
                    delay
                ),
            }
        }
        "ignoreTrackpad" | "mouseKeys" | "keysDelay" | "keysSpeed" | "alternate"
        | "headPointer" => ApplySettingReport {
            applied_live: false,
            persisted: false,
            scope: SettingScope::SystemSettingsOnly,
            requires_system_settings: true,
            message: "This accessibility control is managed by macOS System Settings → Accessibility → Pointer Control.".to_string(),
        },
        _ => ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::SystemWide,
            requires_system_settings: false,
            message: format!("Updated {setting_id}."),
        },
    }
}

/// Applies MacBook built-in Trackpad / Magic Trackpad preferences using documented macOS
/// `CFPreferences` domains and `IOHIDServiceClient` / `HIDTrackpadAcceleration` where exposed.
pub fn apply_trackpad_setting(
    setting_id: &str,
    settings: &TrackpadSettings,
    info: &TrackpadInfo,
) -> ApplySettingReport {
    let suffix = if info.detected {
        ""
    } else {
        " (no trackpad currently attached on this Mac; ready for MacBook)."
    };

    match setting_id {
        "tapToClick" => {
            let int_val: i64 = if settings.tap_to_click { 1 } else { 0 };
            write_pref_bool(TRACKPAD_DOMAIN, "Clicking", settings.tap_to_click);
            write_pref_bool(TRACKPAD_BT_DOMAIN, "Clicking", settings.tap_to_click);
            write_pref_i64(GLOBAL_PREFS_DOMAIN, "com.apple.mouse.tapBehavior", int_val);
            let live = info.detected && set_hid_i64_for_trackpad("Clicking", int_val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: info.detected && !live,
                message: if info.detected {
                    if live {
                        format!(
                            "Trackpad Tap to click {} live.",
                            if settings.tap_to_click { "enabled" } else { "disabled" }
                        )
                    } else {
                        format!(
                            "Trackpad Tap to click {} in macOS preferences. Open Trackpad Settings if macOS does not reload Multi-Touch immediately.",
                            if settings.tap_to_click { "enabled" } else { "disabled" }
                        )
                    }
                } else {
                    format!(
                        "Trackpad Tap to click {} in macOS preferences{suffix}",
                        if settings.tap_to_click { "enabled" } else { "disabled" }
                    )
                },
            }
        }
        "twoFingerRightClick" => {
            let int_val: i64 = if settings.two_finger_secondary_click { 1 } else { 0 };
            write_pref_bool(
                TRACKPAD_DOMAIN,
                "TrackpadRightClick",
                settings.two_finger_secondary_click,
            );
            write_pref_bool(
                TRACKPAD_BT_DOMAIN,
                "TrackpadRightClick",
                settings.two_finger_secondary_click,
            );
            let live = info.detected && set_hid_i64_for_trackpad("TrackpadRightClick", int_val);
            ApplySettingReport {
                applied_live: live,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: info.detected && !live,
                message: if info.detected {
                    if live {
                        format!(
                            "Two-finger secondary click {} live.",
                            if settings.two_finger_secondary_click { "enabled" } else { "disabled" }
                        )
                    } else {
                        format!(
                            "Two-finger secondary click {} in macOS preferences. Open Trackpad Settings if macOS does not reload Multi-Touch immediately.",
                            if settings.two_finger_secondary_click { "enabled" } else { "disabled" }
                        )
                    }
                } else {
                    format!(
                        "Two-finger secondary click {} in macOS preferences{suffix}",
                        if settings.two_finger_secondary_click { "enabled" } else { "disabled" }
                    )
                },
            }
        }
        "trackpadSpeed" => {
            let q16 = slider_to_tracking_q16(settings.tracking_speed);
            let float_val = (q16 as f64) / 65536.0;
            let live_svc = info.detected && set_hid_i64_for_trackpad("HIDTrackpadAcceleration", q16);
            let live_global = info.detected && set_hid_i64_global("HIDTrackpadAcceleration", q16);
            write_pref_f64(GLOBAL_PREFS_DOMAIN, "com.apple.trackpad.scaling", float_val);
            ApplySettingReport {
                applied_live: live_svc || live_global,
                persisted: true,
                scope: SettingScope::SystemWide,
                requires_system_settings: false,
                message: if info.detected {
                    format!(
                        "Trackpad tracking speed set to {} ({:.2}×).",
                        settings.tracking_speed, float_val
                    )
                } else {
                    format!(
                        "Trackpad tracking speed saved at {} ({:.2}×){suffix}",
                        settings.tracking_speed, float_val
                    )
                },
            }
        }
        _ => ApplySettingReport {
            applied_live: false,
            persisted: true,
            scope: SettingScope::SystemWide,
            requires_system_settings: false,
            message: format!("Saved trackpad setting ({setting_id})."),
        },
    }
}

/// Non-destructive live HID verification: reads current `HIDMouseAcceleration` for the given device,
/// writes a temporary adjacent value, verifies readback, and immediately restores the original value.
pub fn verify_live_hid_write_roundtrip(device: Option<&MouseDevice>) -> Result<(i64, i64, i64), String> {
    let original = read_hid_i64_for_device(device, "HIDMouseAcceleration")
        .ok_or_else(|| "Could not read HIDMouseAcceleration".to_string())?;
    let probe_val = if original == 45056 { 57344 } else { 45056 };

    let wrote_svc = set_hid_i64_for_device(device, "HIDMouseAcceleration", probe_val);
    let wrote_global = if !wrote_svc {
        set_hid_i64_global("HIDMouseAcceleration", probe_val)
    } else {
        false
    };
    if !wrote_svc && !wrote_global {
        return Err("IOHIDServiceClientSetProperty / IOHIDEventSystemClientSetProperty returned false".to_string());
    }

    let after_write = read_hid_i64_for_device(device, "HIDMouseAcceleration").unwrap_or(-1);

    // Immediately restore original value regardless of readback.
    let _ = set_hid_i64_for_device(device, "HIDMouseAcceleration", original);
    let _ = set_hid_i64_global("HIDMouseAcceleration", original);
    let after_restore = read_hid_i64_for_device(device, "HIDMouseAcceleration").unwrap_or(-1);

    Ok((original, after_write, after_restore))
}

// --- Low-level HID Event System & CFPreferences helpers ---

fn read_hid_i64_global(key: &str) -> Option<i64> {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return None;
        }
        let cf_key = CFString::new(key);
        let raw = ffi::IOHIDEventSystemClientCopyProperty(client, cf_key.as_concrete_TypeRef());
        let val = if !raw.is_null() {
            let cf = CFType::wrap_under_create_rule(raw);
            cf_to_i64(&cf)
        } else {
            None
        };
        CFRelease(client as *const c_void);
        val
    }
}

fn set_hid_i64_global(key: &str, value: i64) -> bool {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return false;
        }
        let cf_key = CFString::new(key);
        let cf_num = CFNumber::from(value);
        let ok = ffi::IOHIDEventSystemClientSetProperty(
            client,
            cf_key.as_concrete_TypeRef(),
            cf_num.as_CFTypeRef(),
        ) != 0;
        CFRelease(client as *const c_void);
        ok
    }
}

fn read_hid_i64_for_device(device: Option<&MouseDevice>, key: &str) -> Option<i64> {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return None;
        }
        let mut found: Option<i64> = None;
        let services_ref = ffi::IOHIDEventSystemClientCopyServices(client);
        if !services_ref.is_null() {
            let services = CFArray::<*const c_void>::wrap_under_create_rule(services_ref);
            let cf_key = CFString::new(key);
            for idx in 0..services.len() {
                let Some(svc_ptr) = services.get(idx) else {
                    continue;
                };
                let svc = *svc_ptr as ffi::IOHIDServiceClientRef;
                if svc.is_null() {
                    continue;
                }
                if !service_matches_mouse(svc, device) {
                    continue;
                }
                let raw = ffi::IOHIDServiceClientCopyProperty(svc, cf_key.as_concrete_TypeRef());
                if !raw.is_null() {
                    let cf = CFType::wrap_under_create_rule(raw);
                    if let Some(num) = cf_to_i64(&cf) {
                        found = Some(num);
                        break;
                    }
                }
            }
        }
        CFRelease(client as *const c_void);
        found.or_else(|| read_hid_i64_global(key))
    }
}

fn set_hid_i64_for_device(device: Option<&MouseDevice>, key: &str, value: i64) -> bool {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return false;
        }
        let mut applied_any = false;
        let services_ref = ffi::IOHIDEventSystemClientCopyServices(client);
        if !services_ref.is_null() {
            let services = CFArray::<*const c_void>::wrap_under_create_rule(services_ref);
            let cf_key = CFString::new(key);
            let cf_num = CFNumber::from(value);
            for idx in 0..services.len() {
                let Some(svc_ptr) = services.get(idx) else {
                    continue;
                };
                let svc = *svc_ptr as ffi::IOHIDServiceClientRef;
                if svc.is_null() {
                    continue;
                }
                if !service_matches_mouse(svc, device) {
                    continue;
                }
                if ffi::IOHIDServiceClientSetProperty(
                    svc,
                    cf_key.as_concrete_TypeRef(),
                    cf_num.as_CFTypeRef(),
                ) != 0
                {
                    applied_any = true;
                }
            }
        }
        CFRelease(client as *const c_void);
        applied_any
    }
}

unsafe fn service_matches_mouse(
    svc: ffi::IOHIDServiceClientRef,
    device: Option<&MouseDevice>,
) -> bool {
    let conforms_mouse =
        ffi::IOHIDServiceClientConformsTo(svc, ffi::kHIDPage_GenericDesktop, ffi::kHIDUsage_GD_Mouse)
            != 0;
    if !conforms_mouse {
        return false;
    }
    let Some(dev) = device else {
        return true;
    };
    if dev.vendor_id == 0 && dev.product_id == 0 {
        return true;
    }
    let vid = service_copy_i64(svc, "VendorID").unwrap_or(0) as u32;
    let pid = service_copy_i64(svc, "ProductID").unwrap_or(0) as u32;
    if vid != dev.vendor_id || pid != dev.product_id {
        return false;
    }
    if dev.location_id != 0 {
        if let Some(loc) = service_copy_i64(svc, "LocationID") {
            if (loc as u32) != dev.location_id {
                return false;
            }
        }
    }
    true
}

unsafe fn service_copy_i64(svc: ffi::IOHIDServiceClientRef, key: &str) -> Option<i64> {
    let cf_key = CFString::new(key);
    let raw = ffi::IOHIDServiceClientCopyProperty(svc, cf_key.as_concrete_TypeRef());
    if raw.is_null() {
        return None;
    }
    let cf = CFType::wrap_under_create_rule(raw);
    cf_to_i64(&cf)
}

unsafe fn service_copy_string(svc: ffi::IOHIDServiceClientRef, key: &str) -> Option<String> {
    let cf_key = CFString::new(key);
    let raw = ffi::IOHIDServiceClientCopyProperty(svc, cf_key.as_concrete_TypeRef());
    if raw.is_null() {
        return None;
    }
    let cf = CFType::wrap_under_create_rule(raw);
    cf.downcast::<CFString>().map(|s| s.to_string())
}

unsafe fn service_is_trackpad(svc: ffi::IOHIDServiceClientRef) -> bool {
    let product = service_copy_string(svc, "Product")
        .unwrap_or_default()
        .to_lowercase();
    if product.contains("mouse") || product.contains("touch bar") {
        return false;
    }
    if product.contains("trackpad") {
        return true;
    }
    let built_in = service_copy_i64(svc, "Built-In").unwrap_or(0) != 0
        || service_copy_i64(svc, "MT Built-In").unwrap_or(0) != 0;
    if !built_in {
        return false;
    }
    ffi::IOHIDServiceClientConformsTo(svc, ffi::kHIDPage_Digitizer, ffi::kHIDUsage_Dig_TouchPad) != 0
        || service_copy_i64(svc, "ActuateDetents").is_some()
}

fn read_hid_i64_for_trackpad(key: &str) -> Option<i64> {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return None;
        }
        let mut found: Option<i64> = None;
        let services_ref = ffi::IOHIDEventSystemClientCopyServices(client);
        if !services_ref.is_null() {
            let services = CFArray::<*const c_void>::wrap_under_create_rule(services_ref);
            let cf_key = CFString::new(key);
            for idx in 0..services.len() {
                let Some(svc_ptr) = services.get(idx) else {
                    continue;
                };
                let svc = *svc_ptr as ffi::IOHIDServiceClientRef;
                if svc.is_null() || !service_is_trackpad(svc) {
                    continue;
                }
                let raw = ffi::IOHIDServiceClientCopyProperty(svc, cf_key.as_concrete_TypeRef());
                if !raw.is_null() {
                    let cf = CFType::wrap_under_create_rule(raw);
                    if let Some(num) = cf_to_i64(&cf) {
                        found = Some(num);
                        break;
                    }
                }
            }
        }
        CFRelease(client as *const c_void);
        found
    }
}

fn set_hid_i64_for_trackpad(key: &str, value: i64) -> bool {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return false;
        }
        let mut applied_any = false;
        let services_ref = ffi::IOHIDEventSystemClientCopyServices(client);
        if !services_ref.is_null() {
            let services = CFArray::<*const c_void>::wrap_under_create_rule(services_ref);
            let cf_key = CFString::new(key);
            let cf_num = CFNumber::from(value);
            for idx in 0..services.len() {
                let Some(svc_ptr) = services.get(idx) else {
                    continue;
                };
                let svc = *svc_ptr as ffi::IOHIDServiceClientRef;
                if svc.is_null() || !service_is_trackpad(svc) {
                    continue;
                }
                if ffi::IOHIDServiceClientSetProperty(
                    svc,
                    cf_key.as_concrete_TypeRef(),
                    cf_num.as_CFTypeRef(),
                ) != 0
                {
                    applied_any = true;
                }
            }
        }
        CFRelease(client as *const c_void);
        applied_any
    }
}

fn cf_to_i64(cf: &CFType) -> Option<i64> {
    if let Some(n) = cf.downcast::<CFNumber>() {
        return n.to_i64();
    }
    if let Some(b) = cf.downcast::<CFBoolean>() {
        return Some(i64::from(bool::from(b)));
    }
    None
}

fn read_pref_bool(domain: &str, key: &str) -> Option<bool> {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let raw = ffi::CFPreferencesCopyAppValue(cf_key.as_concrete_TypeRef(), cf_dom.as_concrete_TypeRef());
        if raw.is_null() {
            return None;
        }
        let cf = CFType::wrap_under_create_rule(raw);
        if let Some(b) = cf.downcast::<CFBoolean>() {
            return Some(bool::from(b));
        }
        if let Some(n) = cf.downcast::<CFNumber>() {
            return n.to_i64().map(|v| v != 0);
        }
        None
    }
}

fn read_pref_i64(domain: &str, key: &str) -> Option<i64> {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let raw = ffi::CFPreferencesCopyAppValue(cf_key.as_concrete_TypeRef(), cf_dom.as_concrete_TypeRef());
        if raw.is_null() {
            return None;
        }
        let cf = CFType::wrap_under_create_rule(raw);
        cf_to_i64(&cf)
    }
}

fn read_pref_f64(domain: &str, key: &str) -> Option<f64> {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let raw = ffi::CFPreferencesCopyAppValue(cf_key.as_concrete_TypeRef(), cf_dom.as_concrete_TypeRef());
        if raw.is_null() {
            return None;
        }
        let cf = CFType::wrap_under_create_rule(raw);
        if let Some(n) = cf.downcast::<CFNumber>() {
            return n.to_f64();
        }
        None
    }
}

fn write_pref_bool(domain: &str, key: &str, value: bool) {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let cf_val = if value {
            CFBoolean::true_value()
        } else {
            CFBoolean::false_value()
        };
        ffi::CFPreferencesSetAppValue(
            cf_key.as_concrete_TypeRef(),
            cf_val.as_CFTypeRef(),
            cf_dom.as_concrete_TypeRef(),
        );
        ffi::CFPreferencesAppSynchronize(cf_dom.as_concrete_TypeRef());
    }
}

fn write_pref_i64(domain: &str, key: &str, value: i64) {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let cf_val = CFNumber::from(value);
        ffi::CFPreferencesSetAppValue(
            cf_key.as_concrete_TypeRef(),
            cf_val.as_CFTypeRef(),
            cf_dom.as_concrete_TypeRef(),
        );
        ffi::CFPreferencesAppSynchronize(cf_dom.as_concrete_TypeRef());
    }
}

fn write_pref_f64(domain: &str, key: &str, value: f64) {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let cf_val = CFNumber::from(value);
        ffi::CFPreferencesSetAppValue(
            cf_key.as_concrete_TypeRef(),
            cf_val.as_CFTypeRef(),
            cf_dom.as_concrete_TypeRef(),
        );
        ffi::CFPreferencesAppSynchronize(cf_dom.as_concrete_TypeRef());
    }
}

fn write_pref_string(domain: &str, key: &str, value: &str) {
    unsafe {
        let cf_key = CFString::new(key);
        let cf_dom = CFString::new(domain);
        let cf_val = CFString::new(value);
        ffi::CFPreferencesSetAppValue(
            cf_key.as_concrete_TypeRef(),
            cf_val.as_CFTypeRef(),
            cf_dom.as_concrete_TypeRef(),
        );
        ffi::CFPreferencesAppSynchronize(cf_dom.as_concrete_TypeRef());
    }
}
