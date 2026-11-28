//! Native macOS Launch at Login management for MacMouse.
//!
//! Prefers Apple's modern macOS 13+ `SMAppService.mainApp` API (`ServiceManagement.framework`)
//! when running inside `MacMouse.app` so System Settings → Login Items displays MacMouse's
//! actual Liquid Glass `AppIcon.icns` logo and app name.
//!
//! If `SMAppService` is unavailable (e.g. unbundled binary or ad-hoc restriction), falls back to
//! `~/Library/LaunchAgents/com.macmouse.app.plist` with `AssociatedBundleIdentifiers` pointing to
//! `com.macmouse.app` so macOS still binds the Login Item to MacMouse's app icon and display name.

use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

pub const LAUNCH_AGENT_LABEL: &str = "com.macmouse.app";
pub const BUNDLE_ID: &str = "com.macmouse.app";
const INSTALLED_APP: &str = "/Applications/MacMouse.app";
const INSTALLED_BINARY: &str = "/Applications/MacMouse.app/Contents/MacOS/macmouse";

/// Returns `~/Library/LaunchAgents/com.macmouse.app.plist`.
pub fn plist_path() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    Some(
        home.join("Library")
            .join("LaunchAgents")
            .join(format!("{LAUNCH_AGENT_LABEL}.plist")),
    )
}

fn is_running_from_app_bundle() -> bool {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().contains(".app/Contents/MacOS/"))
        .unwrap_or(false)
}

fn sm_app_service_is_enabled() -> bool {
    if !is_running_from_app_bundle() {
        return false;
    }
    unsafe {
        let Some(cls) = AnyClass::get("SMAppService") else {
            return false;
        };
        let service: *mut AnyObject = msg_send![cls, mainAppService];
        if service.is_null() {
            return false;
        }
        // SMAppServiceStatusEnabled = 1, SMAppServiceStatusRequiresApproval = 2
        let status: isize = msg_send![service, status];
        status == 1 || status == 2
    }
}

fn sm_app_service_set_enabled(enable: bool) -> Result<(), String> {
    if !is_running_from_app_bundle() {
        return Err("not running from an .app bundle".to_string());
    }
    unsafe {
        let Some(cls) = AnyClass::get("SMAppService") else {
            return Err("SMAppService class unavailable".to_string());
        };
        let service: *mut AnyObject = msg_send![cls, mainAppService];
        if service.is_null() {
            return Err("mainAppService returned null".to_string());
        }
        let mut err: *mut AnyObject = std::ptr::null_mut();
        let ok: Bool = if enable {
            msg_send![service, registerAndReturnError: &mut err]
        } else {
            msg_send![service, unregisterAndReturnError: &mut err]
        };
        if ok.as_bool() {
            return Ok(());
        }
        let status: isize = msg_send![service, status];
        if enable && (status == 1 || status == 2) {
            return Ok(());
        }
        if !enable && status == 0 {
            return Ok(());
        }
        Err(format!("SMAppService status={status}"))
    }
}

fn legacy_launch_agent_is_enabled() -> bool {
    let Some(path) = plist_path() else {
        return false;
    };
    if !path.exists() {
        return false;
    }
    fs::read_to_string(&path)
        .map(|content| content.contains("<key>RunAtLoad</key>") && content.contains("<true/>"))
        .unwrap_or(false)
}

/// Checks whether MacMouse is currently configured to launch automatically at macOS login.
pub fn is_enabled() -> bool {
    sm_app_service_is_enabled() || legacy_launch_agent_is_enabled()
}

/// Resolves which executable path the LaunchAgent fallback should run on login.
pub fn preferred_executable_path() -> String {
    if std::path::Path::new(INSTALLED_BINARY).exists() {
        return INSTALLED_BINARY.to_string();
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok().or(Some(p)))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| INSTALLED_BINARY.to_string())
}

fn register_bundle_with_launch_services() {
    let lsreg = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    if std::path::Path::new(INSTALLED_APP).exists() {
        let _ = Command::new(lsreg).args(["-f", INSTALLED_APP]).output();
    } else if let Ok(exe) = std::env::current_exe() {
        if let Some(app_dir) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            if app_dir.extension().and_then(|e| e.to_str()) == Some("app") {
                let _ = Command::new(lsreg).arg("-f").arg(app_dir).output();
            }
        }
    }
}

fn remove_legacy_launch_agent() {
    let Some(path) = plist_path() else {
        return;
    };
    let uid = unsafe { libc::getuid() };
    let service = format!("gui/{uid}/{LAUNCH_AGENT_LABEL}");
    let _ = Command::new("/bin/launchctl")
        .args(["bootout", &service])
        .output();
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
}

/// Enables or disables Launch at Login cleanly, ensuring macOS System Settings displays
/// MacMouse's real `AppIcon.icns` logo.
pub fn set_enabled(enable: bool) -> Result<(), String> {
    register_bundle_with_launch_services();

    if enable {
        // 1. Prefer native macOS 13+ SMAppService.mainApp (shows real app logo in "Open at Login")
        if sm_app_service_set_enabled(true).is_ok() {
            // Remove any older raw LaunchAgent plist so there is no duplicate generic entry
            remove_legacy_launch_agent();
            return Ok(());
        }

        // 2. Fallback: LaunchAgent with AssociatedBundleIdentifiers so Login Items binds our app icon
        let path = plist_path().ok_or_else(|| "Could not determine home directory".to_string())?;
        let uid = unsafe { libc::getuid() };
        let domain = format!("gui/{uid}");
        let service = format!("{domain}/{LAUNCH_AGENT_LABEL}");

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir LaunchAgents failed: {e}"))?;
        }
        let exec_path = preferred_executable_path();
        let plist = render_launch_agent_plist(&exec_path);
        fs::write(&path, plist).map_err(|e| format!("write LaunchAgent plist failed: {e}"))?;

        let _ = Command::new("/bin/launchctl")
            .args(["bootout", &service])
            .output();
        let _ = Command::new("/bin/launchctl")
            .args(["bootstrap", &domain, &path.to_string_lossy()])
            .output();
        Ok(())
    } else {
        let _ = sm_app_service_set_enabled(false);
        remove_legacy_launch_agent();
        Ok(())
    }
}

pub fn render_launch_agent_plist(exec_path: &str) -> String {
    let escaped = exec_path
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCH_AGENT_LABEL}</string>
  <key>AssociatedBundleIdentifiers</key>
  <array>
    <string>{BUNDLE_ID}</string>
  </array>
  <key>ProgramArguments</key>
  <array>
    <string>{escaped}</string>
    <string>--background</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>Crashed</key>
    <true/>
  </dict>
  <key>ProcessType</key>
  <string>Interactive</string>
  <key>LimitLoadToSessionType</key>
  <string>Aqua</string>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_renders_valid_background_launch_agent_xml() {
        let xml = render_launch_agent_plist("/Applications/MacMouse.app/Contents/MacOS/macmouse");
        assert!(xml.contains("<string>com.macmouse.app</string>"));
        assert!(xml.contains("<key>AssociatedBundleIdentifiers</key>"));
        assert!(xml.contains("<string>/Applications/MacMouse.app/Contents/MacOS/macmouse</string>"));
        assert!(xml.contains("<string>--background</string>"));
        assert!(xml.contains("<key>RunAtLoad</key>"));
        assert!(xml.contains("<true/>"));
    }
}
