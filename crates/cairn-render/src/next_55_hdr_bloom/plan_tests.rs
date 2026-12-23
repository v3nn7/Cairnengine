use super::*;

#[test]
fn invalid_settings_fail_closed() {
    let bad = Settings {
        threshold: f32::NAN,
        knee: f32::INFINITY,
        intensity: f32::NAN,
        scatter: f32::NEG_INFINITY,
        max_signal: -0.5,
    };
    assert_eq!(bad.sanitized().uniform(), [[1.0, 0.0, 0.0, 0.0], [0.0; 4]]);
    assert_eq!(
        Plan::new([10, 10], 128, bad, Budget::default()),
        Err(Skip::Disabled)
    );
    let clamped = Settings {
        threshold: 0.25,
        knee: 12.0,
        intensity: 3.0,
        scatter: -1.0,
        max_signal: 1e8,
    }
    .sanitized();
    assert_eq!(
        clamped.uniform(),
        [[0.25, 0.25, 1.0, 0.0], [65_504.0, 0.0, 0.0, 0.0]]
    );
    assert_eq!(
        Plan::new([256, 256], 1024, clamped, Budget::default())
            .unwrap()
            .levels,
        1
    );
}

fn plan_for(size: [u32; 2], budget: Budget) -> Result<Plan, Skip> {
    Plan::new(size, 8192, Settings::default(), budget)
}

#[test]
fn odd_and_thin_pyramids_stop_at_one_texel() {
    let budget = Budget::default();
    let plan = plan_for([7, 5], budget).unwrap();
    assert_eq!(plan.levels, 3);
    assert_eq!(plan.texture_bytes, 8 * (35 + 12 + 4 + 1));
    assert_eq!(plan.passes(), 6);
    for size in [[1, 9], [9, 1]] {
        let thin = plan_for(size, budget).unwrap();
        assert_eq!(thin.texture_bytes, 8 * (9 + 5 + 3 + 2 + 1));
        assert_eq!(thin.levels, 4);
    }
    for size in [[0, 2], [1, 0], [1, 1]] {
        assert_eq!(plan_for(size, budget), Err(Skip::EmptyOrSinglePixel));
    }
}

#[test]
fn budget_degrades_at_exact_boundaries() {
    let mut budget = Budget {
        max_texture_bytes: (16 + 4) * 8,
        ..Default::default()
    };
    assert_eq!(plan_for([4, 4], budget).unwrap().levels, 1);
    budget.max_texture_bytes -= 1;
    assert_eq!(plan_for([4, 4], budget), Err(Skip::Budget));
    let mut budget = Budget {
        max_levels: u8::MAX,
        max_passes: 5,
        max_texture_bytes: u64::MAX,
    };
    assert_eq!(plan_for([1024, 1024], budget).unwrap().passes(), 4);
    budget.max_passes = 1;
    assert_eq!(plan_for([1024, 1024], budget), Err(Skip::Budget));
    budget.max_passes = u8::MAX;
    assert_eq!(plan_for([1024, 1024], budget).unwrap().levels, MAX_LEVELS);
    assert_eq!(plan_for([8193, 1], budget), Err(Skip::DeviceLimits));
    assert_eq!(
        Plan::new([u32::MAX; 2], u32::MAX, Settings::default(), budget),
        Err(Skip::Budget)
    );
    budget.max_levels = 0;
    assert_eq!(plan_for([4, 4], budget), Err(Skip::Disabled));
}

#[test]
fn typical_viewports() {
    for size in [[1920, 1080], [3840, 2160]] {
        let p = plan_for(size, Budget::default()).unwrap();
        assert_eq!(p.levels, 6);
        eprintln!(
            "{size:?}: {} draws + one copy, {} bytes",
            p.passes(),
            p.texture_bytes
        );
    }
    assert_eq!(plan_for([7680, 4320], Budget::default()), Err(Skip::Budget));
}
