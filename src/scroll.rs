//! Pure, deterministic scroll wheel transformation engine.
//!
//! Handles independent vertical and horizontal scroll direction, independent sensitivity scaling,
//! and vertical/horizontal axis swapping across line, pixel, and fixed-point scroll deltas.

use crate::model::{ScrollSettings, WheelDirection};

/// Raw macOS CoreGraphics scroll wheel delta payload.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollDelta {
    /// Axis 1 = vertical line delta (`kCGScrollWheelEventDeltaAxis1`).
    pub line_y: i64,
    /// Axis 2 = horizontal line delta (`kCGScrollWheelEventDeltaAxis2`).
    pub line_x: i64,
    /// Axis 1 = vertical pixel delta (`kCGScrollWheelEventPointDeltaAxis1`).
    pub point_y: i64,
    /// Axis 2 = horizontal pixel delta (`kCGScrollWheelEventPointDeltaAxis2`).
    pub point_x: i64,
    /// Axis 1 = vertical fixed-point delta (`kCGScrollWheelEventFixedPtDeltaAxis1`).
    pub fixed_y: f64,
    /// Axis 2 = horizontal fixed-point delta (`kCGScrollWheelEventFixedPtDeltaAxis2`).
    pub fixed_x: f64,
    /// True for continuous/touchpad/Magic Mouse surface scroll events, false for notched wheels.
    pub is_continuous: bool,
}

/// Converts a 1..=10 UI sensitivity slider into a smooth multiplier where `5 == 1.0`.
pub fn sensitivity_multiplier(slider: u8) -> f64 {
    let clamped = slider.clamp(1, 10);
    match clamped {
        1 => 0.25,
        2 => 0.40,
        3 => 0.60,
        4 => 0.80,
        5 => 1.00,
        6 => 1.30,
        7 => 1.65,
        8 => 2.05,
        9 => 2.50,
        10 => 3.00,
        _ => 1.00,
    }
}

/// Effective scroll transform parameters derived from `ScrollSettings`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollTransformConfig {
    pub invert_vertical: bool,
    pub invert_horizontal: bool,
    pub swap_axes: bool,
    pub vertical_scale: f64,
    pub horizontal_scale: f64,
    /// When true, continuous MacBook Trackpad / Magic Trackpad scroll streams (`is_continuous == true`)
    /// pass through completely untouched while discrete external mouse wheels get transformed.
    pub preserve_trackpad_scroll: bool,
}

impl ScrollTransformConfig {
    /// Derives transform parameters for independent axis control (gaming / custom wheel mode).
    pub fn from_settings(settings: &ScrollSettings, use_independent_axes: bool) -> Self {
        if use_independent_axes {
            Self {
                invert_vertical: settings.vertical_direction == WheelDirection::Reversed,
                invert_horizontal: settings.horizontal_direction == WheelDirection::Reversed,
                swap_axes: settings.swap_axes,
                vertical_scale: sensitivity_multiplier(settings.vertical_speed),
                horizontal_scale: sensitivity_multiplier(settings.horizontal_speed),
                preserve_trackpad_scroll: settings.preserve_trackpad_scroll,
            }
        } else {
            let scale = sensitivity_multiplier(settings.scroll_speed);
            Self {
                invert_vertical: false,
                invert_horizontal: false,
                swap_axes: false,
                vertical_scale: scale,
                horizontal_scale: scale,
                preserve_trackpad_scroll: settings.preserve_trackpad_scroll,
            }
        }
    }

    pub fn is_identity(&self) -> bool {
        !self.invert_vertical
            && !self.invert_horizontal
            && !self.swap_axes
            && (self.vertical_scale - 1.0).abs() < f64::EPSILON
            && (self.horizontal_scale - 1.0).abs() < f64::EPSILON
    }
}

/// Applies direction inversion, independent axis scaling, and optional axis swap to a scroll event.
///
/// Order of operations:
/// 0. If `cfg.preserve_trackpad_scroll && delta.is_continuous`, immediately return `delta` untouched
///    so MacBook Trackpad two-finger scrolling and momentum retain native macOS Natural Scrolling.
/// 1. Axis swap (if enabled): physical vertical wheel movement becomes horizontal output and vice versa.
/// 2. Per-output-axis direction sign (`Standard` = +1, `Reversed` = -1).
/// 3. Per-output-axis sensitivity multiplier (`1..=10` slider).
///
/// For non-zero discrete line/point deltas, scaling guarantees a minimum magnitude of 1 in the
/// resulting direction so low sensitivity settings never drop single wheel notches completely.
pub fn transform_scroll(delta: ScrollDelta, cfg: ScrollTransformConfig) -> ScrollDelta {
    if cfg.preserve_trackpad_scroll && delta.is_continuous {
        return delta;
    }
    if cfg.is_identity() {
        return delta;
    }

    let (raw_line_y, raw_line_x) = if cfg.swap_axes {
        (delta.line_x, delta.line_y)
    } else {
        (delta.line_y, delta.line_x)
    };

    let (raw_point_y, raw_point_x) = if cfg.swap_axes {
        (delta.point_x, delta.point_y)
    } else {
        (delta.point_y, delta.point_x)
    };

    let (raw_fixed_y, raw_fixed_x) = if cfg.swap_axes {
        (delta.fixed_x, delta.fixed_y)
    } else {
        (delta.fixed_y, delta.fixed_x)
    };

    let sign_y = if cfg.invert_vertical { -1.0 } else { 1.0 };
    let sign_x = if cfg.invert_horizontal { -1.0 } else { 1.0 };

    let line_y = scale_integer_delta(raw_line_y, cfg.vertical_scale * sign_y);
    let line_x = scale_integer_delta(raw_line_x, cfg.horizontal_scale * sign_x);
    let point_y = scale_integer_delta(raw_point_y, cfg.vertical_scale * sign_y);
    let point_x = scale_integer_delta(raw_point_x, cfg.horizontal_scale * sign_x);
    let fixed_y = raw_fixed_y * cfg.vertical_scale * sign_y;
    let fixed_x = raw_fixed_x * cfg.horizontal_scale * sign_x;

    ScrollDelta {
        line_y,
        line_x,
        point_y,
        point_x,
        fixed_y,
        fixed_x,
        is_continuous: delta.is_continuous,
    }
}

fn scale_integer_delta(value: i64, factor: f64) -> i64 {
    if value == 0 {
        return 0;
    }
    let scaled = (value as f64) * factor;
    let rounded = scaled.round() as i64;
    if rounded == 0 {
        if scaled.is_sign_negative() { -1 } else { 1 }
    } else {
        rounded
    }
}
