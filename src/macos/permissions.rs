use crate::macos::ffi;
use crate::model::{AccessState, PermissionStatus};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation_sys::base::kCFAllocatorDefault;
use core_foundation_sys::dictionary::{
    CFDictionaryCreate, kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks,
};
use std::ffi::c_void;
use std::process::Command;

/// Checks Input Monitoring (ListenEvent) permission without prompting the user.
pub fn check_input_monitoring() -> AccessState {
    let status = unsafe { ffi::IOHIDCheckAccess(ffi::kIOHIDRequestTypeListenEvent) };
    match status {
        ffi::kIOHIDAccessTypeGranted => AccessState::Granted,
        ffi::kIOHIDAccessTypeDenied => AccessState::Denied,
        _ => {
            if unsafe { ffi::CGPreflightListenEventAccess() } {
                AccessState::Granted
            } else {
                AccessState::NotDetermined
            }
        }
    }
}

/// Explicitly requests Input Monitoring permission. Call ONLY when the user triggers
/// raw HID observation or clicks to grant Input Monitoring.
/// Note: macOS only displays the native system prompt once; if TCC already marks the bundle
/// as Denied, this returns `Denied` silently, so callers should also open System Settings.
pub fn request_input_monitoring() -> AccessState {
    let granted = unsafe { ffi::IOHIDRequestAccess(ffi::kIOHIDRequestTypeListenEvent) };
    if granted {
        return AccessState::Granted;
    }
    let cg_granted = unsafe { ffi::CGRequestListenEventAccess() };
    if cg_granted {
        AccessState::Granted
    } else {
        check_input_monitoring()
    }
}

/// Checks Accessibility trust status without showing a system dialog.
pub fn check_accessibility() -> AccessState {
    if unsafe { ffi::AXIsProcessTrusted() } != 0 {
        AccessState::Granted
    } else {
        AccessState::Denied
    }
}

/// Requests Accessibility permission using `AXIsProcessTrustedWithOptions({kAXTrustedCheckOptionPrompt: true})`.
/// Call ONLY when the user enables active button remapping or custom scroll transforms.
pub fn request_accessibility() -> AccessState {
    unsafe {
        let key = ffi::kAXTrustedCheckOptionPrompt as *const c_void;
        let val = CFBoolean::true_value().as_CFTypeRef();
        let keys = [key];
        let vals = [val];
        let dict = CFDictionaryCreate(
            kCFAllocatorDefault,
            keys.as_ptr(),
            vals.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        let trusted = ffi::AXIsProcessTrustedWithOptions(dict);
        if !dict.is_null() {
            core_foundation_sys::base::CFRelease(dict as *const c_void);
        }
        if trusted != 0 {
            AccessState::Granted
        } else {
            AccessState::Denied
        }
    }
}

pub fn current_permission_status(
    event_tap_active: bool,
    hid_listener_active: bool,
    remapping_bypassed: bool,
) -> PermissionStatus {
    PermissionStatus {
        input_monitoring: check_input_monitoring(),
        accessibility: check_accessibility(),
        event_tap_active,
        hid_listener_active,
        remapping_bypassed,
    }
}

/// System Settings panes that MacMouse links to when a capability requires System Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSettingsPane {
    Mouse,
    Trackpad,
    AccessibilityPointerControl,
    PrivacyInputMonitoring,
    PrivacyAccessibility,
}

impl SystemSettingsPane {
    pub fn primary_url(self) -> &'static str {
        match self {
            SystemSettingsPane::Mouse => {
                "x-apple.systempreferences:com.apple.Mouse-Settings.extension"
            }
            SystemSettingsPane::Trackpad => {
                "x-apple.systempreferences:com.apple.Trackpad-Settings.extension"
            }
            SystemSettingsPane::AccessibilityPointerControl => {
                "x-apple.systempreferences:com.apple.Accessibility-Settings.extension?Seeing_PointerControl"
            }
            SystemSettingsPane::PrivacyInputMonitoring => {
                "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ListenEvent"
            }
            SystemSettingsPane::PrivacyAccessibility => {
                "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"
            }
        }
    }

    pub fn fallback_url(self) -> &'static str {
        match self {
            SystemSettingsPane::Mouse => "x-apple.systempreferences:com.apple.preference.mouse",
            SystemSettingsPane::Trackpad => {
                "x-apple.systempreferences:com.apple.preference.trackpad"
            }
            SystemSettingsPane::AccessibilityPointerControl => {
                "x-apple.systempreferences:com.apple.preference.universalaccess?Mouse"
            }
            SystemSettingsPane::PrivacyInputMonitoring => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
            }
            SystemSettingsPane::PrivacyAccessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
        }
    }
}

/// Opens the requested macOS System Settings pane via `/usr/bin/open` (which delegates to LaunchServices).
pub fn open_system_settings(pane: SystemSettingsPane) -> Result<(), String> {
    let status = Command::new("/usr/bin/open")
        .arg(pane.primary_url())
        .status()
        .map_err(|e| format!("Failed to invoke open: {e}"))?;
    if status.success() {
        return Ok(());
    }
    let fallback = Command::new("/usr/bin/open")
        .arg(pane.fallback_url())
        .status()
        .map_err(|e| format!("Failed to invoke fallback open: {e}"))?;
    if fallback.success() {
        Ok(())
    } else {
        Err(format!("Could not open System Settings pane {:?}", pane))
    }
}
