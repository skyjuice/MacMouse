use crate::macos::sensor::HardwareSensorInfo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Category of mouse hardware, used to tailor visible controls and defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceKind {
    MagicMouse,
    StandardMouse,
    GamingMouse,
}

impl DeviceKind {
    pub fn description(self) -> &'static str {
        match self {
            DeviceKind::MagicMouse => "Multi-Touch surface",
            DeviceKind::StandardMouse => "Two buttons and a scroll wheel",
            DeviceKind::GamingMouse => "Side buttons and programmable controls",
        }
    }
}

/// Side-button physical layout preset for gaming / multi-button mice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ButtonLayout {
    #[serde(rename = "2")]
    Two = 2,
    #[serde(rename = "6")]
    Six = 6,
    #[serde(rename = "12")]
    Twelve = 12,
}

impl ButtonLayout {
    pub fn count(self) -> usize {
        match self {
            ButtonLayout::Two => 2,
            ButtonLayout::Six => 6,
            ButtonLayout::Twelve => 12,
        }
    }

    pub fn from_count(count: usize) -> Self {
        match count {
            6 => ButtonLayout::Six,
            12 => ButtonLayout::Twelve,
            _ => ButtonLayout::Two,
        }
    }

    pub fn as_key(self) -> &'static str {
        match self {
            ButtonLayout::Two => "2",
            ButtonLayout::Six => "6",
            ButtonLayout::Twelve => "12",
        }
    }
}

impl Default for ButtonLayout {
    fn default() -> Self {
        ButtonLayout::Two
    }
}

/// User-defined keyboard shortcut bound to a mouse button (`CustomShortcut` action).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomShortcut {
    /// macOS Carbon virtual keycode (`CGKeyCode`, e.g. `0x08` = C, `0x09` = V, `0x31` = Space).
    pub keycode: u16,
    /// Human-readable macOS shortcut label (e.g. `"⌘⇧T"`, `"⌃Tab"`, `"F5"`).
    pub display: String,
    #[serde(default)]
    pub command: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub option: bool,
    #[serde(default)]
    pub control: bool,
}

/// Assignable action for gaming mouse side buttons and scroll wheel click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonAction {
    #[serde(rename = "Back")]
    Back,
    #[serde(rename = "Forward")]
    Forward,
    #[serde(rename = "Middle click")]
    MiddleClick,
    #[serde(rename = "Copy (⌘C)")]
    Copy,
    #[serde(rename = "Paste (⌘V)")]
    Paste,
    #[serde(rename = "Cut (⌘X)")]
    Cut,
    #[serde(rename = "Undo (⌘Z)")]
    Undo,
    #[serde(rename = "Screenshot (⌘⇧4)")]
    Screenshot,
    #[serde(rename = "Spotlight (⌘Space)")]
    Spotlight,
    #[serde(rename = "Cycle DPI levels")]
    CycleDpi,
    #[serde(rename = "Custom shortcut")]
    CustomShortcut,
    #[serde(rename = "Disabled")]
    Disabled,
}

/// Direction mode for wheel scroll axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WheelDirection {
    Standard,
    Reversed,
}

impl Default for WheelDirection {
    fn default() -> Self {
        WheelDirection::Standard
    }
}

/// Secondary click behavior exposed by macOS HIDPointerButtonMode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecondaryClickMode {
    #[serde(rename = "Off")]
    Off,
    #[serde(rename = "Click right side")]
    ClickRightSide,
    #[serde(rename = "Click left side")]
    ClickLeftSide,
}

impl Default for SecondaryClickMode {
    fn default() -> Self {
        SecondaryClickMode::ClickRightSide
    }
}

/// Magic Mouse page swipe gesture options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwipePagesMode {
    #[serde(rename = "Off")]
    Off,
    #[serde(rename = "One finger")]
    OneFinger,
    #[serde(rename = "Two fingers")]
    TwoFingers,
    #[serde(rename = "One or two fingers")]
    OneOrTwoFingers,
}

impl Default for SwipePagesMode {
    fn default() -> Self {
        SwipePagesMode::OneFinger
    }
}

/// Explicit capabilities discovered for a specific mouse device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCapabilities {
    pub tracking_speed: bool,
    pub pointer_acceleration: bool,
    pub secondary_click: bool,
    pub smart_zoom: bool,
    pub magic_gestures: bool,
    pub scroll_inertia: bool,
    pub independent_scroll_axes: bool,
    pub button_remapping: bool,
    pub wheel_click: bool,
    /// True when DPI presets & DPI cycling are active (either via verified hardware firmware protocol
    /// OR via MacMouse's native macOS Sensor Engine for gaming mice).
    pub hardware_dpi: bool,
    /// True when polling rate control is active (hardware protocol or software coalescing up to USB ceiling).
    pub hardware_polling_rate: bool,
    /// True ONLY when direct vendor firmware EEPROM writes are verified & enabled.
    #[serde(default)]
    pub direct_firmware_write: bool,
    pub detected_button_count: u32,
    pub has_horizontal_wheel: bool,
    pub dpi_presets: Vec<u32>,
    pub polling_rates_hz: Vec<u32>,
    pub hardware_protocol_note: String,
}

/// Stable identifier status for per-device profile persistence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceIdentity {
    /// Deterministic storage key (e.g. `usb:0c45:769b:sn:ABC` or `usb:0c45:769b:loc:02130000`).
    pub stable_id: String,
    /// True when backed by a serial number or unique vendor+product+transport identifier.
    pub is_stable: bool,
    /// Human explanation of how the device is identified.
    pub identity_source: String,
}

/// A connected (or explicitly marked simulated preview) mouse device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseDevice {
    pub id: String,
    pub identity: DeviceIdentity,
    pub name: String,
    pub manufacturer: String,
    pub vendor_id: u32,
    pub product_id: u32,
    pub location_id: u32,
    pub registry_id: u64,
    pub serial_number: Option<String>,
    pub transport: String,
    pub kind: DeviceKind,
    pub is_simulated: bool,
    pub is_connected: bool,
    pub description: String,
    pub capabilities: DeviceCapabilities,
    #[serde(default)]
    pub sensor: HardwareSensorInfo,
}

/// macOS TCC permission states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccessState {
    Granted,
    Denied,
    NotDetermined,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionStatus {
    pub input_monitoring: AccessState,
    pub accessibility: AccessState,
    pub event_tap_active: bool,
    pub hid_listener_active: bool,
    pub remapping_bypassed: bool,
}

fn default_base_dpi() -> u32 {
    800
}
fn default_target_dpi() -> u32 {
    800
}
fn default_dpi_stages() -> Vec<u32> {
    vec![400, 800, 1600, 3200]
}
fn default_polling_hz() -> u32 {
    1000
}

/// Per-device pointer configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerSettings {
    /// 1..=10 UI slider mapped to macOS HIDMouseAcceleration (Q16.16) / com.apple.mouse.scaling.
    pub tracking_speed: u8,
    /// System-wide macOS 14+ pointer acceleration toggle (`HIDUseLinearScalingMouseAcceleration`).
    pub pointer_acceleration: bool,
    /// Active DPI preset label (e.g. `"800 DPI"`).
    pub dpi_preset: String,
    /// Numeric target effective DPI (`200..=6400`), kept distinct from Tracking speed.
    #[serde(default = "default_target_dpi")]
    pub target_dpi: u32,
    /// Reference physical hardware DPI currently active on the mouse (`200..=16000`).
    #[serde(default = "default_base_dpi")]
    pub base_hardware_dpi: u32,
    /// 4 customizable DPI stages cycled by the `Cycle DPI levels` button action.
    #[serde(default = "default_dpi_stages")]
    pub dpi_stages: Vec<u32>,
    /// Active polling rate label (e.g. `"1000 Hz"`).
    pub polling_rate: String,
    /// Numeric target polling rate (Hz), capped to the hardware USB `ReportInterval` ceiling.
    #[serde(default = "default_polling_hz")]
    pub polling_rate_hz: u32,
    /// macOS `HIDPointerButtonMode`.
    pub secondary_click: SecondaryClickMode,
    /// Magic Mouse single-finger double-tap Smart Zoom.
    pub smart_zoom: bool,
}

impl Default for PointerSettings {
    fn default() -> Self {
        Self {
            tracking_speed: 6,
            pointer_acceleration: true,
            dpi_preset: "800 DPI".to_string(),
            target_dpi: default_target_dpi(),
            base_hardware_dpi: default_base_dpi(),
            dpi_stages: default_dpi_stages(),
            polling_rate: "1000 Hz".to_string(),
            polling_rate_hz: default_polling_hz(),
            secondary_click: SecondaryClickMode::ClickRightSide,
            smart_zoom: true,
        }
    }
}

fn default_true_flag() -> bool {
    true
}

/// Per-device scrolling configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScrollSettings {
    pub mouse_scroll: bool,
    pub natural_scrolling: bool,
    pub vertical_direction: WheelDirection,
    pub horizontal_direction: WheelDirection,
    pub swap_axes: bool,
    /// 1..=10 UI slider for Magic/Standard macOS scroll speed.
    pub scroll_speed: u8,
    /// 1..=10 UI slider for vertical scroll sensitivity transform.
    pub vertical_speed: u8,
    /// 1..=10 UI slider for horizontal scroll sensitivity transform.
    pub horizontal_speed: u8,
    /// Magic Mouse scroll inertia (`MouseMomentumScroll`).
    pub inertia: bool,
    /// Whether live CGEventTap scroll transformation is enabled for this device.
    pub enable_custom_scroll_transform: bool,
    /// Keep continuous MacBook Trackpad / Magic Trackpad two-finger scrolling
    /// (`kCGScrollWheelEventIsContinuous == 1`) untouched when custom mouse scroll transforms run.
    #[serde(default = "default_true_flag")]
    pub preserve_trackpad_scroll: bool,
}

impl Default for ScrollSettings {
    fn default() -> Self {
        Self {
            mouse_scroll: true,
            natural_scrolling: true,
            vertical_direction: WheelDirection::Standard,
            horizontal_direction: WheelDirection::Standard,
            swap_axes: false,
            scroll_speed: 5,
            vertical_speed: 5,
            horizontal_speed: 5,
            inertia: true,
            enable_custom_scroll_transform: false,
            preserve_trackpad_scroll: true,
        }
    }
}

/// MacBook built-in Trackpad & Apple Magic Trackpad settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackpadSettings {
    /// Tap to click (`com.apple.AppleMultitouchTrackpad` `Clicking` + `.GlobalPreferences` `com.apple.mouse.tapBehavior`).
    pub tap_to_click: bool,
    /// Secondary click with two fingers (`com.apple.AppleMultitouchTrackpad` `TrackpadRightClick`).
    pub two_finger_secondary_click: bool,
    /// 1..=10 UI slider mapped to `HIDTrackpadAcceleration` / `.GlobalPreferences` `com.apple.trackpad.scaling`.
    pub tracking_speed: u8,
}

impl Default for TrackpadSettings {
    fn default() -> Self {
        Self {
            tap_to_click: true,
            two_finger_secondary_click: true,
            tracking_speed: 5,
        }
    }
}

/// Detected built-in MacBook Trackpad or external Apple Magic Trackpad (via IOKit Registry, zero TCC prompt).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackpadInfo {
    pub detected: bool,
    pub built_in: bool,
    pub name: Option<String>,
    pub transport: Option<String>,
}

/// Magic Mouse gesture configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GestureSettings {
    pub swipe_pages: SwipePagesMode,
    pub swipe_full_screen_apps: bool,
    pub mission_control: bool,
}

impl Default for GestureSettings {
    fn default() -> Self {
        Self {
            swipe_pages: SwipePagesMode::OneFinger,
            swipe_full_screen_apps: true,
            mission_control: true,
        }
    }
}

/// Shared / system-wide Accessibility settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessibilitySettings {
    /// 1..=10 UI slider mapped to `HIDClickTime` / `com.apple.mouse.doubleClickThreshold`.
    pub double_click_speed: u8,
    /// `.GlobalPreferences` `com.apple.springing.enabled`.
    pub spring_loading: bool,
    /// 1..=10 UI slider mapped to `com.apple.springing.delay`.
    pub spring_loading_speed: u8,
    /// System Settings managed (read-only reflection where accessible).
    pub ignore_built_in_trackpad: bool,
    pub mouse_keys: bool,
    pub mouse_keys_delay: u8,
    pub mouse_keys_speed: u8,
    pub alternate_pointer_actions: bool,
    pub head_pointer: bool,
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            double_click_speed: 5,
            spring_loading: true,
            spring_loading_speed: 5,
            ignore_built_in_trackpad: false,
            mouse_keys: false,
            mouse_keys_delay: 5,
            mouse_keys_speed: 5,
            alternate_pointer_actions: false,
            head_pointer: false,
        }
    }
}

/// Logical slot identifiers matching `index.html`.
pub fn side_button_slot_id(side_number: usize) -> String {
    match side_number {
        1 => "rearSide".to_string(),
        2 => "frontSide".to_string(),
        n => format!("sideButton{n}"),
    }
}

pub const WHEEL_CLICK_SLOT_ID: &str = "wheelClick";

/// Assignments for a single side-button layout (2, 6, or 12) + wheel click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutAssignments {
    /// Slot ID (`rearSide`, `frontSide`, `sideButton3`..`sideButton12`, `wheelClick`) -> action.
    pub actions: BTreeMap<String, ButtonAction>,
    /// Optional user-defined keyboard shortcut per slot when action is `ButtonAction::CustomShortcut`.
    #[serde(default)]
    pub custom_shortcuts: BTreeMap<String, CustomShortcut>,
}

impl LayoutAssignments {
    pub fn defaults_for(layout: ButtonLayout) -> Self {
        let mut actions = BTreeMap::new();
        for idx in 1..=layout.count() {
            let action = match idx {
                1 => ButtonAction::Back,
                2 => ButtonAction::Forward,
                _ => ButtonAction::Disabled,
            };
            actions.insert(side_button_slot_id(idx), action);
        }
        actions.insert(WHEEL_CLICK_SLOT_ID.to_string(), ButtonAction::MiddleClick);
        Self {
            actions,
            custom_shortcuts: BTreeMap::new(),
        }
    }
}

/// Calibration maps raw HID button usages (1-based USB HID Button Page 0x09 usage)
/// or macOS CGEvent button numbers (0-based) to logical slot IDs (`rearSide`, `sideButton3`, etc.).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalibrationMap {
    /// Logical slot ID -> raw 1-based HID button usage (Button page 0x09).
    /// Note: CGEvent buttonNumber = hid_usage - 1 for standard mice (Usage 1=Left=CG 0, Usage 2=Right=CG 1, Usage 3=Middle=CG 2, Usage 4=Back=CG 3, Usage 5=Forward=CG 4).
    pub slot_to_hid_usage: BTreeMap<String, u32>,
}

impl CalibrationMap {
    /// Returns the default known HID button usages for standard controls:
    /// - wheelClick -> HID usage 3 (CG button 2)
    /// - rearSide -> HID usage 4 (CG button 3, Back)
    /// - frontSide -> HID usage 5 (CG button 4, Forward)
    /// Higher side buttons (3..12) remain uncalibrated unless detected or manually calibrated.
    pub fn standard_defaults() -> Self {
        let mut slot_to_hid_usage = BTreeMap::new();
        slot_to_hid_usage.insert(WHEEL_CLICK_SLOT_ID.to_string(), 3);
        slot_to_hid_usage.insert("rearSide".to_string(), 4);
        slot_to_hid_usage.insert("frontSide".to_string(), 5);
        Self { slot_to_hid_usage }
    }

    pub fn slot_for_hid_usage(&self, hid_usage: u32) -> Option<&str> {
        self.slot_to_hid_usage
            .iter()
            .find_map(|(slot, &usage)| if usage == hid_usage { Some(slot.as_str()) } else { None })
    }
}

/// Complete per-device button configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ButtonProfile {
    pub active_layout: ButtonLayout,
    pub remapping_enabled: bool,
    /// Map keyed by layout key ("2", "6", "12").
    pub layouts: BTreeMap<String, LayoutAssignments>,
    /// Physical button calibration for this device.
    pub calibration: CalibrationMap,
}

impl Default for ButtonProfile {
    fn default() -> Self {
        let mut layouts = BTreeMap::new();
        layouts.insert(
            ButtonLayout::Two.as_key().to_string(),
            LayoutAssignments::defaults_for(ButtonLayout::Two),
        );
        layouts.insert(
            ButtonLayout::Six.as_key().to_string(),
            LayoutAssignments::defaults_for(ButtonLayout::Six),
        );
        layouts.insert(
            ButtonLayout::Twelve.as_key().to_string(),
            LayoutAssignments::defaults_for(ButtonLayout::Twelve),
        );
        Self {
            active_layout: ButtonLayout::Two,
            remapping_enabled: false,
            layouts,
            calibration: CalibrationMap::standard_defaults(),
        }
    }
}

impl ButtonProfile {
    pub fn current_assignments(&self) -> LayoutAssignments {
        self.layouts
            .get(self.active_layout.as_key())
            .cloned()
            .unwrap_or_else(|| LayoutAssignments::defaults_for(self.active_layout))
    }

    pub fn current_assignments_mut(&mut self) -> &mut LayoutAssignments {
        let layout = self.active_layout;
        self.layouts
            .entry(layout.as_key().to_string())
            .or_insert_with(|| LayoutAssignments::defaults_for(layout))
    }

    pub fn reset_current_layout(&mut self) {
        let layout = self.active_layout;
        self.layouts
            .insert(layout.as_key().to_string(), LayoutAssignments::defaults_for(layout));
    }
}

/// Per-device stored settings profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfile {
    pub device_name: String,
    pub pointer: PointerSettings,
    pub scroll: ScrollSettings,
    pub gestures: GestureSettings,
    pub buttons: ButtonProfile,
}

impl Default for DeviceProfile {
    fn default() -> Self {
        Self {
            device_name: "Unknown Mouse".to_string(),
            pointer: PointerSettings::default(),
            scroll: ScrollSettings::default(),
            gestures: GestureSettings::default(),
            buttons: ButtonProfile::default(),
        }
    }
}

/// Visual surface style inspired by MacBar (`frosted` satin vs `liquid` luminous glass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceStyle {
    Frosted,
    Liquid,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        SurfaceStyle::Liquid
    }
}

/// Appearance mode: follow macOS automatically or force Light / Dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppearanceMode {
    Auto,
    Light,
    Dark,
}

impl Default for AppearanceMode {
    fn default() -> Self {
        AppearanceMode::Auto
    }
}

fn default_glass_opacity() -> u8 {
    68
}

fn default_keep_running_in_menubar() -> bool {
    true
}

/// Root persisted application configuration (`settings.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub schema_version: u32,
    #[serde(default)]
    pub surface_style: SurfaceStyle,
    #[serde(default)]
    pub appearance_mode: AppearanceMode,
    /// 0..=100 percentage controlling window glass opacity (0 = most transparent, 100 = solid).
    #[serde(default = "default_glass_opacity")]
    pub glass_opacity: u8,
    /// When true, closing the window (`×` / `⌘W`) hides MacMouse to the Menu Bar so live remapping & scroll transforms keep running.
    #[serde(default = "default_keep_running_in_menubar")]
    pub keep_running_in_menubar: bool,
    pub last_selected_device_id: Option<String>,
    pub shared_accessibility: AccessibilitySettings,
    #[serde(default)]
    pub trackpad: TrackpadSettings,
    pub devices: BTreeMap<String, DeviceProfile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            surface_style: SurfaceStyle::Liquid,
            appearance_mode: AppearanceMode::Auto,
            glass_opacity: default_glass_opacity(),
            keep_running_in_menubar: default_keep_running_in_menubar(),
            last_selected_device_id: None,
            shared_accessibility: AccessibilitySettings::default(),
            trackpad: TrackpadSettings::default(),
            devices: BTreeMap::new(),
        }
    }
}

/// Event emitted to the interactive Button Tester when a physical button is pressed/released.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TesterButtonEvent {
    /// Device stable ID if attributed via IOHIDManager, or `"window"` for local AppKit/DOM fallback.
    pub device_id: String,
    pub device_name: String,
    /// Event source (`"hid"` for raw IOHIDManager, `"window"` for local window event).
    pub source: String,
    /// Human-readable input name (e.g. "Primary button", "Back button", "Extra button 6").
    pub input_name: String,
    /// USB HID Usage Page (e.g., `0x09` for Button page) when from raw HID.
    pub usage_page: u32,
    /// 1-based USB HID Button usage (`1` = Primary, `2` = Secondary, `3` = Middle, `4` = Back, `5` = Forward, `6+` = Extra).
    pub hid_usage: u32,
    /// 0-based macOS CGEvent button number (`hid_usage - 1`).
    pub cg_button_number: i64,
    /// True on button down, false on button up.
    pub pressed: bool,
    /// Physical model highlight target (`primary`, `secondary`, `wheelClick`, `rearSide`, `frontSide`, `sideButton3`..`sideButton12`)
    /// ONLY when confidently known or calibrated — `None` for uncalibrated extra buttons!
    pub matched_part: Option<String>,
    /// True if this button was matched via explicit calibration or known standard primary/secondary/wheel/back/forward code.
    pub is_calibrated: bool,
    /// Formatted raw code string (e.g. `HID 0x09:0x04 / CG button 3`).
    pub raw_code: String,
}
