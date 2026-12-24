//! Opt-in GPU proof using exactly the editor's viewport target and forward pipeline.
//! Optionally set CAIRN_DEBUGGER_CAPTURE_DIR to retain the actual readbacks as PNGs.
use crate::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;

#[test]
#[ignore = "requires a wgpu adapter"]
fn debugger_surface_pixels() -> anyhow::Result<()> {
    const W: u32 = 96;
    const H: u32 = 64;
    let gpu = GpuContext::new_headless(W, H)?;
    let target = OffscreenTarget::new(&gpu.device, W, H, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut renderer = SceneRenderer::new_headless(&gpu.device);
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    scene.add_cube("Diagnostic cube", Vec3::new(0.0, 1.0, 0.0));
    scene.entities[0].color = [0.85, 0.12, 0.07];
    scene.sun_direction = Vec3::new(-0.6, -0.6, -0.3).normalize();
    let mut cam = FlyCamera {
        position: Vec3::new(0.0, 1.0, 3.0),
        pitch: 0.0,
        ..Default::default()
    };
    let mut sample = |mode: ShadingMode,
                      camera: &FlyCamera,
                      scene: &Scene,
                      name: &str|
     -> anyhow::Result<[u8; 3]> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            W,
            H,
            camera,
            scene,
            mode,
        );
        gpu.queue.submit([encoder.finish()]);
        let bytes = readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, W, H);
        assert_eq!(bytes.len(), (W * H * 4) as usize);
        assert_eq!(
            &bytes[..3],
            &[0; 3],
            "sky must not pollute the diagnostic background"
        );
        if let Some(dir) = std::env::var_os("CAIRN_DEBUGGER_CAPTURE_DIR") {
            std::fs::create_dir_all(&dir)?;
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &bytes,
                W,
                H,
                image::ColorType::Rgba8,
            )?;
        }
        let i = ((H / 2 * W + W / 2) * 4) as usize;
        let px = [bytes[i], bytes[i + 1], bytes[i + 2]];
        println!("{name}: {px:?}");
        Ok(px)
    };
    let normal = sample(ShadingMode::Normals, &cam, &scene, "world-normals")?;
    assert!(
        normal[2] > 240 && normal[0].abs_diff(normal[1]) < 8,
        "front face +Z"
    );
    let depth = sample(ShadingMode::ViewDepth, &cam, &scene, "eye-depth")?;
    // The front face is 2.5 units away: visualization 2.5/(2.5+10) = 0.2,
    // quantized to approximately 124 by the final sRGB store.
    assert!(
        (120..=128).contains(&depth[0]) && depth[0] == depth[2],
        "{depth:?}"
    );
    let indirect = sample(
        ShadingMode::IndirectDiffuse,
        &cam,
        &scene,
        "diffuse-indirect",
    )?;
    assert!(
        indirect[0] > indirect[2],
        "red surface should tint its diffuse indirect"
    );
    let shadow = sample(ShadingMode::SunVisibility, &cam, &scene, "sun-visibility")?;
    assert!(shadow[0] > 235 && shadow[0] == shadow[1] && shadow[1] == shadow[2]);
    // Along the surface-to-sun ray, but off the camera ray: the same
    // foreground pixel must lose sun visibility, not just change albedo.
    let mut blocked = scene.clone();
    blocked.add_cube("Shadow caster", Vec3::new(1.5, 2.5, 1.25));
    let dark = sample(ShadingMode::SunVisibility, &cam, &blocked, "sun-occluded")?;
    assert!(
        u16::from(dark[0]) + 80 < u16::from(shadow[0]),
        "occluder must darken the receiver: {dark:?}"
    );
    cam.is_2d = true;
    cam.position.z = 8.0;
    let far = sample(ShadingMode::ViewDepth, &cam, &scene, "ortho-depth")?;
    assert!(far[0] > depth[0] + 30);
    let read = renderer
        .render_pass_timing()
        .expect("profiler should be initialized");
    assert!(read.timings.last_frame_index.is_some());
    for name in ["Cairn Sun Shadow Pass", "Cairn 3D Scene Pass"] {
        assert!(
            read.timings
                .passes
                .iter()
                .any(|p| p.name == name && p.last_ms.is_finite())
        );
    }
    Ok(())
}
