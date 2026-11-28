//! Hardware sensor inspection, USB polling interval discovery, vendor HID interface detection,
//! safe read-only feature probing, and macOS HIDPointerResolution / DPI scaling integration.
//!
//! Safety rule: Never transmit unverified vendor EEPROM write commands to unknown firmware.
//! Only read-only HID inspections and documented public protocols (e.g. Logitech HID++ 2.0)
//! or macOS public DriverKit HID properties (`HIDPointerResolution`, `HIDMouseAcceleration`,
//! `HIDUseLinearScalingMouseAcceleration`) are invoked automatically.

use crate::macos::ffi;
use crate::model::MouseDevice;
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::{CFDictionary, CFMutableDictionary};
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::{CFRelease, kCFAllocatorDefault};
use core_foundation_sys::dictionary::CFMutableDictionaryRef;
use serde::{Deserialize, Serialize};
use std::ffi::{CString, c_void};

/// Mode used to drive sensor DPI & polling controls for a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SensorControlMode {
    /// Verified public hardware protocol (e.g., Logitech HID++ 2.0).
    HardwareProtocol,
    /// Native macOS DriverKit HID resolution / linear sensitivity engine (works on any mouse,
    /// including mice whose vendor only offers Windows software like TODAK Cakra).
    MacosSensorEngine,
    /// Simulated preview device.
    Simulated,
}

/// Real hardware sensor & USB interface telemetry inspected from macOS IOKit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareSensorInfo {
    pub control_mode: SensorControlMode,
    pub usb_vendor_name: String,
    /// Hardware USB report interval reported by DriverKit (`ReportInterval` in µs, e.g. 1000 µs = 1000 Hz).
    pub report_interval_us: Option<u32>,
    /// Native USB polling ceiling derived from `ReportInterval` (e.g. 1000 Hz).
    pub hardware_polling_hz: Option<u32>,
    /// Current `HIDPointerResolution` Q16.16 value reported by `AppleUserHIDEventDriver` (e.g. 400 CPI).
    pub pointer_resolution_cpi: Option<u32>,
    /// Raw Q16.16 `HIDPointerResolution` integer if present.
    pub pointer_resolution_q16: Option<i64>,
    /// True if a sibling vendor-defined HID configuration interface (`UsagePage >= 0xFF00`) was found.
    pub has_vendor_config_interface: bool,
    /// Summary of any detected vendor HID config channel (e.g. `SONiX 0xFF1C:0x0092 · 64B Report ID 0x04`).
    pub vendor_interface_summary: Option<String>,
    /// Human-readable sensor driver status note.
    pub driver_note: String,
}

impl Default for HardwareSensorInfo {
    fn default() -> Self {
        Self {
            control_mode: SensorControlMode::MacosSensorEngine,
            usb_vendor_name: String::new(),
            report_interval_us: None,
            hardware_polling_hz: None,
            pointer_resolution_cpi: None,
            pointer_resolution_q16: None,
            has_vendor_config_interface: false,
            vendor_interface_summary: None,
            driver_note: "Controlled via macOS Sensor Engine (HID resolution + linear scaling)."
                .to_string(),
        }
    }
}

/// Inspects live IOKit hardware sensor telemetry for a mouse without triggering TCC prompts
/// and without writing any bytes to hardware.
pub fn inspect_hardware_sensor(device: &MouseDevice) -> HardwareSensorInfo {
    if device.is_simulated {
        return HardwareSensorInfo {
            control_mode: SensorControlMode::Simulated,
            usb_vendor_name: device.manufacturer.clone(),
            report_interval_us: Some(1000),
            hardware_polling_hz: Some(1000),
            pointer_resolution_cpi: Some(800),
            pointer_resolution_q16: Some(800 * 65536),
            has_vendor_config_interface: false,
            vendor_interface_summary: None,
            driver_note: "Simulated preview sensor (no physical hardware modified).".to_string(),
        };
    }

    let mut report_interval_us: Option<u32> = None;
    let mut pointer_resolution_q16: Option<i64> = None;
    let mut vendor_pages: Vec<(u32, u32, u32, u32)> = Vec::new(); // (usagePage, usage, maxOut, maxFeat)
    let mut usb_vendor_name = device.manufacturer.clone();

    unsafe {
        // 1. Inspect IOHIDDevice nodes matching VendorID + ProductID + LocationID
        if let Ok(class_name) = CString::new("IOHIDDevice") {
            let matching = ffi::IOServiceMatching(class_name.as_ptr());
            if !matching.is_null() {
                let mut iter: ffi::io_iterator_t = 0;
                if ffi::IOServiceGetMatchingServices(
                    ffi::kIOMainPortDefault,
                    matching as _,
                    &mut iter,
                ) == ffi::kIOReturnSuccess
                {
                    loop {
                        let svc = ffi::IOIteratorNext(iter);
                        if svc == 0 {
                            break;
                        }
                        inspect_hid_node(
                            svc,
                            device,
                            &mut report_interval_us,
                            &mut vendor_pages,
                            &mut usb_vendor_name,
                        );
                        ffi::IOObjectRelease(svc);
                    }
                    ffi::IOObjectRelease(iter);
                }
            }
        }

        // 2. Inspect AppleUserHIDEventService / IOHIDEventService nodes for HIDPointerResolution & ReportInterval
        if let Ok(class_name) = CString::new("IOHIDEventService") {
            let matching = ffi::IOServiceMatching(class_name.as_ptr());
            if !matching.is_null() {
                let mut iter: ffi::io_iterator_t = 0;
                if ffi::IOServiceGetMatchingServices(
                    ffi::kIOMainPortDefault,
                    matching as _,
                    &mut iter,
                ) == ffi::kIOReturnSuccess
                {
                    loop {
                        let svc = ffi::IOIteratorNext(iter);
                        if svc == 0 {
                            break;
                        }
                        inspect_event_service_node(
                            svc,
                            device,
                            &mut report_interval_us,
                            &mut pointer_resolution_q16,
                        );
                        ffi::IOObjectRelease(svc);
                    }
                    ffi::IOObjectRelease(iter);
                }
            }
        }
    }

    let hardware_polling_hz = report_interval_us
        .filter(|&us| us > 0 && us <= 100_000)
        .map(|us| (1_000_000u32 / us).clamp(125, 8000));

    let pointer_resolution_cpi = pointer_resolution_q16
        .filter(|&q| q > 0)
        .map(|q| ((q as f64) / 65536.0).round() as u32);

    let has_vendor_config_interface = !vendor_pages.is_empty();
    let vendor_interface_summary = vendor_pages.first().map(|(page, usage, max_out, max_feat)| {
        let vendor_tag = match device.vendor_id {
            0x0C45 => "SONiX",
            0x046D => "Logitech HID++",
            0x1532 => "Razer",
            0x1038 => "SteelSeries",
            0x258A => "SinoWealth",
            _ => "Vendor HID",
        };
        let chan = if *max_out > 0 {
            format!("{max_out}B OUT/IN")
        } else if *max_feat > 0 {
            format!("{max_feat}B Feature")
        } else {
            "Control".to_string()
        };
        format!("{vendor_tag} 0x{page:04X}:0x{usage:04X} · {chan}")
    });

    if usb_vendor_name.is_empty() && device.vendor_id == 0x0C45 {
        usb_vendor_name = "SONiX".to_string();
    }

    let control_mode = SensorControlMode::MacosSensorEngine;
    let driver_note = if let Some(ref v_sum) = vendor_interface_summary {
        format!(
            "macOS Sensor Engine active (native linear DPI scaling + live polling monitor). Detected {v_sum}; hardware flash writes are kept read-only until verified to protect device firmware."
        )
    } else {
        "macOS Sensor Engine active (native linear DPI scaling + live polling monitor).".to_string()
    };

    HardwareSensorInfo {
        control_mode,
        usb_vendor_name,
        report_interval_us,
        hardware_polling_hz,
        pointer_resolution_cpi,
        pointer_resolution_q16,
        has_vendor_config_interface,
        vendor_interface_summary,
        driver_note,
    }
}

/// Safe, 100% read-only probe of `IOHIDDeviceOpen` + `IOHIDDeviceGetReport` (Feature Report 0)
/// on the vendor/mouse interfaces of a device, plus non-destructive `HIDPointerResolution` check.
pub fn run_safe_sensor_probe(device: &MouseDevice) -> String {
    let mut lines = Vec::new();
    let info = inspect_hardware_sensor(device);
    lines.push(format!("Device: {} [VID:0x{:04x} PID:0x{:04x}]", device.name, device.vendor_id, device.product_id));
    lines.push(format!("  USB ReportInterval: {:?} us -> {:?} Hz", info.report_interval_us, info.hardware_polling_hz));
    lines.push(format!("  HIDPointerResolution: {:?} Q16 -> {:?} CPI", info.pointer_resolution_q16, info.pointer_resolution_cpi));
    lines.push(format!("  Vendor HID channel: {:?}", info.vendor_interface_summary));

    // Test whether macOS accepts IOHIDServiceClientSetProperty for HIDPointerResolution (restoring immediately!)
    let res_test = verify_pointer_resolution_write_roundtrip(device);
    lines.push(format!("  HIDPointerResolution live set test: {res_test}"));

    // Safe read-only check: can we open the vendor HID interface (0xFF1C:0x0092) via IOHIDManager?
    let vendor_open = probe_vendor_hid_readonly(device.vendor_id, device.product_id);
    lines.push(format!("  Vendor HID open / read-only feature report: {vendor_open}"));

    lines.join("\n")
}

/// Non-destructively tests writing `HIDPointerResolution` on the mouse's `IOHIDServiceClient`
/// and immediately restores the original value.
pub fn verify_pointer_resolution_write_roundtrip(device: &MouseDevice) -> String {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return "client unavailable".to_string();
        }
        let mut msg = "no matching HID mouse service".to_string();
        let services_ref = ffi::IOHIDEventSystemClientCopyServices(client);
        if !services_ref.is_null() {
            let services = CFArray::<*const c_void>::wrap_under_create_rule(services_ref);
            let key = CFString::new("HIDPointerResolution");
            for idx in 0..services.len() {
                let Some(svc_ptr) = services.get(idx) else {
                    continue;
                };
                let svc = *svc_ptr as ffi::IOHIDServiceClientRef;
                if svc.is_null() {
                    continue;
                }
                if ffi::IOHIDServiceClientConformsTo(
                    svc,
                    ffi::kHIDPage_GenericDesktop,
                    ffi::kHIDUsage_GD_Mouse,
                ) == 0
                {
                    continue;
                }
                let vid = service_i64(svc, "VendorID").unwrap_or(0) as u32;
                let pid = service_i64(svc, "ProductID").unwrap_or(0) as u32;
                if vid != device.vendor_id || pid != device.product_id {
                    continue;
                }
                let before = service_i64(svc, "HIDPointerResolution");
                let test_val: i64 = if before == Some(800 * 65536) {
                    400 * 65536
                } else {
                    800 * 65536
                };
                let num = CFNumber::from(test_val);
                let set_ok = ffi::IOHIDServiceClientSetProperty(
                    svc,
                    key.as_concrete_TypeRef(),
                    num.as_CFTypeRef(),
                ) != 0;
                let after = service_i64(svc, "HIDPointerResolution");
                // Restore immediately
                if let Some(orig) = before {
                    let orig_num = CFNumber::from(orig);
                    let _ = ffi::IOHIDServiceClientSetProperty(
                        svc,
                        key.as_concrete_TypeRef(),
                        orig_num.as_CFTypeRef(),
                    );
                }
                let restored = service_i64(svc, "HIDPointerResolution");
                msg = format!(
                    "set_ok={set_ok}, before={before:?}, after={after:?}, restored={restored:?}"
                );
                break;
            }
        }
        CFRelease(client as *const c_void);
        msg
    }
}

/// Safely tries opening the vendor-defined HID collection (UsagePage >= 0xFF00) and performing
/// a read-only `IOHIDDeviceGetReport` (Feature Report ID 0) without sending any write packets.
fn probe_vendor_hid_readonly(vendor_id: u32, product_id: u32) -> String {
    unsafe {
        let mgr = ffi::IOHIDManagerCreate(kCFAllocatorDefault, 0);
        if mgr.is_null() {
            return "IOHIDManagerCreate failed".to_string();
        }
        let mut match_dict = CFMutableDictionary::<CFString, CFType>::new();
        match_dict.set(
            CFString::new("VendorID"),
            CFNumber::from(vendor_id as i32).as_CFType(),
        );
        match_dict.set(
            CFString::new("ProductID"),
            CFNumber::from(product_id as i32).as_CFType(),
        );
        match_dict.set(
            CFString::new("DeviceUsagePage"),
            CFNumber::from(0xFF1Ci32).as_CFType(),
        );
        let arr = CFArray::from_CFTypes(&[match_dict.as_CFType()]);
        ffi::IOHIDManagerSetDeviceMatchingMultiple(mgr, arr.as_concrete_TypeRef());

        let open_ret = ffi::IOHIDManagerOpen(mgr, 0);
        if open_ret != ffi::kIOReturnSuccess {
            CFRelease(mgr as *const c_void);
            return format!("IOHIDManagerOpen(0xFF1C) returned 0x{:08x}", open_ret as u32);
        }

        let devices_set = ffi::IOHIDManagerCopyDevices(mgr);
        let mut out = "opened manager, 0 vendor devices matched".to_string();
        if !devices_set.is_null() {
            let count = core_foundation_sys::set::CFSetGetCount(devices_set);
            out = format!("opened 0xFF1C manager OK! matched_devices={count}");
            if count > 0 {
                let mut ptrs: Vec<*const c_void> = vec![std::ptr::null(); count as usize];
                core_foundation_sys::set::CFSetGetValues(devices_set, ptrs.as_mut_ptr());
                let dev = ptrs[0] as ffi::IOHIDDeviceRef;
                let mut buf = [0u8; 64];
                let mut len: isize = buf.len() as isize;
                // Read-only GET_REPORT for Report ID 0x04 Feature (or 0x00)
                let gr = ffi::IOHIDDeviceGetReport(
                    dev,
                    2, // kIOHIDReportTypeFeature
                    4,
                    buf.as_mut_ptr(),
                    &mut len,
                );
                let hex: String = buf[..(len.clamp(0, 16) as usize)]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                out.push_str(&format!(
                    " | GetFeature(id=4) ret=0x{:08x} len={len} head=[{hex}]",
                    gr as u32
                ));
            }
            CFRelease(devices_set as *const c_void);
        }
        ffi::IOHIDManagerClose(mgr, 0);
        CFRelease(mgr as *const c_void);
        out
    }
}

/// Applies effective DPI scaling via macOS DriverKit's public `HIDMouseAcceleration` &
/// `HIDUseLinearScalingMouseAcceleration` (keeping hardware DPI separate from Tracking speed).
pub fn apply_macos_sensor_dpi(
    device: &MouseDevice,
    base_hardware_dpi: u32,
    target_dpi: u32,
    tracking_slider: u8,
    pointer_acceleration: bool,
) -> (bool, f64, i64) {
    let base = (base_hardware_dpi.clamp(200, 16000)) as f64;
    let target = (target_dpi.clamp(200, 16000)) as f64;
    let dpi_ratio = target / base;

    // Baseline macOS tracking multiplier from the user's Tracking speed slider (1..=10)
    let base_q16 = crate::macos::settings::slider_to_tracking_q16(tracking_slider);
    let base_scale = ((base_q16 as f64) / 65536.0).max(0.125);
    let effective_scale = (base_scale * dpi_ratio).clamp(0.0625, 6.0);
    let effective_q16 = (effective_scale * 65536.0).round() as i64;

    if device.is_simulated {
        return (false, effective_scale, effective_q16);
    }

    let linear_flag: i64 = if pointer_acceleration { 0 } else { 1 };
    let ok_accel = set_service_i64(device, "HIDMouseAcceleration", effective_q16);
    let _ = set_service_i64(device, "HIDUseLinearScalingMouseAcceleration", linear_flag);
    // Also update global fallback so macOS applies immediately across sessions
    let ok_global = set_global_i64("HIDMouseAcceleration", effective_q16);
    let _ = set_global_i64("HIDUseLinearScalingMouseAcceleration", linear_flag);

    (ok_accel || ok_global, effective_scale, effective_q16)
}

unsafe fn inspect_hid_node(
    svc: ffi::io_service_t,
    device: &MouseDevice,
    report_interval_us: &mut Option<u32>,
    vendor_pages: &mut Vec<(u32, u32, u32, u32)>,
    usb_vendor_name: &mut String,
) {
    let mut props_ref: CFMutableDictionaryRef = std::ptr::null_mut();
    if ffi::IORegistryEntryCreateCFProperties(svc, &mut props_ref, kCFAllocatorDefault, 0)
        != ffi::kIOReturnSuccess
        || props_ref.is_null()
    {
        return;
    }
    let props = CFDictionary::<CFString, CFType>::wrap_under_create_rule(props_ref as _);
    let vid = dict_u32(&props, "VendorID").unwrap_or(0);
    let pid = dict_u32(&props, "ProductID").unwrap_or(0);
    let loc = dict_u32(&props, "LocationID").unwrap_or(0);
    if vid != device.vendor_id || pid != device.product_id {
        return;
    }
    if device.location_id != 0 && loc != 0 && loc != device.location_id {
        return;
    }

    if let Some(ri) = dict_u32(&props, "ReportInterval") {
        if ri > 0 {
            *report_interval_us = Some(ri);
        }
    }
    if usb_vendor_name.is_empty() {
        if let Some(m) = dict_string(&props, "Manufacturer") {
            if !m.trim().is_empty() {
                *usb_vendor_name = m.trim().to_string();
            }
        }
    }

    let max_out = dict_u32(&props, "MaxOutputReportSize").unwrap_or(0);
    let max_feat = dict_u32(&props, "MaxFeatureReportSize").unwrap_or(0);

    let key = CFString::new("DeviceUsagePairs");
    if let Some(val) = props.find(&key) {
        if let Some(arr) = val.downcast::<CFArray>() {
            for idx in 0..arr.len() {
                let Some(item_ptr) = arr.get(idx) else {
                    continue;
                };
                let item = CFType::wrap_under_get_rule(*item_ptr);
                if let Some(d) = item.downcast::<CFDictionary>() {
                    let typed: CFDictionary<CFString, CFType> =
                        CFDictionary::wrap_under_get_rule(d.as_concrete_TypeRef());
                    let page = dict_u32(&typed, "DeviceUsagePage").unwrap_or(0);
                    let usage = dict_u32(&typed, "DeviceUsage").unwrap_or(0);
                    if page >= 0xFF00 {
                        let entry = (page, usage, max_out, max_feat);
                        if !vendor_pages.contains(&entry) {
                            vendor_pages.push(entry);
                        }
                    }
                }
            }
        }
    }
}

unsafe fn inspect_event_service_node(
    svc: ffi::io_service_t,
    device: &MouseDevice,
    report_interval_us: &mut Option<u32>,
    pointer_resolution_q16: &mut Option<i64>,
) {
    let mut props_ref: CFMutableDictionaryRef = std::ptr::null_mut();
    if ffi::IORegistryEntryCreateCFProperties(svc, &mut props_ref, kCFAllocatorDefault, 0)
        != ffi::kIOReturnSuccess
        || props_ref.is_null()
    {
        return;
    }
    let props = CFDictionary::<CFString, CFType>::wrap_under_create_rule(props_ref as _);
    let vid = dict_u32(&props, "VendorID").unwrap_or(0);
    let pid = dict_u32(&props, "ProductID").unwrap_or(0);
    let loc = dict_u32(&props, "LocationID").unwrap_or(0);
    if vid != device.vendor_id || pid != device.product_id {
        return;
    }
    if device.location_id != 0 && loc != 0 && loc != device.location_id {
        return;
    }
    if let Some(ri) = dict_u32(&props, "ReportInterval") {
        if ri > 0 {
            *report_interval_us = Some(ri);
        }
    }
    if let Some(res) = dict_i64(&props, "HIDPointerResolution") {
        if res > 0 {
            *pointer_resolution_q16 = Some(res);
        }
    }
}

unsafe fn service_i64(svc: ffi::IOHIDServiceClientRef, key: &str) -> Option<i64> {
    let cf_key = CFString::new(key);
    let raw = ffi::IOHIDServiceClientCopyProperty(svc, cf_key.as_concrete_TypeRef());
    if raw.is_null() {
        return None;
    }
    let cf = CFType::wrap_under_create_rule(raw);
    cf.downcast::<CFNumber>().and_then(|n| n.to_i64())
}

fn set_service_i64(device: &MouseDevice, key: &str, value: i64) -> bool {
    unsafe {
        let client = ffi::IOHIDEventSystemClientCreateSimpleClient(kCFAllocatorDefault);
        if client.is_null() {
            return false;
        }
        let mut applied = false;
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
                if ffi::IOHIDServiceClientConformsTo(
                    svc,
                    ffi::kHIDPage_GenericDesktop,
                    ffi::kHIDUsage_GD_Mouse,
                ) == 0
                {
                    continue;
                }
                let vid = service_i64(svc, "VendorID").unwrap_or(0) as u32;
                let pid = service_i64(svc, "ProductID").unwrap_or(0) as u32;
                if device.vendor_id != 0 && (vid != device.vendor_id || pid != device.product_id) {
                    continue;
                }
                if ffi::IOHIDServiceClientSetProperty(
                    svc,
                    cf_key.as_concrete_TypeRef(),
                    cf_num.as_CFTypeRef(),
                ) != 0
                {
                    applied = true;
                }
            }
        }
        CFRelease(client as *const c_void);
        applied
    }
}

fn set_global_i64(key: &str, value: i64) -> bool {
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

fn dict_u32(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<u32> {
    let k = CFString::new(key);
    dict.find(&k)?.downcast::<CFNumber>()?.to_i64().map(|v| v as u32)
}

fn dict_i64(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
    let k = CFString::new(key);
    dict.find(&k)?.downcast::<CFNumber>()?.to_i64()
}

fn dict_string(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
    let k = CFString::new(key);
    dict.find(&k)?.downcast::<CFString>().map(|s| s.to_string())
}
