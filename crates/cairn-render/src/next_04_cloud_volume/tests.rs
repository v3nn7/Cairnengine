use super::*;
use std::mem::{align_of, offset_of, size_of};

#[test]
fn validate_shaders_and_uniform_layout() {
    crate::validate_wgsl_source(NOISE_WGSL, "noise.wgsl").unwrap();
    crate::validate_wgsl_source(CLOUD_WGSL, "cloud.wgsl").unwrap();
    let module = naga::front::wgsl::parse_str(CLOUD_WGSL).unwrap();
    let (_, ty) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("CloudFrame"))
        .unwrap();
    let naga::TypeInner::Struct { members, span } = &ty.inner else {
        panic!("CloudFrame must be a struct")
    };
    assert_eq!(*span as usize, size_of::<CloudFrame>());
    assert_eq!(align_of::<CloudFrame>(), 16);
    assert_eq!(
        members
            .iter()
            .map(|m| m.offset as usize)
            .collect::<Vec<_>>(),
        [
            offset_of!(CloudFrame, layer),
            offset_of!(CloudFrame, shape),
            offset_of!(CloudFrame, weather),
            offset_of!(CloudFrame, march),
            offset_of!(CloudFrame, profile),
            offset_of!(CloudFrame, landscape),
        ]
    );
}

#[test]
fn no_work_for_disabled_empty_or_invalid_layers() {
    let p = CloudLayerParams::default();
    assert!(CloudFrame::new(&p, CloudQuality::Off, 0.0).is_none());
    for empty in [
        CloudLayerParams {
            coverage: 0.0,
            ..p.clone()
        },
        CloudLayerParams {
            extinction_coeff: f32::NAN,
            ..p.clone()
        },
        CloudLayerParams {
            top_altitude: p.base_altitude,
            ..p.clone()
        },
        CloudLayerParams {
            density_multiplier: -1.0,
            ..p.clone()
        },
        CloudLayerParams {
            planet_radius: f32::MAX,
            ..p.clone()
        },
        CloudLayerParams {
            density_multiplier: f32::MAX,
            extinction_coeff: f32::MAX,
            ..p
        },
    ] {
        assert!(CloudFrame::new(&empty, CloudQuality::High, 1.0).is_none());
    }
}

#[test]
fn presets_share_cpu_altitude_profiles_and_optics() {
    for p in [
        CloudLayerParams::scattered_cumulus(),
        CloudLayerParams::overcast(),
        CloudLayerParams::storm_deck(),
        CloudLayerParams::high_cirrus(),
    ] {
        let frame = CloudFrame::new(&p, CloudQuality::High, 0.0).unwrap();
        assert_eq!(frame.layer[3], p.density_multiplier * p.extinction_coeff);
        for i in 0..=1000 {
            let h = i as f32 / 1000.0;
            let idx = i / 10;
            let w = (i % 10) as f32 / 10.0;
            let a = frame.profile[idx / 4][idx % 4];
            let b = frame.profile[(idx + 1) / 4][(idx + 1) % 4];
            let cpu = p.cloud_type.altitude_profile(h);
            assert!((a + w * (b - a) - cpu).abs() < 1e-5);
            if cpu > 0.0 {
                let altitude = p.base_altitude + h * p.thickness();
                assert!((frame.march[0]..=frame.march[1]).contains(&altitude));
            }
        }
    }
}

#[test]
fn quality_changes_only_the_two_step_limits() {
    let layer = CloudLayerParams::default();
    let mut prev = CloudFrame::new(&layer, CloudQuality::Low, 0.0).unwrap();
    for q in [
        CloudQuality::Medium,
        CloudQuality::High,
        CloudQuality::Ultra,
    ] {
        let next = CloudFrame::new(&layer, q, 0.0).unwrap();
        assert!(next.march[2] > prev.march[2] && next.march[3] > prev.march[3]);
        prev.march[2..].copy_from_slice(&next.march[2..]);
        assert_eq!(bytemuck::bytes_of(&prev), bytemuck::bytes_of(&next));
    }
}

#[test]
fn woodland_preserves_cloud_shape_in_the_lower_cost_reflection() {
    use cairn_scene::ForestSettings;
    let mut f = ForestSettings::default();
    let frame = |settings| CloudFrame::woodland(CloudQuality::Medium, 15., settings);
    assert!(CloudFrame::woodland(CloudQuality::Off, 15., f).is_none());
    let dry = frame(f).unwrap();
    f.rain = 0.8;
    let wet = frame(f).unwrap();
    assert!(wet.shape[0] > dry.shape[0]);
    assert_eq!(dry.landscape, [1., 0., 0., 0.]);
    f.cloud_cover = Some(0.);
    assert!(frame(f).is_none());
    f.cloud_cover = Some(0.6);
    f.wind = 0.;
    let fixed = frame(f).unwrap();
    assert_eq!(fixed.shape[0], 0.6);
    assert_eq!(&fixed.weather[..2], &[0., 0.]);
    for quality in [
        CloudQuality::Low,
        CloudQuality::Medium,
        CloudQuality::High,
        CloudQuality::Ultra,
    ] {
        let main = CloudFrame::woodland(quality, 2., f).unwrap();
        let mut reflected = main.for_water();
        assert!(reflected.march[2] < main.march[2]);
        assert!(reflected.march[3] <= main.march[3]);
        assert_eq!(reflected.march[2].fract(), 0.);
        reflected.march = main.march;
        assert_eq!(bytemuck::bytes_of(&main), bytemuck::bytes_of(&reflected));
    }
}

#[test]
fn reduced_clouds_require_all_visible_geometry_below_the_layer() {
    use cairn_scene::FlyCamera;
    let cam = FlyCamera::default();
    let f = CloudFrame::woodland(CloudQuality::Medium, 0., Default::default()).unwrap();
    assert!(f.distant(&cam, 1.78));
    for miss in [
        FlyCamera {
            far: 1400.,
            ..cam.clone()
        },
        FlyCamera {
            position: glam::Vec3::Y * 800.,
            ..cam.clone()
        },
        FlyCamera {
            position: glam::Vec3::X * 100_000.,
            ..cam.clone()
        },
        FlyCamera {
            is_2d: true,
            ..cam.clone()
        },
    ] {
        assert!(!f.distant(&miss, 1.78));
    }
    assert!(!f.distant(&cam, 6.0));
    let high = CloudFrame::woodland(CloudQuality::High, 0., Default::default()).unwrap();
    assert!(!high.distant(&cam, 1.78));
    assert!(
        !CloudFrame::new(&CloudLayerParams::default(), CloudQuality::Medium, 0.)
            .unwrap()
            .distant(&cam, 1.78)
    );
}

#[test]
fn wind_is_periodic_at_large_or_negative_times() {
    let p = CloudLayerParams {
        wind_velocity: glam::Vec2::new(10.0, -20.0),
        ..Default::default()
    };
    let at = |t| {
        CloudFrame::new(&p, CloudQuality::Medium, t)
            .unwrap()
            .weather
    };
    assert_eq!(at(0.0), at(f64::NAN));
    assert_eq!(at(250.0), at(-9750.0));
    assert_eq!(at(250.0), at(1_000_000_250.0));
    assert_eq!(&at(250.0)[..2], &[0.25, 9.5]);
}
