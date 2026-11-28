use macmouse::macos::hid::{
    build_capabilities, build_device_identity, classify_device_kind, simulated_preview_devices,
};
use macmouse::mapping::calibrate_slot;
use macmouse::model::{
    AppearanceMode, ButtonAction, ButtonLayout, CustomShortcut, DeviceKind, SurfaceStyle,
    WheelDirection,
};
use macmouse::storage::SettingsStore;
use tempfile::TempDir;

#[test]
fn per_device_and_per_layout_settings_persist_independently() {
    let dir = TempDir::new().unwrap();
    let store = SettingsStore::with_path(dir.path().join("settings.json"));

    let mut cfg = store.load();
    assert_eq!(cfg.schema_version, 1);

    // Configure Gaming Mouse across 2-button and 12-button layouts independently
    {
        let gaming = SettingsStore::ensure_device_profile(
            &mut cfg,
            "usb:0c45:769b:todak-dang-anum",
            "TODAK Dang Anum",
        );
        gaming.pointer.tracking_speed = 8;
        gaming.scroll.vertical_direction = WheelDirection::Reversed;
        gaming.scroll.swap_axes = true;
        gaming.scroll.vertical_speed = 7;
        gaming.scroll.horizontal_speed = 3;
        gaming.scroll.preserve_trackpad_scroll = false;

        gaming.buttons.active_layout = ButtonLayout::Two;
        gaming
            .buttons
            .current_assignments_mut()
            .actions
            .insert("rearSide".to_string(), ButtonAction::Copy);
        gaming
            .buttons
            .current_assignments_mut()
            .actions
            .insert("wheelClick".to_string(), ButtonAction::CustomShortcut);
        gaming
            .buttons
            .current_assignments_mut()
            .custom_shortcuts
            .insert(
                "wheelClick".to_string(),
                CustomShortcut {
                    keycode: 0x09,
                    display: "⌘V".to_string(),
                    command: true,
                    shift: false,
                    option: false,
                    control: false,
                },
            );

        gaming.buttons.active_layout = ButtonLayout::Twelve;
        gaming
            .buttons
            .current_assignments_mut()
            .actions
            .insert("sideButton12".to_string(), ButtonAction::Forward);
        calibrate_slot(&mut gaming.buttons.calibration, "sideButton12", 14).unwrap();
    }

    // Configure separate Magic Mouse profile
    {
        let magic = SettingsStore::ensure_device_profile(
            &mut cfg,
            "bt:05ac:0269:sn:MAGIC123",
            "Magic Mouse",
        );
        magic.pointer.tracking_speed = 4;
        magic.pointer.smart_zoom = false;
        magic.scroll.inertia = false;
    }

    cfg.shared_accessibility.double_click_speed = 7;
    cfg.trackpad.tap_to_click = false;
    cfg.trackpad.two_finger_secondary_click = false;
    cfg.trackpad.tracking_speed = 8;
    cfg.surface_style = SurfaceStyle::Frosted;
    cfg.appearance_mode = AppearanceMode::Dark;
    cfg.glass_opacity = 42;
    cfg.keep_running_in_menubar = false;
    cfg.last_selected_device_id = Some("usb:0c45:769b:todak-dang-anum".to_string());

    store.save(&cfg).unwrap();

    // Reload from disk and verify exact isolation and fidelity
    let loaded = store.load();
    assert_eq!(
        loaded.last_selected_device_id.as_deref(),
        Some("usb:0c45:769b:todak-dang-anum")
    );
    assert_eq!(loaded.shared_accessibility.double_click_speed, 7);
    assert!(!loaded.trackpad.tap_to_click);
    assert!(!loaded.trackpad.two_finger_secondary_click);
    assert_eq!(loaded.trackpad.tracking_speed, 8);
    assert_eq!(loaded.surface_style, SurfaceStyle::Frosted);
    assert_eq!(loaded.appearance_mode, AppearanceMode::Dark);
    assert_eq!(loaded.glass_opacity, 42);
    assert!(!loaded.keep_running_in_menubar);

    let g = loaded.devices.get("usb:0c45:769b:todak-dang-anum").unwrap();
    assert_eq!(g.pointer.tracking_speed, 8);
    assert_eq!(g.scroll.vertical_direction, WheelDirection::Reversed);
    assert!(g.scroll.swap_axes);
    assert!(!g.scroll.preserve_trackpad_scroll);
    assert_eq!(g.buttons.active_layout, ButtonLayout::Twelve);
    assert_eq!(
        g.buttons.layouts["2"].actions.get("rearSide"),
        Some(&ButtonAction::Copy)
    );
    assert_eq!(
        g.buttons.layouts["2"].actions.get("wheelClick"),
        Some(&ButtonAction::CustomShortcut)
    );
    assert_eq!(
        g.buttons.layouts["2"]
            .custom_shortcuts
            .get("wheelClick")
            .map(|c| c.display.as_str()),
        Some("⌘V")
    );
    assert_eq!(
        g.buttons.layouts["12"].actions.get("sideButton12"),
        Some(&ButtonAction::Forward)
    );
    assert_eq!(
        g.buttons.calibration.slot_to_hid_usage.get("sideButton12"),
        Some(&14)
    );

    let m = loaded.devices.get("bt:05ac:0269:sn:MAGIC123").unwrap();
    assert_eq!(m.pointer.tracking_speed, 4);
    assert!(!m.pointer.smart_zoom);
    assert!(!m.scroll.inertia);
    assert!(m.scroll.preserve_trackpad_scroll);
}

#[test]
fn corrupt_or_missing_settings_file_falls_back_gracefully() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.json");
    let store = SettingsStore::with_path(&path);

    // Missing file returns clean defaults
    let default_cfg = store.load();
    assert_eq!(default_cfg.schema_version, 1);
    assert!(default_cfg.devices.is_empty());

    // Corrupt JSON also returns defaults instead of panicking
    std::fs::write(&path, "{ not valid json !!!").unwrap();
    let recovered = store.load();
    assert_eq!(recovered.schema_version, 1);
    assert!(recovered.devices.is_empty());
}

#[test]
fn device_identity_classification_and_capability_guards() {
    let serial_id = build_device_identity(0x046D, 0xC08B, 0x0100, "USB", Some("SN-9988"), "G502");
    assert!(serial_id.is_stable);
    assert_eq!(serial_id.stable_id, "usb:046d:c08b:sn:SN-9988");

    let vid_pid_id = build_device_identity(0x0C45, 0x769B, 0x02130000, "USB", None, "TODAK Dang Anum");
    assert!(vid_pid_id.is_stable);
    assert_eq!(vid_pid_id.stable_id, "usb:0c45:769b:todak-dang-anum");

    let ephemeral_id = build_device_identity(0, 0, 0x1234, "Bluetooth", None, "Unknown");
    assert!(!ephemeral_id.is_stable);

    assert_eq!(
        classify_device_kind(0x05AC, 0x0269, "Magic Mouse", "Apple", 2),
        DeviceKind::MagicMouse
    );
    assert_eq!(
        classify_device_kind(0x0C45, 0x769B, "TODAK Dang Anum", "", 5),
        DeviceKind::GamingMouse
    );
    assert_eq!(
        classify_device_kind(0x046D, 0xC077, "USB Optical Mouse", "Logitech", 3),
        DeviceKind::StandardMouse
    );

    // Real gaming mouse gets macOS Sensor Engine (effective DPI + polling pacing up to USB ceiling)
    // while keeping direct unverified firmware EEPROM writes strictly disabled!
    let real_gaming_caps = build_capabilities(DeviceKind::GamingMouse, 5, true, false, 1000);
    assert!(real_gaming_caps.hardware_dpi);
    assert!(real_gaming_caps.hardware_polling_rate);
    assert!(!real_gaming_caps.direct_firmware_write);
    assert!(real_gaming_caps.button_remapping);
    assert_eq!(real_gaming_caps.polling_rates_hz, vec![125, 250, 500, 1000]);

    // Simulated preview devices are explicitly flagged as simulated
    let sims = simulated_preview_devices();
    assert_eq!(sims.len(), 3);
    assert!(sims.iter().all(|d| d.is_simulated && !d.is_connected));
}
