use macmouse::sensor::{
    DEFAULT_DPI_STAGES, PacerDecision, PollingRatePacer, available_polling_rates,
    clamp_polling_to_ceiling, compute_effective_tracking_q16, next_dpi_stage, parse_dpi_label,
    parse_polling_hz,
};

#[test]
fn effective_dpi_scaling_stays_distinct_from_tracking_speed() {
    // At matching base & target DPI (800 -> 800), effective scale equals pure macOS Tracking speed
    let (scale_1x, q16_1x) = compute_effective_tracking_q16(5, 800, 800);
    assert_eq!(q16_1x, 45056);
    assert!((scale_1x - 0.6875).abs() < 1e-4);

    // Doubling target DPI (800 -> 1600) doubles effective scale without modifying tracking slider
    let (scale_2x, q16_2x) = compute_effective_tracking_q16(5, 800, 1600);
    assert!((scale_2x - scale_1x * 2.0).abs() < 1e-4);
    assert_eq!(q16_2x, 90112);

    // Halving target DPI (800 -> 400) halves effective scale
    let (scale_half, _) = compute_effective_tracking_q16(5, 800, 400);
    assert!((scale_half - scale_1x * 0.5).abs() < 1e-4);
}

#[test]
fn dpi_stage_cycling_wraps_cleanly_including_custom_values() {
    assert_eq!(next_dpi_stage(&DEFAULT_DPI_STAGES, 400), (1, 800));
    assert_eq!(next_dpi_stage(&DEFAULT_DPI_STAGES, 800), (2, 1600));
    assert_eq!(next_dpi_stage(&DEFAULT_DPI_STAGES, 1600), (3, 3200));
    assert_eq!(next_dpi_stage(&DEFAULT_DPI_STAGES, 3200), (0, 400));

    // Custom intermediate DPI steps up to the next defined stage
    assert_eq!(next_dpi_stage(&DEFAULT_DPI_STAGES, 1000), (2, 1600));
    assert_eq!(next_dpi_stage(&DEFAULT_DPI_STAGES, 5000), (0, 400));
}

#[test]
fn polling_rate_pacer_conserves_total_pointer_travel_distance() {
    // Hardware USB ceiling = 1000 Hz (1 ms), target software pacing = 250 Hz (4 ms interval)
    let mut pacer = PollingRatePacer::new(250, 1000);
    assert!(pacer.is_pacing_active());
    assert_eq!(pacer.min_interval_ns(), 4_000_000);

    let mut total_in_x = 0;
    let mut total_in_y = 0;
    let mut total_out_x = 0;
    let mut total_out_y = 0;
    let mut emitted_count = 0;

    // Feed 13 consecutive 1000 Hz (1 ms apart) reports
    for ms in 0..=12u64 {
        let dx = 3;
        let dy = -2;
        total_in_x += dx;
        total_in_y += dy;
        if let PacerDecision::Emit { dx: ox, dy: oy } = pacer.on_motion(ms * 1_000_000, dx, dy) {
            total_out_x += ox;
            total_out_y += oy;
            emitted_count += 1;
        }
    }

    // At 0ms, 4ms, 8ms, 12ms -> exactly 4 emits out of 13 reports, and ZERO delta lost!
    assert_eq!(emitted_count, 4);
    assert_eq!(total_out_x, total_in_x);
    assert_eq!(total_out_y, total_in_y);
}

#[test]
fn polling_rate_at_hardware_ceiling_passes_through_without_coalescing() {
    let mut pacer = PollingRatePacer::new(1000, 1000);
    assert!(!pacer.is_pacing_active());
    assert_eq!(
        pacer.on_motion(1_000_000, 5, -3),
        PacerDecision::Emit { dx: 5, dy: -3 }
    );
    assert_eq!(
        pacer.on_motion(1_500_000, 2, 1),
        PacerDecision::Emit { dx: 2, dy: 1 }
    );
}

#[test]
fn polling_rate_helpers_never_exceed_usb_hardware_ceiling() {
    assert_eq!(clamp_polling_to_ceiling(1000, 500), 500);
    assert_eq!(clamp_polling_to_ceiling(250, 1000), 250);
    assert_eq!(available_polling_rates(500), vec![125, 250, 500]);
    assert_eq!(available_polling_rates(1000), vec![125, 250, 500, 1000]);
    assert_eq!(parse_dpi_label("1600 DPI"), Some(1600));
    assert_eq!(parse_polling_hz("500 Hz"), Some(500));
}
