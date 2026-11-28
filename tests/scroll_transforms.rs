use macmouse::model::{ScrollSettings, WheelDirection};
use macmouse::scroll::{
    ScrollDelta, ScrollTransformConfig, sensitivity_multiplier, transform_scroll,
};

fn sample_delta(line_y: i64, line_x: i64) -> ScrollDelta {
    ScrollDelta {
        line_y,
        line_x,
        point_y: line_y * 10,
        point_x: line_x * 10,
        fixed_y: (line_y as f64) * 1.5,
        fixed_x: (line_x as f64) * 1.5,
        is_continuous: false,
    }
}

#[test]
fn identity_transform_preserves_all_deltas() {
    let settings = ScrollSettings::default();
    let cfg = ScrollTransformConfig::from_settings(&settings, true);
    assert!(cfg.is_identity());

    let input = sample_delta(3, -2);
    let output = transform_scroll(input, cfg);
    assert_eq!(output, input);
}

#[test]
fn independent_vertical_and_horizontal_direction_reversal() {
    let mut settings = ScrollSettings::default();
    settings.vertical_direction = WheelDirection::Reversed;
    settings.horizontal_direction = WheelDirection::Standard;

    let cfg = ScrollTransformConfig::from_settings(&settings, true);
    let out = transform_scroll(sample_delta(4, 2), cfg);

    assert_eq!(out.line_y, -4);
    assert_eq!(out.line_x, 2);
    assert_eq!(out.point_y, -40);
    assert_eq!(out.point_x, 20);
    assert!((out.fixed_y - (-6.0)).abs() < 1e-6);
    assert!((out.fixed_x - 3.0).abs() < 1e-6);

    // Reverse only horizontal while vertical stays standard
    settings.vertical_direction = WheelDirection::Standard;
    settings.horizontal_direction = WheelDirection::Reversed;
    let cfg2 = ScrollTransformConfig::from_settings(&settings, true);
    let out2 = transform_scroll(sample_delta(4, 2), cfg2);

    assert_eq!(out2.line_y, 4);
    assert_eq!(out2.line_x, -2);
    assert_eq!(out2.point_y, 40);
    assert_eq!(out2.point_x, -20);
}

#[test]
fn independent_axis_sensitivity_scaling() {
    let mut settings = ScrollSettings::default();
    settings.vertical_speed = 10; // 3.0x
    settings.horizontal_speed = 2; // 0.40x

    let cfg = ScrollTransformConfig::from_settings(&settings, true);
    assert!((cfg.vertical_scale - 3.0).abs() < 1e-6);
    assert!((cfg.horizontal_scale - 0.4).abs() < 1e-6);

    let out = transform_scroll(sample_delta(5, 5), cfg);
    assert_eq!(out.line_y, 15);
    assert_eq!(out.line_x, 2);
    assert_eq!(out.point_y, 150);
    assert_eq!(out.point_x, 20);
}

#[test]
fn low_sensitivity_never_drops_single_wheel_notch_to_zero() {
    let mut settings = ScrollSettings::default();
    settings.vertical_speed = 1; // 0.25x
    settings.horizontal_speed = 1; // 0.25x

    let cfg = ScrollTransformConfig::from_settings(&settings, true);
    let out = transform_scroll(sample_delta(1, -1), cfg);

    // Non-zero single wheel clicks clamp to at least +/-1 so scrolling never stalls
    assert_eq!(out.line_y, 1);
    assert_eq!(out.line_x, -1);

    // Zero axes remain zero
    let zero_out = transform_scroll(sample_delta(0, 1), cfg);
    assert_eq!(zero_out.line_y, 0);
    assert_eq!(zero_out.line_x, 1);
}

#[test]
fn swap_axes_combined_with_independent_direction_and_speed() {
    let mut settings = ScrollSettings::default();
    settings.swap_axes = true;
    // Output vertical comes from input horizontal; output horizontal comes from input vertical
    settings.vertical_direction = WheelDirection::Reversed;
    settings.horizontal_direction = WheelDirection::Standard;
    settings.vertical_speed = 5; // 1.0x
    settings.horizontal_speed = 10; // 3.0x
    settings.preserve_trackpad_scroll = false;

    let cfg = ScrollTransformConfig::from_settings(&settings, true);
    let input = ScrollDelta {
        line_y: 2,   // physical vertical wheel -> becomes output horizontal
        line_x: 3,   // physical horizontal wheel -> becomes output vertical
        point_y: 20,
        point_x: 30,
        fixed_y: 2.0,
        fixed_x: 3.0,
        is_continuous: true,
    };

    let out = transform_scroll(input, cfg);
    assert_eq!(out.line_y, -3);
    assert_eq!(out.line_x, 6);
    assert_eq!(out.point_y, -30);
    assert_eq!(out.point_x, 60);
    assert!((out.fixed_y - (-3.0)).abs() < 1e-6);
    assert!((out.fixed_x - 6.0).abs() < 1e-6);
    assert!(out.is_continuous);
}

#[test]
fn preserve_trackpad_scroll_isolates_continuous_touchpad_from_external_mouse_wheel() {
    let mut settings = ScrollSettings::default();
    assert!(settings.preserve_trackpad_scroll, "Trackpad isolation should default ON");
    settings.vertical_direction = WheelDirection::Reversed;
    settings.horizontal_direction = WheelDirection::Reversed;
    settings.swap_axes = true;
    settings.vertical_speed = 10;
    settings.horizontal_speed = 2;

    let cfg = ScrollTransformConfig::from_settings(&settings, true);

    // Continuous two-finger MacBook Trackpad scroll passes through 100% untouched!
    let trackpad_input = ScrollDelta {
        line_y: 0,
        line_x: 0,
        point_y: -18,
        point_x: 7,
        fixed_y: -1.8,
        fixed_x: 0.7,
        is_continuous: true,
    };
    assert_eq!(transform_scroll(trackpad_input, cfg), trackpad_input);

    // Discrete external mouse wheel still gets reversed, swapped, and scaled under the exact same config!
    let mouse_wheel_input = ScrollDelta {
        line_y: 2,
        line_x: 5,
        point_y: 20,
        point_x: 50,
        fixed_y: 2.0,
        fixed_x: 5.0,
        is_continuous: false,
    };
    let mouse_out = transform_scroll(mouse_wheel_input, cfg);
    assert_eq!(mouse_out.line_y, -15); // input X (5) -> swapped to Y, inverted (-), scaled 3.0x = -15
    assert_eq!(mouse_out.line_x, -1);  // input Y (2) -> swapped to X, inverted (-), scaled 0.4x = -0.8 -> -1
    assert!(!mouse_out.is_continuous);
}

#[test]
fn sensitivity_curve_is_monotonically_increasing_and_clamped() {
    let mut prev = 0.0;
    for slider in 1..=10 {
        let mult = sensitivity_multiplier(slider);
        assert!(mult > prev, "slider {slider} should exceed {prev}");
        prev = mult;
    }
    assert_eq!(sensitivity_multiplier(0), sensitivity_multiplier(1));
    assert_eq!(sensitivity_multiplier(99), sensitivity_multiplier(10));
}
