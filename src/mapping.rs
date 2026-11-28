use crate::model::{
    ButtonAction, ButtonLayout, ButtonProfile, CalibrationMap, CustomShortcut, TesterButtonEvent,
    WHEEL_CLICK_SLOT_ID, side_button_slot_id,
};

/// Resolved macOS keyboard shortcut ready to post via `CGEventCreateKeyboardEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedKeyShortcut {
    pub keycode: u16,
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

impl ResolvedKeyShortcut {
    pub fn cg_event_flags(self) -> u64 {
        let mut flags = 0u64;
        if self.command {
            flags |= 0x0010_0000; // kCGEventFlagMaskCommand
        }
        if self.shift {
            flags |= 0x0002_0000; // kCGEventFlagMaskShift
        }
        if self.option {
            flags |= 0x0008_0000; // kCGEventFlagMaskAlternate
        }
        if self.control {
            flags |= 0x0004_0000; // kCGEventFlagMaskControl
        }
        flags
    }
}

/// Resolves a `ButtonAction` (and optional per-slot `CustomShortcut`) into a macOS keystroke.
pub fn resolve_key_shortcut(
    action: ButtonAction,
    custom: Option<&CustomShortcut>,
) -> Option<ResolvedKeyShortcut> {
    match action {
        ButtonAction::Back => Some(ResolvedKeyShortcut {
            keycode: 0x21, // kVK_ANSI_LeftBracket '['
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::Forward => Some(ResolvedKeyShortcut {
            keycode: 0x1E, // kVK_ANSI_RightBracket ']'
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::Copy => Some(ResolvedKeyShortcut {
            keycode: 0x08, // kVK_ANSI_C
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::Paste => Some(ResolvedKeyShortcut {
            keycode: 0x09, // kVK_ANSI_V
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::Cut => Some(ResolvedKeyShortcut {
            keycode: 0x07, // kVK_ANSI_X
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::Undo => Some(ResolvedKeyShortcut {
            keycode: 0x06, // kVK_ANSI_Z
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::Screenshot => Some(ResolvedKeyShortcut {
            keycode: 0x15, // kVK_ANSI_4
            command: true,
            shift: true,
            option: false,
            control: false,
        }),
        ButtonAction::Spotlight => Some(ResolvedKeyShortcut {
            keycode: 0x31, // kVK_Space
            command: true,
            shift: false,
            option: false,
            control: false,
        }),
        ButtonAction::CustomShortcut => custom.map(|c| ResolvedKeyShortcut {
            keycode: c.keycode,
            command: c.command,
            shift: c.shift,
            option: c.option,
            control: c.control,
        }),
        ButtonAction::MiddleClick | ButtonAction::CycleDpi | ButtonAction::Disabled => None,
    }
}

/// Resolves the custom shortcut bound to a HID usage on the active layout, if any.
pub fn lookup_custom_shortcut(profile: &ButtonProfile, hid_usage: u32) -> Option<CustomShortcut> {
    let slot_id = resolve_slot_for_hid_usage(&profile.calibration, profile.active_layout, hid_usage)?;
    profile
        .current_assignments()
        .custom_shortcuts
        .get(slot_id)
        .cloned()
}

/// Maps a standard DOM `KeyboardEvent.code` string to an Apple Carbon `kVK_*` virtual keycode
/// and concise display label.
pub fn dom_code_to_macos_keycode(code: &str) -> Option<(u16, &'static str)> {
    let pair = match code {
        "KeyA" => (0x00, "A"),
        "KeyS" => (0x01, "S"),
        "KeyD" => (0x02, "D"),
        "KeyF" => (0x03, "F"),
        "KeyH" => (0x04, "H"),
        "KeyG" => (0x05, "G"),
        "KeyZ" => (0x06, "Z"),
        "KeyX" => (0x07, "X"),
        "KeyC" => (0x08, "C"),
        "KeyV" => (0x09, "V"),
        "KeyB" => (0x0B, "B"),
        "KeyQ" => (0x0C, "Q"),
        "KeyW" => (0x0D, "W"),
        "KeyE" => (0x0E, "E"),
        "KeyR" => (0x0F, "R"),
        "KeyY" => (0x10, "Y"),
        "KeyT" => (0x11, "T"),
        "Digit1" => (0x12, "1"),
        "Digit2" => (0x13, "2"),
        "Digit3" => (0x14, "3"),
        "Digit4" => (0x15, "4"),
        "Digit6" => (0x16, "6"),
        "Digit5" => (0x17, "5"),
        "Equal" => (0x18, "="),
        "Digit9" => (0x19, "9"),
        "Digit7" => (0x1A, "7"),
        "Minus" => (0x1B, "-"),
        "Digit8" => (0x1C, "8"),
        "Digit0" => (0x1D, "0"),
        "BracketRight" => (0x1E, "]"),
        "KeyO" => (0x1F, "O"),
        "KeyU" => (0x20, "U"),
        "BracketLeft" => (0x21, "["),
        "KeyI" => (0x22, "I"),
        "KeyP" => (0x23, "P"),
        "Enter" | "NumpadEnter" => (0x24, "↩"),
        "KeyL" => (0x25, "L"),
        "KeyJ" => (0x26, "J"),
        "Quote" => (0x27, "'"),
        "KeyK" => (0x28, "K"),
        "Semicolon" => (0x29, ";"),
        "Backslash" => (0x2A, "\\"),
        "Comma" => (0x2B, ","),
        "Slash" => (0x2C, "/"),
        "KeyN" => (0x2D, "N"),
        "KeyM" => (0x2E, "M"),
        "Period" => (0x2F, "."),
        "Tab" => (0x30, "⇥"),
        "Space" => (0x31, "Space"),
        "Backquote" => (0x32, "`"),
        "Backspace" => (0x33, "⌫"),
        "Escape" => (0x35, "Esc"),
        "F1" => (0x7A, "F1"),
        "F2" => (0x78, "F2"),
        "F3" => (0x63, "F3"),
        "F4" => (0x76, "F4"),
        "F5" => (0x60, "F5"),
        "F6" => (0x61, "F6"),
        "F7" => (0x62, "F7"),
        "F8" => (0x64, "F8"),
        "F9" => (0x65, "F9"),
        "F10" => (0x6D, "F10"),
        "F11" => (0x67, "F11"),
        "F12" => (0x6F, "F12"),
        "Home" => (0x73, "Home"),
        "PageUp" => (0x74, "PgUp"),
        "Delete" => (0x75, "⌦"),
        "End" => (0x77, "End"),
        "PageDown" => (0x79, "PgDn"),
        "ArrowLeft" => (0x7B, "←"),
        "ArrowRight" => (0x7C, "→"),
        "ArrowDown" => (0x7D, "↓"),
        "ArrowUp" => (0x7E, "↑"),
        _ => return None,
    };
    Some(pair)
}

/// Formats a shortcut using standard macOS modifier symbol order (`⌃⌥⇧⌘`).
pub fn format_shortcut_display(
    key_label: &str,
    command: bool,
    shift: bool,
    option: bool,
    control: bool,
) -> String {
    let mut out = String::new();
    if control {
        out.push('⌃');
    }
    if option {
        out.push('⌥');
    }
    if shift {
        out.push('⇧');
    }
    if command {
        out.push('⌘');
    }
    out.push_str(key_label);
    out
}

/// Result of evaluating a physical button press against the active device mapping and tester state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MappingDecision {
    /// Pass the original event through unmodified (e.g., tester active, bypass enabled, or unmapped button).
    PassThrough,
    /// Suppress the event completely (assigned to `Disabled`).
    Suppress,
    /// Intercept the original event and execute the assigned action.
    Execute(ButtonAction),
}

/// Pure resolver that decides what a physical mouse button should do, keeping tester observation
/// strictly side-effect free and honoring hardware DPI capability guards and emergency bypass.
pub fn resolve_button_event(
    profile: &ButtonProfile,
    hid_usage: u32,
    tester_observing: bool,
    emergency_bypass: bool,
    supports_hardware_dpi: bool,
) -> MappingDecision {
    // Requirement: Keep the tester observational and allow instant keyboard recovery.
    if tester_observing || emergency_bypass || !profile.remapping_enabled {
        return MappingDecision::PassThrough;
    }

    // Never remap primary (1) or secondary (2) clicks through gaming button remapping;
    // secondary click behavior is managed via macOS HIDPointerButtonMode.
    if hid_usage <= 2 {
        return MappingDecision::PassThrough;
    }

    let Some(slot_id) = resolve_slot_for_hid_usage(&profile.calibration, profile.active_layout, hid_usage) else {
        return MappingDecision::PassThrough;
    };

    let assignments = profile.current_assignments();
    let Some(&action) = assignments.actions.get(slot_id) else {
        return MappingDecision::PassThrough;
    };

    match action {
        ButtonAction::Disabled => MappingDecision::Suppress,
        ButtonAction::CycleDpi if !supports_hardware_dpi => MappingDecision::PassThrough,
        other => MappingDecision::Execute(other),
    }
}

/// Resolves a 1-based HID button usage to an active slot ID within the selected layout,
/// ONLY if it is calibrated (either explicitly calibrated or a known standard wheel/back/forward code).
pub fn resolve_slot_for_hid_usage<'a>(
    calibration: &'a CalibrationMap,
    layout: ButtonLayout,
    hid_usage: u32,
) -> Option<&'a str> {
    let slot = calibration.slot_for_hid_usage(hid_usage)?;
    if slot == WHEEL_CLICK_SLOT_ID {
        return Some(slot);
    }
    // Verify the calibrated side button is within the currently active layout count.
    if let Some(side_num) = side_number_from_slot(slot) {
        if side_num <= layout.count() {
            return Some(slot);
        }
    }
    None
}

/// Converts a slot ID (`rearSide`, `frontSide`, `sideButton3`..`sideButton12`) to its 1-based side button number.
pub fn side_number_from_slot(slot: &str) -> Option<usize> {
    match slot {
        "rearSide" => Some(1),
        "frontSide" => Some(2),
        other => other
            .strip_prefix("sideButton")
            .and_then(|num| num.parse::<usize>().ok()),
    }
}

/// Assigns a physical HID button usage to a logical slot during manual calibration.
/// Removes any previous binding for the same HID usage so one physical button maps unambiguously.
pub fn calibrate_slot(calibration: &mut CalibrationMap, slot_id: &str, hid_usage: u32) -> Result<(), String> {
    if hid_usage == 0 {
        return Err("Invalid HID button usage 0".to_string());
    }
    if hid_usage <= 2 {
        return Err("Primary and secondary mouse clicks cannot be calibrated as side buttons.".to_string());
    }
    // Remove any existing slot claiming this physical HID usage.
    let existing_slots: Vec<String> = calibration
        .slot_to_hid_usage
        .iter()
        .filter_map(|(k, &v)| if v == hid_usage { Some(k.clone()) } else { None })
        .collect();
    for key in existing_slots {
        calibration.slot_to_hid_usage.remove(&key);
    }
    calibration
        .slot_to_hid_usage
        .insert(slot_id.to_string(), hid_usage);
    Ok(())
}

/// Standard human-readable name for a 1-based HID button usage (Button Page 0x09).
pub fn hid_button_name(hid_usage: u32) -> String {
    match hid_usage {
        1 => "Primary button".to_string(),
        2 => "Secondary button".to_string(),
        3 => "Wheel click / middle button".to_string(),
        4 => "Back button".to_string(),
        5 => "Forward button".to_string(),
        n => format!("Extra button {n}"),
    }
}

/// Builds an observational `TesterButtonEvent` without guessing physical positions for uncalibrated inputs.
pub fn build_tester_event(
    device_id: impl Into<String>,
    device_name: impl Into<String>,
    source: impl Into<String>,
    usage_page: u32,
    hid_usage: u32,
    pressed: bool,
    calibration: &CalibrationMap,
    layout: ButtonLayout,
) -> TesterButtonEvent {
    let cg_button_number = hid_usage.saturating_sub(1) as i64;
    let raw_code = format!(
        "HID 0x{:02X}:0x{:02X} · CG button {}",
        usage_page, hid_usage, cg_button_number
    );

    let (matched_part, is_calibrated) = match hid_usage {
        1 => (Some("primary".to_string()), true),
        2 => (Some("secondary".to_string()), true),
        _ => match resolve_slot_for_hid_usage(calibration, layout, hid_usage) {
            Some(slot) => (Some(slot.to_string()), true),
            // Requirement: For uncalibrated inputs, show the code without guessing the physical position.
            None => (None, false),
        },
    };

    let input_name = match &matched_part {
        Some(slot) if slot != "primary" && slot != "secondary" && slot != WHEEL_CLICK_SLOT_ID => {
            if let Some(num) = side_number_from_slot(slot) {
                format!("{} (Side button {})", hid_button_name(hid_usage), num)
            } else {
                hid_button_name(hid_usage)
            }
        }
        _ => hid_button_name(hid_usage),
    };

    TesterButtonEvent {
        device_id: device_id.into(),
        device_name: device_name.into(),
        source: source.into(),
        input_name,
        usage_page,
        hid_usage,
        cg_button_number,
        pressed,
        matched_part,
        is_calibrated,
        raw_code,
    }
}

/// Converts a browser DOM `MouseEvent.button` code into a 1-based HID button usage.
/// Note DOM order swaps middle (1) and secondary (2) compared to USB HID & CGEvent!
/// DOM: 0=Primary, 1=Middle, 2=Secondary, 3=Back, 4=Forward, N>=5 => Extra N+1.
/// HID: 1=Primary, 2=Secondary, 3=Middle, 4=Back, 5=Forward, N>=6.
pub fn dom_button_to_hid_usage(dom_button: i32) -> Option<u32> {
    match dom_button {
        0 => Some(1),
        1 => Some(3),
        2 => Some(2),
        n if n >= 3 => Some((n + 1) as u32),
        _ => None,
    }
}

/// Restores safe defaults and disables active remapping for keyboard recovery.
pub fn recover_profile_to_safe_defaults(profile: &mut ButtonProfile) {
    profile.remapping_enabled = false;
    profile.reset_current_layout();
    for idx in 1..=profile.active_layout.count() {
        let slot = side_button_slot_id(idx);
        let default_action = match idx {
            1 => ButtonAction::Back,
            2 => ButtonAction::Forward,
            _ => ButtonAction::Disabled,
        };
        profile
            .current_assignments_mut()
            .actions
            .insert(slot, default_action);
    }
}
