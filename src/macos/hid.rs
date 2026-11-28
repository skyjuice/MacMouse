//! Real macOS mouse device enumeration, hotplug detection, capability discovery,
//! and opt-in raw HID button input listening.
//!
//! Privacy design:
//! - Device enumeration and connect/disconnect hotplug use the IOKit registry
//!   (`IOServiceGetMatchingServices` + `IOServiceAddMatchingNotification` on `IOHIDDevice`).
//!   This requires NO Input Monitoring permission and NEVER triggers an unsolicited TCC dialog.
//! - Raw HID button listening uses `IOHIDManagerOpen` + `IOHIDManagerRegisterInputValueCallback`
//!   ONLY when `IOHIDCheckAccess(kIOHIDRequestTypeListenEvent) == Granted` or when the user
//!   explicitly enables Input Monitoring for raw button observation.

use crate::macos::ffi;
use crate::macos::permissions;
use crate::model::{
    AccessState, DeviceCapabilities, DeviceIdentity, DeviceKind, MouseDevice, TrackpadInfo,
};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFMutableDictionary};
use core_foundation::number::CFNumber;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes, kCFRunLoopDefaultMode};
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFRelease, kCFAllocatorDefault};
use core_foundation_sys::dictionary::CFMutableDictionaryRef;
use std::collections::BTreeSet;
use std::ffi::{CString, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const APPLE_VENDOR_ID: u32 = 0x05AC;
const APPLE_BT_VENDOR_ID: u32 = 0x004C;

/// Raw HID button event produced by `IOHIDManagerRegisterInputValueCallback`.
#[derive(Debug, Clone)]
pub struct RawHidButtonEvent {
    pub device_stable_id: String,
    pub device_name: String,
    pub usage_page: u32,
    pub hid_usage: u32,
    pub pressed: bool,
}

/// Enumerates all currently connected physical mouse HID devices via the IOKit Registry
/// (no TCC Input Monitoring prompt triggered).
pub fn enumerate_connected_mice() -> Vec<MouseDevice> {
    let mut devices = Vec::new();
    let mut seen_registry_ids = BTreeSet::new();

    unsafe {
        let class_name = CString::new("IOHIDDevice").expect("static string");
        let matching = ffi::IOServiceMatching(class_name.as_ptr());
        if matching.is_null() {
            return devices;
        }

        let mut iterator: ffi::io_iterator_t = 0;
        let kr = ffi::IOServiceGetMatchingServices(
            ffi::kIOMainPortDefault,
            matching as _,
            &mut iterator,
        );
        if kr != ffi::kIOReturnSuccess {
            return devices;
        }

        loop {
            let service = ffi::IOIteratorNext(iterator);
            if service == 0 {
                break;
            }
            if let Some(mouse) = inspect_iohid_service(service) {
                if seen_registry_ids.insert(mouse.registry_id) {
                    devices.push(mouse);
                }
            }
            ffi::IOObjectRelease(service);
        }
        ffi::IOObjectRelease(iterator);
    }

    // Deduplicate multi-interface composite mice (e.g. a USB mouse exposing both a boot mouse
    // interface and a secondary HID interface on the same physical USB device) by keeping the
    // interface with the richest detected button count.
    deduplicate_mouse_interfaces(devices)
}

/// Detects a built-in MacBook Trackpad or external Apple Magic Trackpad via the IOKit Registry
/// (zero TCC Input Monitoring prompt triggered).
/// Prefers a built-in MacBook Trackpad if both built-in and external Magic Trackpad are attached.
pub fn detect_trackpad() -> TrackpadInfo {
    let mut best: Option<TrackpadInfo> = None;

    unsafe {
        let class_name = CString::new("IOHIDDevice").expect("static string");
        let matching = ffi::IOServiceMatching(class_name.as_ptr());
        if matching.is_null() {
            return TrackpadInfo::default();
        }

        let mut iterator: ffi::io_iterator_t = 0;
        let kr = ffi::IOServiceGetMatchingServices(
            ffi::kIOMainPortDefault,
            matching as _,
            &mut iterator,
        );
        if kr != ffi::kIOReturnSuccess {
            return TrackpadInfo::default();
        }

        loop {
            let service = ffi::IOIteratorNext(iterator);
            if service == 0 {
                break;
            }
            if let Some(candidate) = inspect_iohid_trackpad(service) {
                let replace = match &best {
                    None => true,
                    Some(prev) => candidate.built_in && !prev.built_in,
                };
                if replace {
                    best = Some(candidate);
                }
            }
            ffi::IOObjectRelease(service);
        }
        ffi::IOObjectRelease(iterator);
    }

    best.unwrap_or_default()
}

unsafe fn inspect_iohid_trackpad(service: ffi::io_service_t) -> Option<TrackpadInfo> {
    let mut props_ref: CFMutableDictionaryRef = std::ptr::null_mut();
    let kr = ffi::IORegistryEntryCreateCFProperties(
        service,
        &mut props_ref,
        kCFAllocatorDefault,
        0,
    );
    if kr != ffi::kIOReturnSuccess || props_ref.is_null() {
        return None;
    }

    let props = CFDictionary::<CFString, CFType>::wrap_under_create_rule(props_ref as _);

    let product = dict_get_string(&props, "Product")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    let product_lower = product.to_lowercase();

    // Never misidentify an external mouse or Touch Bar as a Trackpad.
    if product_lower.contains("mouse") || product_lower.contains("touch bar") {
        return None;
    }

    let built_in = dict_get_bool(&props, "Built-In").unwrap_or(false)
        || dict_get_bool(&props, "MT Built-In").unwrap_or(false);
    let transport = dict_get_string(&props, "Transport").filter(|s| !s.trim().is_empty());
    let primary_usage_page = dict_get_u32(&props, "PrimaryUsagePage").unwrap_or(0);
    let primary_usage = dict_get_u32(&props, "PrimaryUsage").unwrap_or(0);
    let has_actuate_detents = props.find(&CFString::new("ActuateDetents")).is_some();
    let has_mt_builtin = props.find(&CFString::new("MT Built-In")).is_some();

    let is_named_trackpad = product_lower.contains("trackpad");
    let is_builtin_multitouch = built_in
        && (has_actuate_detents
            || has_mt_builtin
            || (primary_usage_page == ffi::kHIDPage_Digitizer
                && primary_usage == ffi::kHIDUsage_Dig_TouchPad));

    if !is_named_trackpad && !is_builtin_multitouch {
        return None;
    }

    let display_name = if !product.is_empty() {
        product
    } else if built_in {
        "Built-in MacBook Trackpad".to_string()
    } else {
        "Apple Trackpad".to_string()
    };

    Some(TrackpadInfo {
        detected: true,
        built_in,
        name: Some(display_name),
        transport,
    })
}

fn deduplicate_mouse_interfaces(mut raw: Vec<MouseDevice>) -> Vec<MouseDevice> {
    raw.sort_by(|a, b| {
        b.capabilities
            .detected_button_count
            .cmp(&a.capabilities.detected_button_count)
            .then_with(|| a.registry_id.cmp(&b.registry_id))
    });

    let mut result: Vec<MouseDevice> = Vec::new();
    for dev in raw {
        if let Some(existing) = result.iter_mut().find(|d| {
            d.vendor_id == dev.vendor_id
                && d.product_id == dev.product_id
                && d.location_id == dev.location_id
                && d.serial_number == dev.serial_number
        }) {
            // Merge maximum detected button count / horizontal wheel capability across interfaces.
            if dev.capabilities.detected_button_count > existing.capabilities.detected_button_count {
                existing.capabilities.detected_button_count = dev.capabilities.detected_button_count;
            }
            if dev.capabilities.has_horizontal_wheel {
                existing.capabilities.has_horizontal_wheel = true;
            }
        } else {
            result.push(dev);
        }
    }

    result.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    result
}

unsafe fn inspect_iohid_service(service: ffi::io_service_t) -> Option<MouseDevice> {
    let mut props_ref: CFMutableDictionaryRef = std::ptr::null_mut();
    let kr = ffi::IORegistryEntryCreateCFProperties(
        service,
        &mut props_ref,
        kCFAllocatorDefault,
        0,
    );
    if kr != ffi::kIOReturnSuccess || props_ref.is_null() {
        return None;
    }

    let props = CFDictionary::<CFString, CFType>::wrap_under_create_rule(props_ref as _);

    let primary_usage_page = dict_get_u32(&props, "PrimaryUsagePage").unwrap_or(0);
    let primary_usage = dict_get_u32(&props, "PrimaryUsage").unwrap_or(0);
    let has_mouse_usage_pair = dict_has_mouse_usage(&props);

    // Filter to actual mouse/pointer HID devices (Generic Desktop Mouse=0x02).
    // Skip virtual keyboards that happen to report consumer/keyboard only, and skip built-in trackpads/SPU sensors.
    let is_mouse = (primary_usage_page == ffi::kHIDPage_GenericDesktop
        && primary_usage == ffi::kHIDUsage_GD_Mouse)
        || (primary_usage_page == ffi::kHIDPage_GenericDesktop
            && primary_usage == ffi::kHIDUsage_GD_Pointer
            && has_mouse_usage_pair);

    if !is_mouse {
        return None;
    }

    let built_in = dict_get_bool(&props, "Built-In").unwrap_or(false);
    let transport = dict_get_string(&props, "Transport").unwrap_or_else(|| "Unknown".to_string());
    let product = dict_get_string(&props, "Product")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "USB Mouse".to_string());
    let manufacturer = dict_get_string(&props, "Manufacturer")
        .map(|s| s.trim().to_string())
        .unwrap_or_default();

    // Ignore built-in internal sensors/trackpads or composite gaming keyboards whose mouse interface
    // is a keyboard macro endpoint unless it actually looks like a pointing device.
    let product_lower = product.to_lowercase();
    if built_in && !product_lower.contains("mouse") {
        return None;
    }
    if product_lower.contains("keyboard") && !product_lower.contains("mouse") {
        return None;
    }

    let vendor_id = dict_get_u32(&props, "VendorID").unwrap_or(0);
    let product_id = dict_get_u32(&props, "ProductID").unwrap_or(0);
    let location_id = dict_get_u32(&props, "LocationID").unwrap_or(0);
    let serial_number = dict_get_string(&props, "SerialNumber")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut registry_id: u64 = 0;
    ffi::IORegistryEntryGetRegistryEntryID(service, &mut registry_id);

    let (detected_button_count, has_horizontal_wheel) = extract_elements_summary(&props);

    let kind = classify_device_kind(
        vendor_id,
        product_id,
        &product,
        &manufacturer,
        detected_button_count,
    );

    let identity = build_device_identity(
        vendor_id,
        product_id,
        location_id,
        &transport,
        serial_number.as_deref(),
        &product,
    );

    let description = build_device_description(kind, &transport, detected_button_count);

    let mut device = MouseDevice {
        id: identity.stable_id.clone(),
        identity,
        name: product,
        manufacturer,
        vendor_id,
        product_id,
        location_id,
        registry_id,
        serial_number,
        transport,
        kind,
        is_simulated: false,
        is_connected: true,
        description,
        capabilities: build_capabilities(kind, detected_button_count, has_horizontal_wheel, false, 1000),
        sensor: crate::macos::sensor::HardwareSensorInfo::default(),
    };

    let sensor_info = crate::macos::sensor::inspect_hardware_sensor(&device);
    let polling_ceiling = sensor_info.hardware_polling_hz.unwrap_or(1000);
    if device.manufacturer.is_empty() && !sensor_info.usb_vendor_name.is_empty() {
        device.manufacturer = sensor_info.usb_vendor_name.clone();
    }
    device.capabilities = build_capabilities(
        kind,
        detected_button_count,
        has_horizontal_wheel,
        false,
        polling_ceiling,
    );
    device.capabilities.hardware_protocol_note = sensor_info.driver_note.clone();
    device.sensor = sensor_info;

    Some(device)
}

/// Classifies a detected mouse into Magic Mouse, Gaming Mouse (extra buttons > 3 or known gaming mouse),
/// or Standard Mouse.
pub fn classify_device_kind(
    vendor_id: u32,
    product_id: u32,
    product: &str,
    manufacturer: &str,
    detected_button_count: u32,
) -> DeviceKind {
    let combined = format!("{} {}", manufacturer, product).to_lowercase();

    // Apple Magic Mouse (Gen 1 PID 0x030D, Gen 2 / USB-C PIDs 0x0269 / 0x0323) or explicit Magic Mouse name.
    let is_apple_vendor = vendor_id == APPLE_VENDOR_ID || vendor_id == APPLE_BT_VENDOR_ID;
    if combined.contains("magic mouse")
        || (is_apple_vendor && matches!(product_id, 0x030D | 0x0269 | 0x0323))
    {
        return DeviceKind::MagicMouse;
    }

    // Gaming / multi-button mouse: > 3 detected buttons (e.g. Back/Forward side buttons)
    // or explicitly identified gaming mouse hardware.
    if detected_button_count >= 4 || combined.contains("gaming") || combined.contains("todak") {
        return DeviceKind::GamingMouse;
    }

    DeviceKind::StandardMouse
}

/// Builds a deterministic per-device storage identifier, clearly distinguishing stable
/// serial/hardware identifiers from transport/port fallback identifiers.
pub fn build_device_identity(
    vendor_id: u32,
    product_id: u32,
    location_id: u32,
    transport: &str,
    serial_number: Option<&str>,
    product: &str,
) -> DeviceIdentity {
    let transport_slug = transport.to_lowercase().replace(' ', "_");
    if let Some(serial) = serial_number.filter(|s| !s.trim().is_empty()) {
        let clean_serial: String = serial
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if !clean_serial.is_empty() {
            return DeviceIdentity {
                stable_id: format!(
                    "{transport_slug}:{vendor_id:04x}:{product_id:04x}:sn:{clean_serial}"
                ),
                is_stable: true,
                identity_source: "Vendor/Product ID + hardware serial number".to_string(),
            };
        }
    }

    if vendor_id != 0 || product_id != 0 {
        let slug: String = product
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        return DeviceIdentity {
            stable_id: format!("{transport_slug}:{vendor_id:04x}:{product_id:04x}:{slug}"),
            is_stable: true,
            identity_source: "Vendor/Product ID + model name (no hardware serial reported)"
                .to_string(),
        };
    }

    DeviceIdentity {
        stable_id: format!("{transport_slug}:loc:{location_id:08x}"),
        is_stable: false,
        identity_source: "Temporary bus location ID (no stable vendor/serial identifier)"
            .to_string(),
    }
}

pub fn build_capabilities(
    kind: DeviceKind,
    detected_button_count: u32,
    has_horizontal_wheel: bool,
    is_simulated: bool,
    polling_ceiling_hz: u32,
) -> DeviceCapabilities {
    // Gaming mice get full macOS Sensor Engine DPI presets, DPI stage cycling, and polling-rate
    // pacing up to their detected USB ReportInterval ceiling—keeping direct firmware EEPROM writes
    // explicitly false unless a verified vendor protocol is matched.
    let sensor_controls_enabled = kind == DeviceKind::GamingMouse;
    let direct_firmware_write = false;
    let hardware_protocol_note = if is_simulated && kind == DeviceKind::GamingMouse {
        "Simulated preview device: DPI presets and polling rate are simulated (no physical hardware connected).".to_string()
    } else if kind == DeviceKind::GamingMouse {
        format!(
            "macOS Sensor Engine active: applies effective DPI presets & DPI cycling via DriverKit linear scaling (distinct from Tracking speed) and paces report rate up to the detected {polling_ceiling_hz} Hz USB hardware ceiling without risking unverified firmware writes."
        )
    } else {
        "This mouse uses standard macOS pointer tracking.".to_string()
    };

    DeviceCapabilities {
        tracking_speed: true,
        pointer_acceleration: true,
        secondary_click: true,
        smart_zoom: kind == DeviceKind::MagicMouse,
        magic_gestures: kind == DeviceKind::MagicMouse,
        scroll_inertia: kind == DeviceKind::MagicMouse,
        independent_scroll_axes: true,
        button_remapping: kind == DeviceKind::GamingMouse || detected_button_count >= 3,
        wheel_click: kind != DeviceKind::MagicMouse,
        hardware_dpi: sensor_controls_enabled,
        hardware_polling_rate: sensor_controls_enabled,
        direct_firmware_write,
        detected_button_count,
        has_horizontal_wheel,
        dpi_presets: if sensor_controls_enabled {
            vec![400, 800, 1600, 3200]
        } else {
            Vec::new()
        },
        polling_rates_hz: if sensor_controls_enabled {
            crate::sensor::available_polling_rates(polling_ceiling_hz)
        } else {
            Vec::new()
        },
        hardware_protocol_note,
    }
}

fn build_device_description(kind: DeviceKind, transport: &str, button_count: u32) -> String {
    match kind {
        DeviceKind::MagicMouse => format!("Multi-Touch surface · {transport}"),
        DeviceKind::StandardMouse => {
            if button_count > 0 {
                format!("{button_count} buttons and a scroll wheel · {transport}")
            } else {
                format!("Two buttons and a scroll wheel · {transport}")
            }
        }
        DeviceKind::GamingMouse => {
            if button_count >= 4 {
                let side_count = button_count.saturating_sub(3);
                format!(
                    "{button_count} buttons detected ({side_count} extra + wheel) · {transport}"
                )
            } else {
                format!("Programmable buttons · {transport}")
            }
        }
    }
}

/// Builds clearly labeled Simulated Preview devices so users can explore Magic Mouse,
/// Standard Mouse, or Gaming Mouse controls even when that specific hardware isn't plugged in.
pub fn simulated_preview_devices() -> Vec<MouseDevice> {
    vec![
        MouseDevice {
            id: "sim:magic-mouse".to_string(),
            identity: DeviceIdentity {
                stable_id: "sim:magic-mouse".to_string(),
                is_stable: true,
                identity_source: "Simulated preview profile (not physical hardware)".to_string(),
            },
            name: "Magic Mouse (Simulated)".to_string(),
            manufacturer: "Apple (Simulated)".to_string(),
            vendor_id: APPLE_VENDOR_ID,
            product_id: 0x0269,
            location_id: 0,
            registry_id: 0,
            serial_number: None,
            transport: "Simulated".to_string(),
            kind: DeviceKind::MagicMouse,
            is_simulated: true,
            is_connected: false,
            description: "Simulated Multi-Touch surface (no hardware connected)".to_string(),
            capabilities: build_capabilities(DeviceKind::MagicMouse, 2, true, true, 125),
            sensor: crate::macos::sensor::HardwareSensorInfo {
                control_mode: crate::macos::sensor::SensorControlMode::Simulated,
                usb_vendor_name: "Apple (Simulated)".to_string(),
                report_interval_us: Some(8000),
                hardware_polling_hz: Some(125),
                pointer_resolution_cpi: Some(1300),
                pointer_resolution_q16: Some(1300 * 65536),
                has_vendor_config_interface: false,
                vendor_interface_summary: None,
                driver_note: "Simulated Magic Mouse preview.".to_string(),
            },
        },
        MouseDevice {
            id: "sim:standard-mouse".to_string(),
            identity: DeviceIdentity {
                stable_id: "sim:standard-mouse".to_string(),
                is_stable: true,
                identity_source: "Simulated preview profile (not physical hardware)".to_string(),
            },
            name: "Standard Mouse (Simulated)".to_string(),
            manufacturer: "Generic (Simulated)".to_string(),
            vendor_id: 0,
            product_id: 0,
            location_id: 0,
            registry_id: 0,
            serial_number: None,
            transport: "Simulated".to_string(),
            kind: DeviceKind::StandardMouse,
            is_simulated: true,
            is_connected: false,
            description: "Simulated two buttons and a scroll wheel".to_string(),
            capabilities: build_capabilities(DeviceKind::StandardMouse, 3, false, true, 125),
            sensor: crate::macos::sensor::HardwareSensorInfo {
                control_mode: crate::macos::sensor::SensorControlMode::Simulated,
                usb_vendor_name: "Generic (Simulated)".to_string(),
                report_interval_us: Some(8000),
                hardware_polling_hz: Some(125),
                pointer_resolution_cpi: Some(800),
                pointer_resolution_q16: Some(800 * 65536),
                has_vendor_config_interface: false,
                vendor_interface_summary: None,
                driver_note: "Simulated Standard Mouse preview.".to_string(),
            },
        },
        MouseDevice {
            id: "sim:gaming-mouse".to_string(),
            identity: DeviceIdentity {
                stable_id: "sim:gaming-mouse".to_string(),
                is_stable: true,
                identity_source: "Simulated preview profile (not physical hardware)".to_string(),
            },
            name: "Gaming Mouse (Simulated)".to_string(),
            manufacturer: "Demo Hardware (Simulated)".to_string(),
            vendor_id: 0,
            product_id: 0,
            location_id: 0,
            registry_id: 0,
            serial_number: None,
            transport: "Simulated".to_string(),
            kind: DeviceKind::GamingMouse,
            is_simulated: true,
            is_connected: false,
            description: "Simulated side buttons and sensor presets".to_string(),
            capabilities: build_capabilities(DeviceKind::GamingMouse, 5, true, true, 1000),
            sensor: crate::macos::sensor::HardwareSensorInfo {
                control_mode: crate::macos::sensor::SensorControlMode::Simulated,
                usb_vendor_name: "Demo Hardware (Simulated)".to_string(),
                report_interval_us: Some(1000),
                hardware_polling_hz: Some(1000),
                pointer_resolution_cpi: Some(800),
                pointer_resolution_q16: Some(800 * 65536),
                has_vendor_config_interface: false,
                vendor_interface_summary: None,
                driver_note: "Simulated Gaming Mouse preview.".to_string(),
            },
        },
    ]
}

fn dict_get_string(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
    let cf_key = CFString::new(key);
    let val = dict.find(&cf_key)?;
    val.downcast::<CFString>().map(|s| s.to_string())
}

fn dict_get_u32(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<u32> {
    let cf_key = CFString::new(key);
    let val = dict.find(&cf_key)?;
    let num = val.downcast::<CFNumber>()?;
    num.to_i64().map(|v| v as u32)
}

fn dict_get_bool(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<bool> {
    let cf_key = CFString::new(key);
    let val = dict.find(&cf_key)?;
    if let Some(b) = val.downcast::<core_foundation::boolean::CFBoolean>() {
        return Some(bool::from(b));
    }
    if let Some(n) = val.downcast::<CFNumber>() {
        return n.to_i64().map(|v| v != 0);
    }
    None
}

fn dict_has_mouse_usage(dict: &CFDictionary<CFString, CFType>) -> bool {
    let cf_key = CFString::new("DeviceUsagePairs");
    let Some(val) = dict.find(&cf_key) else {
        return false;
    };
    let Some(array) = val.downcast::<CFArray>() else {
        return false;
    };
    for idx in 0..array.len() {
        let Some(item_ptr) = array.get(idx) else {
            continue;
        };
        let item = unsafe { CFType::wrap_under_get_rule(*item_ptr) };
        if let Some(pair) = item.downcast::<CFDictionary>() {
            let pair_typed: CFDictionary<CFString, CFType> =
                unsafe { CFDictionary::wrap_under_get_rule(pair.as_concrete_TypeRef()) };
            let page = dict_get_u32(&pair_typed, "DeviceUsagePage").unwrap_or(0);
            let usage = dict_get_u32(&pair_typed, "DeviceUsage").unwrap_or(0);
            if page == ffi::kHIDPage_GenericDesktop && usage == ffi::kHIDUsage_GD_Mouse {
                return true;
            }
        }
    }
    false
}

/// Recursively inspects the IORegistry `Elements` descriptor tree of an `IOHIDDevice`
/// to count physical HID Button Page (0x09) buttons and detect horizontal scrolling (AC Pan).
fn extract_elements_summary(dict: &CFDictionary<CFString, CFType>) -> (u32, bool) {
    let cf_key = CFString::new("Elements");
    let Some(val) = dict.find(&cf_key) else {
        return (0, false);
    };
    let Some(elements) = val.downcast::<CFArray>() else {
        return (0, false);
    };
    let mut max_button_usage: u32 = 0;
    let mut button_count: u32 = 0;
    let mut has_horiz_wheel = false;
    walk_elements_array(&elements, &mut max_button_usage, &mut button_count, &mut has_horiz_wheel);
    (max_button_usage.max(button_count), has_horiz_wheel)
}

fn walk_elements_array(
    array: &CFArray,
    max_button_usage: &mut u32,
    button_count: &mut u32,
    has_horiz_wheel: &mut bool,
) {
    for idx in 0..array.len() {
        let Some(item_ptr) = array.get(idx) else {
            continue;
        };
        let item = unsafe { CFType::wrap_under_get_rule(*item_ptr) };
        let Some(dict) = item.downcast::<CFDictionary>() else {
            continue;
        };
        let typed: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(dict.as_concrete_TypeRef()) };

        let usage_page = dict_get_u32(&typed, "UsagePage").unwrap_or(0);
        let usage = dict_get_u32(&typed, "Usage").unwrap_or(0);
        let usage_min = dict_get_u32(&typed, "UsageMin").unwrap_or(0);
        let usage_max = dict_get_u32(&typed, "UsageMax").unwrap_or(0);

        if usage_page == ffi::kHIDPage_Button {
            if usage_max >= usage_min && usage_max > 0 {
                *max_button_usage = (*max_button_usage).max(usage_max);
            } else if usage > 0 && usage < 64 {
                *max_button_usage = (*max_button_usage).max(usage);
                *button_count += 1;
            }
        }
        if usage_page == ffi::kHIDPage_Consumer && usage == ffi::kHIDUsage_Csmr_ACPan {
            *has_horiz_wheel = true;
        }

        let child_key = CFString::new("Elements");
        if let Some(child_val) = typed.find(&child_key) {
            if let Some(child_arr) = child_val.downcast::<CFArray>() {
                walk_elements_array(&child_arr, max_button_usage, button_count, has_horiz_wheel);
            }
        }
    }
}

/// Watches IOKit Registry for live HID mouse connect/disconnect notifications on a background CFRunLoop.
/// Does NOT require Input Monitoring permission.
pub struct HotplugMonitor {
    running: Arc<AtomicBool>,
    run_loop: Arc<Mutex<Option<usize>>>,
}

impl HotplugMonitor {
    pub fn start<F>(on_change: F) -> Self
    where
        F: Fn(Vec<MouseDevice>) + Send + Sync + 'static,
    {
        let running = Arc::new(AtomicBool::new(true));
        let run_loop_slot: Arc<Mutex<Option<usize>>> = Arc::new(Mutex::new(None));
        let running_clone = Arc::clone(&running);
        let run_loop_clone = Arc::clone(&run_loop_slot);

        thread::spawn(move || {
            let callback_box: Box<Box<dyn Fn() + Send + Sync>> = Box::new(Box::new(move || {
                let devices = enumerate_connected_mice();
                on_change(devices);
            }));
            let refcon = Box::into_raw(callback_box) as *mut c_void;

            unsafe {
                let notify_port = ffi::IONotificationPortCreate(ffi::kIOMainPortDefault);
                if notify_port.is_null() {
                    let _ = Box::from_raw(refcon as *mut Box<dyn Fn() + Send + Sync>);
                    return;
                }
                let rl = CFRunLoop::get_current();
                if let Ok(mut guard) = run_loop_clone.lock() {
                    *guard = Some(rl.as_concrete_TypeRef() as usize);
                }

                let source = ffi::IONotificationPortGetRunLoopSource(notify_port);
                core_foundation_sys::runloop::CFRunLoopAddSource(
                    rl.as_concrete_TypeRef(),
                    source,
                    kCFRunLoopDefaultMode,
                );

                let class_name = CString::new("IOHIDDevice").expect("static");

                let mut matched_iter: ffi::io_iterator_t = 0;
                let match_dict_1 = ffi::IOServiceMatching(class_name.as_ptr());
                if ffi::IOServiceAddMatchingNotification(
                    notify_port,
                    ffi::kIOMatchedNotification.as_ptr() as *const i8,
                    match_dict_1 as _,
                    hotplug_callback,
                    refcon,
                    &mut matched_iter,
                ) == ffi::kIOReturnSuccess
                {
                    drain_iterator(matched_iter);
                }

                let mut removed_iter: ffi::io_iterator_t = 0;
                let match_dict_2 = ffi::IOServiceMatching(class_name.as_ptr());
                if ffi::IOServiceAddMatchingNotification(
                    notify_port,
                    ffi::kIOTerminatedNotification.as_ptr() as *const i8,
                    match_dict_2 as _,
                    hotplug_callback,
                    refcon,
                    &mut removed_iter,
                ) == ffi::kIOReturnSuccess
                {
                    drain_iterator(removed_iter);
                }

                if running_clone.load(Ordering::SeqCst) {
                    CFRunLoop::run_current();
                }

                if matched_iter != 0 {
                    ffi::IOObjectRelease(matched_iter);
                }
                if removed_iter != 0 {
                    ffi::IOObjectRelease(removed_iter);
                }
                ffi::IONotificationPortDestroy(notify_port);
                let _ = Box::from_raw(refcon as *mut Box<dyn Fn() + Send + Sync>);
            }
        });

        Self {
            running,
            run_loop: run_loop_slot,
        }
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        if let Ok(guard) = self.run_loop.lock() {
            if let Some(rl_ptr) = *guard {
                unsafe {
                    ffi::CFRunLoopStop(rl_ptr as _);
                }
            }
        }
    }
}

impl Drop for HotplugMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

unsafe fn drain_iterator(iterator: ffi::io_iterator_t) -> bool {
    let mut saw_any = false;
    loop {
        let next = ffi::IOIteratorNext(iterator);
        if next == 0 {
            break;
        }
        saw_any = true;
        ffi::IOObjectRelease(next);
    }
    saw_any
}

extern "C" fn hotplug_callback(refcon: *mut c_void, iterator: ffi::io_iterator_t) {
    unsafe {
        if drain_iterator(iterator) && !refcon.is_null() {
            let cb = &*(refcon as *const Box<dyn Fn() + Send + Sync>);
            cb();
        }
    }
}

/// Optional raw HID button input listener backed by `IOHIDManager`.
/// ONLY starts when Input Monitoring permission (`kIOHIDRequestTypeListenEvent`) is already granted.
pub struct RawHidButtonListener {
    active: Arc<AtomicBool>,
    run_loop: Arc<Mutex<Option<usize>>>,
}

impl RawHidButtonListener {
    /// Attempts to start raw HID button listening ONLY if Input Monitoring is already granted.
    /// Returns `Ok(Some(listener))` if started, `Ok(None)` if permission is not granted (without prompting!).
    pub fn start_if_permitted<F>(on_button: F) -> Result<Option<Self>, String>
    where
        F: Fn(RawHidButtonEvent) + Send + Sync + 'static,
    {
        if permissions::check_input_monitoring() != AccessState::Granted {
            return Ok(None);
        }

        let active = Arc::new(AtomicBool::new(false));
        let run_loop_slot: Arc<Mutex<Option<usize>>> = Arc::new(Mutex::new(None));
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();

        let active_clone = Arc::clone(&active);
        let run_loop_clone = Arc::clone(&run_loop_slot);

        thread::spawn(move || unsafe {
            let manager = ffi::IOHIDManagerCreate(kCFAllocatorDefault, 0);
            if manager.is_null() {
                let _ = tx.send(Err("IOHIDManagerCreate returned null".to_string()));
                return;
            }

            // Match Generic Desktop Mouse & Pointer devices.
            let m1 = build_usage_dict(ffi::kHIDPage_GenericDesktop, ffi::kHIDUsage_GD_Mouse);
            let m2 = build_usage_dict(ffi::kHIDPage_GenericDesktop, ffi::kHIDUsage_GD_Pointer);
            let matches = CFArray::from_CFTypes(&[m1.as_CFType(), m2.as_CFType()]);
            ffi::IOHIDManagerSetDeviceMatchingMultiple(manager, matches.as_concrete_TypeRef());

            // Filter input callbacks to the Button Usage Page (0x09).
            let mut btn_match = CFMutableDictionary::<CFString, CFType>::new();
            btn_match.set(
                CFString::new("UsagePage"),
                CFNumber::from(ffi::kHIDPage_Button as i32).as_CFType(),
            );
            ffi::IOHIDManagerSetInputValueMatching(manager, btn_match.as_concrete_TypeRef());

            let cb_box: Box<Box<dyn Fn(RawHidButtonEvent) + Send + Sync>> =
                Box::new(Box::new(on_button));
            let context = Box::into_raw(cb_box) as *mut c_void;

            ffi::IOHIDManagerRegisterInputValueCallback(manager, hid_input_value_callback, context);

            let rl = CFRunLoop::get_current();
            if let Ok(mut guard) = run_loop_clone.lock() {
                *guard = Some(rl.as_concrete_TypeRef() as usize);
            }

            ffi::IOHIDManagerScheduleWithRunLoop(
                manager,
                rl.as_concrete_TypeRef(),
                kCFRunLoopCommonModes,
            );

            let ret = ffi::IOHIDManagerOpen(manager, 0);
            if ret != ffi::kIOReturnSuccess {
                ffi::IOHIDManagerUnscheduleFromRunLoop(
                    manager,
                    rl.as_concrete_TypeRef(),
                    kCFRunLoopCommonModes,
                );
                CFRelease(manager as *const c_void);
                let _ = Box::from_raw(context as *mut Box<dyn Fn(RawHidButtonEvent) + Send + Sync>);
                let msg = if ret == ffi::kIOReturnNotPermitted {
                    "Input Monitoring access not permitted (kIOReturnNotPermitted)".to_string()
                } else {
                    format!("IOHIDManagerOpen failed with IOReturn 0x{:08x}", ret as u32)
                };
                let _ = tx.send(Err(msg));
                return;
            }

            active_clone.store(true, Ordering::SeqCst);
            let _ = tx.send(Ok(()));

            CFRunLoop::run_current();

            active_clone.store(false, Ordering::SeqCst);
            ffi::IOHIDManagerUnscheduleFromRunLoop(
                manager,
                rl.as_concrete_TypeRef(),
                kCFRunLoopCommonModes,
            );
            ffi::IOHIDManagerClose(manager, 0);
            CFRelease(manager as *const c_void);
            let _ = Box::from_raw(context as *mut Box<dyn Fn(RawHidButtonEvent) + Send + Sync>);
        });

        match rx.recv() {
            Ok(Ok(())) => Ok(Some(Self {
                active,
                run_loop: run_loop_slot,
            })),
            Ok(Err(e)) => Err(e),
            Err(e) => Err(format!("Raw HID listener thread terminated: {e}")),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        if let Ok(guard) = self.run_loop.lock() {
            if let Some(rl_ptr) = *guard {
                unsafe {
                    ffi::CFRunLoopStop(rl_ptr as _);
                }
            }
        }
    }
}

impl Drop for RawHidButtonListener {
    fn drop(&mut self) {
        self.stop();
    }
}

fn build_usage_dict(page: u32, usage: u32) -> CFMutableDictionary<CFString, CFType> {
    let mut dict = CFMutableDictionary::<CFString, CFType>::new();
    dict.set(
        CFString::new("DeviceUsagePage"),
        CFNumber::from(page as i32).as_CFType(),
    );
    dict.set(
        CFString::new("DeviceUsage"),
        CFNumber::from(usage as i32).as_CFType(),
    );
    dict
}

unsafe fn hid_device_string_prop(device: ffi::IOHIDDeviceRef, key: &str) -> Option<String> {
    let cf_key = CFString::new(key);
    let raw = ffi::IOHIDDeviceGetProperty(device, cf_key.as_concrete_TypeRef());
    if raw.is_null() {
        return None;
    }
    let val = CFType::wrap_under_get_rule(raw);
    val.downcast::<CFString>().map(|s| s.to_string())
}

unsafe fn hid_device_u32_prop(device: ffi::IOHIDDeviceRef, key: &str) -> Option<u32> {
    let cf_key = CFString::new(key);
    let raw = ffi::IOHIDDeviceGetProperty(device, cf_key.as_concrete_TypeRef());
    if raw.is_null() {
        return None;
    }
    let val = CFType::wrap_under_get_rule(raw);
    val.downcast::<CFNumber>()
        .and_then(|n| n.to_i64())
        .map(|v| v as u32)
}

extern "C" fn hid_input_value_callback(
    context: *mut c_void,
    _result: ffi::IOReturn,
    _sender: *mut c_void,
    value: ffi::IOHIDValueRef,
) {
    if context.is_null() || value.is_null() {
        return;
    }
    unsafe {
        let element = ffi::IOHIDValueGetElement(value);
        if element.is_null() {
            return;
        }
        let usage_page = ffi::IOHIDElementGetUsagePage(element);
        if usage_page != ffi::kHIDPage_Button {
            return;
        }
        let hid_usage = ffi::IOHIDElementGetUsage(element);
        if hid_usage == 0 || hid_usage > 64 {
            return;
        }
        let int_val = ffi::IOHIDValueGetIntegerValue(value);
        let pressed = int_val != 0;

        let device = ffi::IOHIDElementGetDevice(element);
        let (stable_id, product) = if !device.is_null() {
            let vendor_id = hid_device_u32_prop(device, "VendorID").unwrap_or(0);
            let product_id = hid_device_u32_prop(device, "ProductID").unwrap_or(0);
            let location_id = hid_device_u32_prop(device, "LocationID").unwrap_or(0);
            let transport = hid_device_string_prop(device, "Transport")
                .unwrap_or_else(|| "Unknown".to_string());
            let serial = hid_device_string_prop(device, "SerialNumber");
            let product = hid_device_string_prop(device, "Product")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Mouse".to_string());
            let ident = build_device_identity(
                vendor_id,
                product_id,
                location_id,
                &transport,
                serial.as_deref(),
                &product,
            );
            (ident.stable_id, product)
        } else {
            ("unknown".to_string(), "Mouse".to_string())
        };

        let cb = &*(context as *const Box<dyn Fn(RawHidButtonEvent) + Send + Sync>);
        cb(RawHidButtonEvent {
            device_stable_id: stable_id,
            device_name: product,
            usage_page,
            hid_usage,
            pressed,
        });
    }
}
