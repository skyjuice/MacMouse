//! Pure sensor sensitivity (effective DPI), DPI stage cycling, and polling-rate pacing logic.
//!
//! Keeps hardware DPI presets/stages cleanly separated from macOS's Tracking speed slider,
//! and guarantees zero lost pointer movement when software polling-rate pacing coalesces events.

/// Default 4-stage gaming DPI preset ladder.
pub const DEFAULT_DPI_STAGES: [u32; 4] = [400, 800, 1600, 3200];

/// Standard USB polling rate presets (Hz).
pub const STANDARD_POLLING_RATES_HZ: [u32; 4] = [125, 250, 500, 1000];

/// Computes the combined macOS Q16.16 `HIDMouseAcceleration` scaling value given:
/// - `tracking_slider`: macOS Tracking speed (`1..=10`), kept independent from DPI
/// - `base_hardware_dpi`: physical hardware DPI currently set on the mouse (`200..=16000`)
/// - `target_dpi`: desired effective sensor DPI (`200..=16000`)
///
/// Returns `(effective_scale_multiplier, q16_16_fixed_point)`.
pub fn compute_effective_tracking_q16(
    tracking_slider: u8,
    base_hardware_dpi: u32,
    target_dpi: u32,
) -> (f64, i64) {
    let base = base_hardware_dpi.clamp(200, 16000) as f64;
    let target = target_dpi.clamp(200, 16000) as f64;
    let dpi_ratio = target / base;

    let base_q16 = crate::macos::settings::slider_to_tracking_q16(tracking_slider);
    let base_scale = ((base_q16 as f64) / 65536.0).max(0.125);
    let effective_scale = (base_scale * dpi_ratio).clamp(0.0625, 6.0);
    let q16 = (effective_scale * 65536.0).round() as i64;
    (effective_scale, q16)
}

/// Advances to the next DPI stage in `stages` after `current_dpi`, wrapping back to stage 0.
/// Returns `(new_stage_index, new_dpi)`.
pub fn next_dpi_stage(stages: &[u32], current_dpi: u32) -> (usize, u32) {
    if stages.is_empty() {
        return (0, current_dpi.clamp(200, 16000));
    }
    if let Some(pos) = stages.iter().position(|&d| d == current_dpi) {
        let next_idx = (pos + 1) % stages.len();
        return (next_idx, stages[next_idx]);
    }
    // If user is on a custom DPI between stages, step up to the first stage strictly higher,
    // or wrap to the lowest stage if already above the max.
    if let Some((idx, &val)) = stages.iter().enumerate().find(|(_, &d)| d > current_dpi) {
        (idx, val)
    } else {
        (0, stages[0])
    }
}

/// Parses a preset string like `"1600 DPI"` or `"1600"` into a numeric DPI value.
pub fn parse_dpi_label(label: &str) -> Option<u32> {
    let digits: String = label.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().map(|v| v.clamp(200, 16000))
}

/// Parses a polling rate label like `"1000 Hz"` or `"500"` into Hz.
pub fn parse_polling_hz(label: &str) -> Option<u32> {
    let digits: String = label.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok().map(|v| v.clamp(125, 8000))
}

/// Clamps a requested polling rate so software pacing never claims to exceed the hardware USB ceiling.
pub fn clamp_polling_to_ceiling(requested_hz: u32, hardware_ceiling_hz: u32) -> u32 {
    let ceiling = hardware_ceiling_hz.clamp(125, 8000);
    requested_hz.clamp(125, ceiling)
}

/// Returns the list of valid standard polling rates supported up to `hardware_ceiling_hz`.
pub fn available_polling_rates(hardware_ceiling_hz: u32) -> Vec<u32> {
    let ceiling = hardware_ceiling_hz.clamp(125, 8000);
    STANDARD_POLLING_RATES_HZ
        .iter()
        .copied()
        .filter(|&hz| hz <= ceiling)
        .collect()
}

/// Result of feeding a pointer motion report into `PollingRatePacer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacerDecision {
    /// Pass event immediately (pacing inactive or interval elapsed) with total accumulated deltas.
    Emit { dx: i64, dy: i64 },
    /// Coalesce this intermediate motion report; its deltas are buffered for the next emit.
    Coalesce,
}

/// Deterministic software polling-rate pacer that caps motion report frequency cleanly
/// without dropping pointer travel distance.
#[derive(Debug, Clone)]
pub struct PollingRatePacer {
    target_hz: u32,
    hardware_ceiling_hz: u32,
    last_emit_ns: Option<u64>,
    pending_dx: i64,
    pending_dy: i64,
}

impl PollingRatePacer {
    pub fn new(target_hz: u32, hardware_ceiling_hz: u32) -> Self {
        Self {
            target_hz: clamp_polling_to_ceiling(target_hz, hardware_ceiling_hz),
            hardware_ceiling_hz: hardware_ceiling_hz.clamp(125, 8000),
            last_emit_ns: None,
            pending_dx: 0,
            pending_dy: 0,
        }
    }

    pub fn configure(&mut self, target_hz: u32, hardware_ceiling_hz: u32) {
        self.hardware_ceiling_hz = hardware_ceiling_hz.clamp(125, 8000);
        self.target_hz = clamp_polling_to_ceiling(target_hz, self.hardware_ceiling_hz);
        if self.target_hz >= self.hardware_ceiling_hz {
            self.pending_dx = 0;
            self.pending_dy = 0;
            self.last_emit_ns = None;
        }
    }

    /// True when software pacing is actively stepping down below the hardware USB ceiling.
    pub fn is_pacing_active(&self) -> bool {
        self.target_hz < self.hardware_ceiling_hz
    }

    pub fn min_interval_ns(&self) -> u64 {
        1_000_000_000u64 / (self.target_hz.max(125) as u64)
    }

    /// Processes an incoming motion event timestamp (nanoseconds) and raw `(dx, dy)` delta.
    pub fn on_motion(&mut self, timestamp_ns: u64, dx: i64, dy: i64) -> PacerDecision {
        if !self.is_pacing_active() {
            return PacerDecision::Emit { dx, dy };
        }

        let min_interval = self.min_interval_ns();
        match self.last_emit_ns {
            None => {
                self.last_emit_ns = Some(timestamp_ns);
                let out_dx = self.pending_dx.saturating_add(dx);
                let out_dy = self.pending_dy.saturating_add(dy);
                self.pending_dx = 0;
                self.pending_dy = 0;
                PacerDecision::Emit {
                    dx: out_dx,
                    dy: out_dy,
                }
            }
            Some(prev) if timestamp_ns.saturating_sub(prev) >= min_interval => {
                self.last_emit_ns = Some(timestamp_ns);
                let out_dx = self.pending_dx.saturating_add(dx);
                let out_dy = self.pending_dy.saturating_add(dy);
                self.pending_dx = 0;
                self.pending_dy = 0;
                PacerDecision::Emit {
                    dx: out_dx,
                    dy: out_dy,
                }
            }
            Some(_) => {
                self.pending_dx = self.pending_dx.saturating_add(dx);
                self.pending_dy = self.pending_dy.saturating_add(dy);
                PacerDecision::Coalesce
            }
        }
    }
}
