use super::*;
use crate::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba};
use cairn_components::comp_post_process::{PostProcessVolumeComponent, ToneCurve};
use cairn_scene::Scene;

#[test]
fn shader_validates() {
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
}

#[test]
fn neutral_settings_plan_no_work_and_cuts_drop_motion() {
    let mut camera = FlyCamera::default();
    let neutral = PostProcessSettings::default();
    assert!(!Frame::plan(&neutral, &camera, [640, 360], Some(Mat4::IDENTITY)).active());
    let blur = PostProcessSettings {
        motion_blur: 1.0,
        ..neutral
    };
    let mut history = ViewHistory::default();
    assert!(history.advance(&camera, 1.0).is_none());
    // A still camera needs no pass either.
    let same = history.advance(&camera, 1.0);
    assert!(!Frame::plan(&blur, &camera, [64, 64], same).active());
    camera.yaw += 0.05;
    let moved = history.advance(&camera, 1.0);
    assert!(Frame::plan(&blur, &camera, [64, 64], moved).active());
    camera.position.x += 50.0;
    assert!(history.advance(&camera, 1.0).is_none());
}

/// Every volume field must change real pixels, and a neutral volume must change none.
#[test]
#[ignore = "requires a wgpu adapter"]
fn every_volume_effect_reaches_the_screen_gpu() -> anyhow::Result<()> {
    const W: u32 = 192;
    const H: u32 = 108;
    let gpu = GpuContext::new_headless(W, H)?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = OffscreenTarget::new(&gpu.device, W, H, format);
    let neutral = PostProcessSettings {
        bloom_intensity: 0.0,
        ..Default::default()
    };
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let mut camera = FlyCamera {
        position: Vec3::new(0.0, 1.5, 0.0),
        yaw: 0.0,
        pitch: 0.0,
        ..Default::default()
    };
    // A floor and a wall in contact with the boxes, for ambient occlusion.
    for (at, scale) in [
        (Vec3::new(10.0, -0.25, 0.0), Vec3::new(24.0, 0.5, 8.0)),
        (Vec3::new(6.0, 1.5, -3.0), Vec3::new(12.0, 3.0, 0.3)),
    ] {
        let id = scene.add_cube("Room", at);
        let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        e.scale = scale;
    }
    for i in 0..12 {
        let side = (i % 4) as f32 * 1.6 - 2.4;
        let at = Vec3::new(3.0 + i as f32 * 1.5, 0.5 + (i % 3) as f32, side);
        let id = scene.add_cube("Box", at);
        let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        e.color = [[0.9, 0.2, 0.1], [0.1, 0.8, 0.3], [0.9, 0.9, 1.0]][i % 3];
    }
    let volume = scene.add_empty("Volume", None);
    let mut r = SceneRenderer::new(&gpu.device, format);
    r.configure_adapter(&gpu.adapter);
    r.set_show_grid(false);
    r.set_temporal_aa(false);
    let mut render = |settings: Option<PostProcessSettings>, camera: &FlyCamera, frames: u32| {
        let e = scene.entities.iter_mut().find(|e| e.id == volume).unwrap();
        e.post_process_volume = settings.map(|s| PostProcessVolumeComponent::new_global(0, s));
        for _ in 0..frames {
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            r.render_to_view_with_mode(
                &gpu.device,
                &gpu.queue,
                &mut cmd,
                &target.view,
                &target.depth.view,
                W,
                H,
                camera,
                &scene,
                ShadingMode::Shaded,
            );
            gpu.queue.submit([cmd.finish()]);
        }
        readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, W, H)
    };
    let changed = |a: &[u8], b: &[u8]| {
        let pixels = a.chunks(4).zip(b.chunks(4));
        pixels
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
            .count()
    };
    let base = render(None, &camera, 3);
    assert_eq!(changed(&base, &render(Some(neutral), &camera, 1)), 0);

    type Edit = fn(&mut PostProcessSettings);
    let effects: [(&str, Edit); 19] = [
        ("exposure", |s| s.exposure = 1.0),
        ("bloom", |s| {
            (s.bloom_intensity, s.bloom_threshold) = (0.8, 0.1)
        }),
        ("vignette", |s| s.vignette_intensity = 0.8),
        ("ambient occlusion", |s| s.ao_blend = 0.0),
        ("ACES", |s| s.tone_curve = ToneCurve::Aces),
        ("Reinhard", |s| s.tone_curve = ToneCurve::Reinhard),
        ("AgX", |s| s.tone_curve = ToneCurve::AgX),
        ("Neutral", |s| s.tone_curve = ToneCurve::Neutral),
        ("temperature", |s| s.temperature = 0.8),
        ("tint", |s| s.tint = 0.8),
        ("saturation", |s| s.saturation = 0.0),
        ("contrast", |s| s.contrast = 1.6),
        ("hue", |s| s.hue_shift = 90.0),
        ("color filter", |s| s.color_filter = [1.0, 0.5, 0.5]),
        ("lift, gamma, gain", |s| {
            (s.lift, s.gamma, s.gain) = (0.1, 1.3, 0.9)
        }),
        ("sharpen", |s| s.sharpen = 1.0),
        ("grain", |s| s.film_grain = 1.0),
        ("lens geometry", |s| {
            (s.lens_distortion, s.chromatic_aberration) = (0.6, 1.0);
        }),
        ("depth of field", |s| {
            (s.dof_strength, s.focus_distance, s.focus_range) = (1.0, 3.0, 0.5);
        }),
    ];
    for (name, edit) in effects {
        let mut settings = neutral;
        edit(&mut settings);
        let count = changed(&base, &render(Some(settings), &camera, 1));
        println!("{name}: {count} pixels");
        assert!(count > 20, "{name} changed {count} pixels");
    }
    // Saturation zero really is gray.
    let gray = PostProcessSettings {
        saturation: 0.0,
        ..neutral
    };
    let gray = render(Some(gray), &camera, 1);
    assert!(
        gray.chunks(4)
            .all(|p| p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2)
    );
    // Disabling volumes restores the exact image; so does removing the effect.
    assert_eq!(changed(&base, &render(Some(neutral), &camera, 1)), 0);

    // Motion blur follows camera movement and stops with it.
    let blur = PostProcessSettings {
        motion_blur: 1.0,
        ..neutral
    };
    render(Some(neutral), &camera, 1);
    camera.yaw += 0.06;
    let moving = render(Some(blur), &camera, 1);
    let still = render(Some(blur), &camera, 1);
    let sharp = render(Some(neutral), &camera, 1);
    assert!(changed(&moving, &sharp) > 200);
    assert_eq!(changed(&still, &sharp), 0);
    Ok(())
}
