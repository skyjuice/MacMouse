use macmouse::mapping::{
    MappingDecision, build_tester_event, calibrate_slot, dom_button_to_hid_usage,
    dom_code_to_macos_keycode, format_shortcut_display, lookup_custom_shortcut,
    recover_profile_to_safe_defaults, resolve_button_event, resolve_key_shortcut,
};
use macmouse::model::{
    ButtonAction, ButtonLayout, ButtonProfile, CustomShortcut, WHEEL_CLICK_SLOT_ID,
};

#[test]
fn standard_back_forward_and_wheel_resolve_when_enabled() {
    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile.active_layout = ButtonLayout::Two;

    // Default: rearSide (HID 4) -> Back, frontSide (HID 5) -> Forward, wheelClick (HID 3) -> MiddleClick
    assert_eq!(
        resolve_button_event(&profile, 3, false, false, false),
        MappingDecision::Execute(ButtonAction::MiddleClick)
    );
    assert_eq!(
        resolve_button_event(&profile, 4, false, false, false),
        MappingDecision::Execute(ButtonAction::Back)
    );
    assert_eq!(
        resolve_button_event(&profile, 5, false, false, false),
        MappingDecision::Execute(ButtonAction::Forward)
    );

    // Primary (1) and Secondary (2) always pass through unmodified
    assert_eq!(
        resolve_button_event(&profile, 1, false, false, false),
        MappingDecision::PassThrough
    );
    assert_eq!(
        resolve_button_event(&profile, 2, false, false, false),
        MappingDecision::PassThrough
    );
}

#[test]
fn disabled_action_suppresses_button_event() {
    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile
        .current_assignments_mut()
        .actions
        .insert("rearSide".to_string(), ButtonAction::Disabled);

    assert_eq!(
        resolve_button_event(&profile, 4, false, false, false),
        MappingDecision::Suppress
    );
}

#[test]
fn tester_observational_mode_never_executes_or_suppresses_actions() {
    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile
        .current_assignments_mut()
        .actions
        .insert("rearSide".to_string(), ButtonAction::Disabled);
    profile
        .current_assignments_mut()
        .actions
        .insert("frontSide".to_string(), ButtonAction::MiddleClick);

    // With tester_observing = true, every button MUST pass through without executing actions
    assert_eq!(
        resolve_button_event(&profile, 3, true, false, false),
        MappingDecision::PassThrough
    );
    assert_eq!(
        resolve_button_event(&profile, 4, true, false, false),
        MappingDecision::PassThrough
    );
    assert_eq!(
        resolve_button_event(&profile, 5, true, false, false),
        MappingDecision::PassThrough
    );
}

#[test]
fn emergency_bypass_and_keyboard_recovery_restore_safe_state() {
    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile
        .current_assignments_mut()
        .actions
        .insert("rearSide".to_string(), ButtonAction::Disabled);
    profile
        .current_assignments_mut()
        .actions
        .insert(WHEEL_CLICK_SLOT_ID.to_string(), ButtonAction::Disabled);

    // Emergency bypass immediately passes all clicks through
    assert_eq!(
        resolve_button_event(&profile, 4, false, true, false),
        MappingDecision::PassThrough
    );

    // Keyboard safe-defaults recovery disables remapping and resets assignments
    recover_profile_to_safe_defaults(&mut profile);
    assert!(!profile.remapping_enabled);
    assert_eq!(
        profile.current_assignments().actions.get("rearSide"),
        Some(&ButtonAction::Back)
    );
    assert_eq!(
        profile.current_assignments().actions.get("frontSide"),
        Some(&ButtonAction::Forward)
    );
    assert_eq!(
        profile.current_assignments().actions.get(WHEEL_CLICK_SLOT_ID),
        Some(&ButtonAction::MiddleClick)
    );
}

#[test]
fn cycle_dpi_requires_explicit_hardware_dpi_support() {
    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile
        .current_assignments_mut()
        .actions
        .insert("rearSide".to_string(), ButtonAction::CycleDpi);

    // Unsupported hardware must NOT execute CycleDpi
    assert_eq!(
        resolve_button_event(&profile, 4, false, false, false),
        MappingDecision::PassThrough
    );
    // Explicitly supported model executes CycleDpi
    assert_eq!(
        resolve_button_event(&profile, 4, false, false, true),
        MappingDecision::Execute(ButtonAction::CycleDpi)
    );
}

#[test]
fn manual_calibration_binds_unknown_buttons_and_tester_never_guesses_uncalibrated() {
    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile.active_layout = ButtonLayout::Twelve;

    // Before calibration, HID usage 10 is unknown: tester reports raw code without guessing position
    let uncal_ev = build_tester_event(
        "usb:test",
        "Test Gaming Mouse",
        "hid",
        0x09,
        10,
        true,
        &profile.calibration,
        profile.active_layout,
    );
    assert_eq!(uncal_ev.matched_part, None);
    assert!(!uncal_ev.is_calibrated);
    assert!(uncal_ev.raw_code.contains("HID 0x09:0x0A"));
    assert_eq!(
        resolve_button_event(&profile, 10, false, false, false),
        MappingDecision::PassThrough
    );

    // Primary and secondary clicks cannot be calibrated as side buttons
    assert!(calibrate_slot(&mut profile.calibration, "sideButton6", 1).is_err());
    assert!(calibrate_slot(&mut profile.calibration, "sideButton6", 2).is_err());

    // Calibrate HID usage 10 -> sideButton6 and assign MiddleClick
    calibrate_slot(&mut profile.calibration, "sideButton6", 10).unwrap();
    profile
        .current_assignments_mut()
        .actions
        .insert("sideButton6".to_string(), ButtonAction::MiddleClick);

    let cal_ev = build_tester_event(
        "usb:test",
        "Test Gaming Mouse",
        "hid",
        0x09,
        10,
        true,
        &profile.calibration,
        profile.active_layout,
    );
    assert_eq!(cal_ev.matched_part.as_deref(), Some("sideButton6"));
    assert!(cal_ev.is_calibrated);
    assert_eq!(
        resolve_button_event(&profile, 10, false, false, false),
        MappingDecision::Execute(ButtonAction::MiddleClick)
    );

    // Switching down to 2-button layout ignores sideButton6 until returning to 6 or 12
    profile.active_layout = ButtonLayout::Two;
    assert_eq!(
        resolve_button_event(&profile, 10, false, false, false),
        MappingDecision::PassThrough
    );
}

#[test]
fn dom_button_conversion_accounts_for_middle_and_secondary_swap() {
    assert_eq!(dom_button_to_hid_usage(0), Some(1)); // Primary
    assert_eq!(dom_button_to_hid_usage(1), Some(3)); // DOM middle -> HID 3
    assert_eq!(dom_button_to_hid_usage(2), Some(2)); // DOM secondary -> HID 2
    assert_eq!(dom_button_to_hid_usage(3), Some(4)); // Back -> HID 4
    assert_eq!(dom_button_to_hid_usage(4), Some(5)); // Forward -> HID 5
    assert_eq!(dom_button_to_hid_usage(5), Some(6)); // Extra 6 -> HID 6
    assert_eq!(dom_button_to_hid_usage(-1), None);
}

#[test]
fn preset_shortcuts_and_user_defined_custom_shortcuts_resolve_accurately() {
    // Built-in Copy (⌘C) and Paste (⌘V)
    let copy = resolve_key_shortcut(ButtonAction::Copy, None).unwrap();
    assert_eq!(copy.keycode, 0x08);
    assert!(copy.command && !copy.shift && !copy.option && !copy.control);

    let paste = resolve_key_shortcut(ButtonAction::Paste, None).unwrap();
    assert_eq!(paste.keycode, 0x09);
    assert!(paste.command);

    let shot = resolve_key_shortcut(ButtonAction::Screenshot, None).unwrap();
    assert_eq!(shot.keycode, 0x15); // '4'
    assert!(shot.command && shot.shift);

    // User-defined custom shortcut (e.g. ⌃⌥⇧⌘T) bound to Wheel click
    let (keycode_t, label_t) = dom_code_to_macos_keycode("KeyT").unwrap();
    assert_eq!(keycode_t, 0x11);
    let display = format_shortcut_display(label_t, true, true, false, true);
    assert_eq!(display, "⌃⇧⌘T");

    let custom = CustomShortcut {
        keycode: keycode_t,
        display: display.clone(),
        command: true,
        shift: true,
        option: false,
        control: true,
    };

    let mut profile = ButtonProfile::default();
    profile.remapping_enabled = true;
    profile
        .current_assignments_mut()
        .actions
        .insert(WHEEL_CLICK_SLOT_ID.to_string(), ButtonAction::CustomShortcut);
    profile
        .current_assignments_mut()
        .custom_shortcuts
        .insert(WHEEL_CLICK_SLOT_ID.to_string(), custom.clone());

    assert_eq!(
        resolve_button_event(&profile, 3, false, false, true),
        MappingDecision::Execute(ButtonAction::CustomShortcut)
    );
    let looked_up = lookup_custom_shortcut(&profile, 3).unwrap();
    assert_eq!(looked_up, custom);
    let resolved = resolve_key_shortcut(ButtonAction::CustomShortcut, Some(&looked_up)).unwrap();
    assert_eq!(resolved.keycode, 0x11);
    assert_eq!(resolved.cg_event_flags(), 0x0010_0000 | 0x0002_0000 | 0x0004_0000);

    // Observational tester and emergency bypass still prevent custom shortcuts from firing
    assert_eq!(
        resolve_button_event(&profile, 3, true, false, true),
        MappingDecision::PassThrough
    );
    assert_eq!(
        resolve_button_event(&profile, 3, false, true, true),
        MappingDecision::PassThrough
    );
}
