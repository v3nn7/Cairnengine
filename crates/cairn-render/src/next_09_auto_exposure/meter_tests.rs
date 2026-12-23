use super::*;

fn gray(y: f32) -> [f32; 4] {
    [y, y, y, 1.0]
}

fn gray_histogram(y: f32) -> Histogram {
    Histogram::from_rgba(&[gray(y)])
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.000_02, "{a} vs {b}");
}

#[test]
fn rec709_quantization_and_hdr_range() {
    let hist = Histogram::from_rgba(&[
        gray(1.0),
        gray(0.5),
        gray(65504.0),
        gray(1.0 / 16_777_216.0),
        [1.0, -2.0, 0.0, f32::NAN],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 1.0],
        [f32::INFINITY, 1.0, 0.0, 1.0],
        [1.0, f32::NAN, 0.0, 1.0],
        gray(-1.0),
        gray(0.0),
    ]);
    assert_eq!(hist.bins.iter().sum::<u32>(), 7);
    for index in [128, 120, 255, 0, 110, 124, 98] {
        assert_eq!(hist.bins[index], 1, "bin {index}");
    }
}

#[test]
fn fractional_trim_and_single_sample() {
    let settings = Settings {
        low_percentile: 0.125,
        high_percentile: 0.625,
        middle_gray: 1.0,
        ..Default::default()
    };
    // Keep 1.5 samples at -2 EV and 0.5 at +2 EV.
    let mixed = Histogram::from_rgba(&[gray(0.25), gray(0.25), gray(4.0), gray(4.0)]);
    near(mixed.mean_log2(settings).unwrap(), -1.0);
    near(gray_histogram(0.5).mean_log2(settings).unwrap(), -1.0);
    near(
        ExposureHistory::default().update(&mixed, settings, 0.0),
        1.0,
    );
}

#[test]
fn tiny_extremes_do_not_move_the_meter() {
    let mut pixels = [gray(0.125); 100];
    pixels[0] = gray(1e-6);
    pixels[1] = gray(65504.0);
    let hist = Histogram::from_rgba(&pixels);
    near(hist.mean_log2(Settings::default()).unwrap(), -3.0);
}

#[test]
fn first_valid_frame_snaps_empty_frames_hold_and_limits_apply() {
    let mut state = ExposureHistory::default();
    let s = Settings::default();
    let empty = Histogram::from_rgba(&[gray(0.0), gray(f32::NAN)]);
    near(state.update(&empty, s, 1.0), 0.0);
    near(state.update(&gray_histogram(1e-6), s, 0.0), 6.0);
    near(state.update(&empty, s, 100.0), 6.0);
    let narrow = Settings { max_ev: 1.0, ..s };
    near(state.update(&empty, narrow, 0.0), 1.0);
    near(state.update(&gray_histogram(65504.0), s, f32::MAX), -6.0);
    near(
        ExposureHistory::default().update(&gray_histogram(1.0), s, 0.0),
        0.18_f32.log2(),
    );
}

#[test]
fn one_half_life_closes_half_the_gap_in_each_direction() {
    let mut state = ExposureHistory::default();
    let s = Settings {
        middle_gray: 1.0,
        ..Default::default()
    };
    near(state.update(&gray_histogram(1.0), s, 0.0), 0.0);
    near(
        state.update(&gray_histogram(0.0625), s, s.brighten_half_life),
        2.0,
    );
    near(
        state.update(&gray_histogram(4.0), s, s.darken_half_life),
        0.0,
    );
}

#[test]
fn equal_elapsed_time_at_different_frame_rates_and_irregular_steps() {
    let s = Settings {
        middle_gray: 1.0,
        brighten_half_life: 0.5,
        ..Default::default()
    };
    let target = gray_histogram(0.0625);
    let simulate = |steps: &[f32]| {
        let mut state = ExposureHistory::default();
        let mut value = state.update(&gray_histogram(1.0), s, 0.0);
        for &dt in steps {
            let next = state.update(&target, s, dt);
            assert!(next >= value && next <= 4.0);
            value = next;
        }
        near(value, 3.0);
    };
    for fps in [1, 24, 30, 60, 120, 144, 240] {
        simulate(&vec![1.0 / fps as f32; fps]);
    }
    simulate(&[0.007, 0.08, 0.013, 0.3, 0.6]);
}

#[test]
fn invalid_settings_and_paused_time_are_safe() {
    let invalid = Settings {
        low_percentile: 0.99,
        high_percentile: 0.01,
        middle_gray: f32::NAN,
        min_ev: f32::NEG_INFINITY,
        max_ev: f32::INFINITY,
        brighten_half_life: -1.0,
        darken_half_life: f32::NAN,
    };
    assert_eq!(invalid.sanitized(), Settings::default());
    let mut state = ExposureHistory::default();
    let s = Settings {
        middle_gray: 1.0,
        brighten_half_life: 0.0,
        ..Default::default()
    };
    near(state.update(&gray_histogram(1.0), s, 0.0), 0.0);
    for dt in [0.0, -0.1, f32::NAN, f32::INFINITY] {
        near(state.update(&gray_histogram(0.25), s, dt), 0.0);
    }
    near(state.update(&gray_histogram(0.25), s, 0.01), 2.0);
    assert!(Settings::default().weights(1e-9)[0] > 0.0);
}
