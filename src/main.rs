use macmouse::macos::{hid, permissions, settings};
use macmouse::mapping;
use macmouse::model::{ButtonAction, ButtonLayout};
use macmouse::storage::SettingsStore;
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--enable-autostart") {
        match macmouse::macos::autostart::set_enabled(true) {
            Ok(()) => {
                println!("MacMouse Launch at Login enabled.");
                return;
            }
            Err(err) => {
                eprintln!("Failed to enable MacMouse Launch at Login: {err}");
                std::process::exit(1);
            }
        }
    }

    if args.iter().any(|a| a == "--probe-sensor") {
        let mice = hid::enumerate_connected_mice();
        if let Some(first) = mice.first() {
            println!("{}", macmouse::macos::sensor::run_safe_sensor_probe(first));
        } else {
            println!("No connected physical mouse found.");
        }
        return;
    }

    if args.iter().any(|a| a == "--probe") {
        let test_live_write = args.iter().any(|a| a == "--verify-live-write");
        run_hardware_probe(test_live_write);
        return;
    }

    if args.iter().any(|a| a == "--smoke-window") {
        if let Err(err) = macmouse::ui::run_gui(Some(1200), false) {
            eprintln!("MacMouse smoke-window failed: {err}");
            std::process::exit(1);
        }
        return;
    }

    let start_in_background = args.iter().any(|a| a == "--background");
    if let Err(err) = macmouse::ui::run_gui(None, start_in_background) {
        eprintln!("MacMouse failed to launch: {err}");
        std::process::exit(1);
    }
}

fn run_hardware_probe(verify_live_write: bool) {
    println!("=== MacMouse Hardware & macOS System Probe ===");
    let perms = permissions::current_permission_status(false, false, false);
    println!("Permissions (checked without prompting):");
    println!("  Input Monitoring: {:?}", perms.input_monitoring);
    println!("  Accessibility:    {:?}", perms.accessibility);

    let mice = hid::enumerate_connected_mice();
    println!("\nConnected physical mice detected: {}", mice.len());
    for m in &mice {
        println!(
            "  - {} ({}) [VID:0x{:04x} PID:0x{:04x} Loc:0x{:08x} Reg:0x{:x}]",
            m.name, m.transport, m.vendor_id, m.product_id, m.location_id, m.registry_id
        );
        println!("    Kind: {:?} | Description: {}", m.kind, m.description);
        println!(
            "    Identity: {} (stable={}, source={})",
            m.identity.stable_id, m.identity.is_stable, m.identity.identity_source
        );
        println!(
            "    Detected buttons: {} | Horiz wheel: {} | Hardware DPI: {}",
            m.capabilities.detected_button_count,
            m.capabilities.has_horizontal_wheel,
            m.capabilities.hardware_dpi
        );
    }

    let tp = hid::detect_trackpad();
    println!(
        "\nTrackpad detection: detected={}, built_in={}, name={:?}, transport={:?}",
        tp.detected, tp.built_in, tp.name, tp.transport
    );

    let snap = settings::read_system_snapshot(mice.first());
    println!("\nLive macOS System Mouse Snapshot:");
    println!(
        "  Tracking speed: slider {} (raw Q16={:?})",
        snap.tracking_speed, snap.tracking_raw_q16
    );
    println!("  Pointer acceleration: {}", snap.pointer_acceleration);
    println!("  Secondary click: {:?}", snap.secondary_click);
    println!(
        "  Double-click speed: slider {} (raw ns={:?})",
        snap.double_click_speed, snap.double_click_ns
    );
    println!(
        "  Scroll speed: slider {} | Natural scrolling: {}",
        snap.scroll_speed, snap.natural_scrolling
    );
    println!(
        "  Spring-loading: {} (slider {})",
        snap.spring_loading, snap.spring_loading_speed
    );
    println!(
        "  Accessibility (read-only): ignore_trackpad={}, mouse_keys={}",
        snap.ignore_trackpad_readonly, snap.mouse_keys_readonly
    );
    println!(
        "  Trackpad snapshot: tap_to_click={}, two_finger_right_click={}, speed={}",
        snap.trackpad_tap_to_click, snap.trackpad_two_finger_right_click, snap.trackpad_speed
    );

    if verify_live_write {
        println!("\nNon-destructive Live HID Write Roundtrip (HIDMouseAcceleration):");
        match settings::verify_live_hid_write_roundtrip(mice.first()) {
            Ok((orig, written, restored)) => {
                println!("  original={orig} -> written={written} -> restored={restored}");
            }
            Err(err) => {
                println!("  failed: {err}");
            }
        }
    }

    if let Some(first) = mice.first() {
        let probe_path = env::temp_dir().join("macmouse-probe.json");
        let store = SettingsStore::with_path(&probe_path);
        let mut cfg = store.load();
        let (calibration, active_layout) = {
            let profile = SettingsStore::ensure_device_profile(&mut cfg, &first.id, &first.name);
            profile.buttons.active_layout = ButtonLayout::Two;
            profile
                .buttons
                .current_assignments_mut()
                .actions
                .insert("rearSide".to_string(), ButtonAction::MiddleClick);
            (
                profile.buttons.calibration.clone(),
                profile.buttons.active_layout,
            )
        };
        store.save(&cfg).expect("save probe mapping");
        let reloaded = store.load();
        let saved_action = reloaded
            .devices
            .get(&first.id)
            .and_then(|d| d.buttons.current_assignments().actions.get("rearSide").copied());

        let event_back = mapping::build_tester_event(
            &first.id,
            &first.name,
            "hid",
            0x09,
            4,
            true,
            &calibration,
            active_layout,
        );
        let event_uncal = mapping::build_tester_event(
            &first.id,
            &first.name,
            "hid",
            0x09,
            9,
            true,
            &calibration,
            active_layout,
        );

        println!("\nPersistence & Tester Verification:");
        println!(
            "  Saved & reloaded rearSide mapping for '{}': {:?}",
            first.name, saved_action
        );
        println!(
            "  Tester (usage 4): '{}' | {} | matched_part={:?}",
            event_back.input_name, event_back.raw_code, event_back.matched_part
        );
        println!(
            "  Tester (uncalibrated usage 9): '{}' | {} | matched_part={:?}",
            event_uncal.input_name, event_uncal.raw_code, event_uncal.matched_part
        );

        let _ = std::fs::remove_file(&probe_path);
    }
}
