use super::*;
use crate::ssr::SsrQuality;

#[test]
fn shaders_and_uniform_layout() {
    crate::validate_wgsl_source(SHADER, "SSR resolve").unwrap();
    crate::validate_wgsl_source(FORWARD_WGSL, "SSR surface").unwrap();
    assert_eq!(size_of::<Params>(), 64);
    for tier in [
        SsrQuality::Low,
        SsrQuality::Medium,
        SsrQuality::High,
        SsrQuality::Ultra,
    ] {
        let s = tier.preset();
        let p = Params::new(&s).unwrap();
        assert_eq!(
            p.march,
            [s.max_distance, s.stride, s.stride_growth, s.depth_bias]
        );
        assert_eq!(
            p.fade,
            [
                s.thickness,
                s.edge_fade_margin,
                s.roughness_fade_start,
                s.max_roughness
            ]
        );
        assert_eq!(
            (p.steps, p.bisections, p.jitter),
            (s.max_steps, s.binary_search_steps, s.jitter)
        );
    }
}

#[test]
fn bypass_and_work_limits() {
    let s = SsrSettings::default();
    for no_trace in [
        SsrSettings {
            enabled: false,
            ..s
        },
        SsrSettings {
            thickness: f32::NAN,
            ..s
        },
        SsrSettings {
            intensity: 0.0,
            ..s
        },
        SsrSettings { max_steps: 0, ..s },
        SsrSettings {
            depth_bias: s.max_distance,
            ..s
        },
    ] {
        assert!(Params::new(&no_trace).is_none());
    }
    let capped = Params::new(&SsrSettings {
        max_steps: u32::MAX,
        binary_search_steps: u32::MAX,
        ..s
    })
    .unwrap();
    assert_eq!((capped.steps, capped.bisections), (128, 10));
    assert!(
        color_targets(true)[1..]
            .iter()
            .all(|t| t.as_ref().unwrap().write_mask.is_empty())
    );
}

#[path = "gpu_test.rs"]
mod gpu;
