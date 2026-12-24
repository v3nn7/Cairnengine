//! Opt-in GPU proof through the actual editor viewport render path.
use super::{Quality, Settings};
use crate::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;
#[test]
#[ignore = "requires a wgpu adapter"]
fn lens_flare_depth_and_hdr_gpu() -> anyhow::Result<()> {
    const W: u32 = 160;
    const H: u32 = 96;
    let gpu = GpuContext::new_headless(W, H)?;
    let target = OffscreenTarget::new(&gpu.device, W, H, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut r = SceneRenderer::new_headless(&gpu.device);
    r.set_show_grid(false);
    r.set_temporal_aa(false);
    let cam = FlyCamera {
        position: Vec3::new(0.0, 12.0, 3.0),
        pitch: 0.3,
        ..Default::default()
    };
    let to_sun = (cam.forward() + cam.right() * 0.28 + cam.up() * 0.10).normalize();
    let mut clear = Scene::default_demo();
    clear.entities.clear();
    clear.sun_direction = -to_sun;
    clear.sun_color = [1.0, 0.96, 0.88];
    let mut occluded = clear.clone();
    occluded.add_cube("Lens test occluder", cam.position + to_sun * 3.0);
    let mut render = |s: &Scene,
                      settings: Option<Settings>,
                      mode: ShadingMode,
                      name: &str|
     -> anyhow::Result<Vec<u8>> {
        r.set_lens_flare(settings);
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        r.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut cmd,
            &target.view,
            &target.depth.view,
            W,
            H,
            &cam,
            s,
            mode,
        );
        gpu.queue.submit([cmd.finish()]);
        let bytes = readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, W, H);
        if let Some(dir) = std::env::var_os("CAIRN_LENS_CAPTURE_DIR") {
            std::fs::create_dir_all(&dir)?;
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &bytes,
                W,
                H,
                image::ColorType::Rgba8,
            )?;
        }
        Ok(bytes)
    };
    let high = Some(Settings {
        intensity: 1.0,
        quality: Quality::High,
    });
    let low = Some(Settings {
        intensity: 1.0,
        quality: Quality::Low,
    });
    let base = render(&clear, None, ShadingMode::Shaded, "lens-before")?;
    let active = render(&clear, high, ShadingMode::Shaded, "lens-after")?;
    let visible_pixels = active
        .as_chunks::<4>()
        .0
        .iter()
        .zip(base.as_chunks::<4>().0.iter())
        .filter(|(a, b)| {
            u16::from(a[0]) > u16::from(b[0]) + 1
                || u16::from(a[1]) > u16::from(b[1]) + 1
                || u16::from(a[2]) > u16::from(b[2]) + 1
        })
        .count();
    println!("flare visible changed pixels: {visible_pixels}");
    assert!(
        visible_pixels > 30,
        "clear sun should produce a visible optical response"
    );
    assert!(
        active
            .as_chunks::<4>()
            .0
            .iter()
            .zip(base.as_chunks::<4>().0.iter())
            .all(|(a, b)| a[3] == b[3]),
        "alpha must be preserved"
    );
    let low_active = render(&clear, low, ShadingMode::Shaded, "lens-low")?;
    assert_ne!(base, low_active, "low quality also works");
    let blocked_base = render(&occluded, None, ShadingMode::Shaded, "lens-blocked-before")?;
    let blocked_active = render(&occluded, high, ShadingMode::Shaded, "lens-blocked-after")?;
    assert_eq!(
        blocked_base, blocked_active,
        "opaque source occlusion must remove flare"
    );
    let debug_base = render(&clear, None, ShadingMode::Normals, "lens-debug-before")?;
    let debug_active = render(&clear, high, ShadingMode::Normals, "lens-debug-after")?;
    assert_eq!(
        debug_base, debug_active,
        "diagnostics must bypass lens flare"
    );
    Ok(())
}
