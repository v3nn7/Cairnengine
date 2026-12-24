//! Same-camera, real forward-renderer capture during an animated sun sweep.
//! Run: cargo run -p cairn-render --example rolling_gi_room -- <new-output.png>
//! The path must not exist. No editor, swapchain, project file, or GPU timing.
use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode};
use cairn_scene::{Entity, FlyCamera, MeshKind, Scene};
use glam::Vec3;
use std::path::PathBuf;

fn room() -> Scene {
    let mut scene = Scene::default();
    scene.entities.clear();
    scene.ambient_color = [0.022; 3];
    scene.sky_color = [0.04, 0.045, 0.052];
    let mut block = |name, pos, size, color| {
        let mut e = Entity::new(scene.entities.len() as u64 + 1, name, pos, MeshKind::Cube);
        e.scale = size;
        e.color = color;
        e.roughness = 0.92;
        e.metallic = 0.;
        scene.entities.push(e);
    };
    block(
        "matte floor",
        Vec3::new(0., -0.15, 0.),
        Vec3::new(6.4, 0.3, 6.4),
        [0.68; 3],
    );
    block(
        "warm red wall",
        Vec3::new(-3.1, 1.8, 0.),
        Vec3::new(0.2, 3.6, 6.4),
        [0.86, 0.035, 0.018],
    );
    block(
        "green wall",
        Vec3::new(3.1, 1.8, 0.),
        Vec3::new(0.2, 3.6, 6.4),
        [0.026, 0.58, 0.085],
    );
    block(
        "back wall",
        Vec3::new(0., 1.8, -3.1),
        Vec3::new(6.4, 3.6, 0.2),
        [0.64; 3],
    );
    block(
        "tall neutral receiver",
        Vec3::new(-1.1, 1.0, -0.7),
        Vec3::new(0.95, 2.0, 1.2),
        [0.74; 3],
    );
    block(
        "short neutral receiver",
        Vec3::new(1.05, 0.53, 0.75),
        Vec3::new(1.45, 1.06, 1.4),
        [0.74; 3],
    );
    let mut marker = Entity::new(
        20,
        "local diffuse field",
        Vec3::new(0., 1.6, 0.),
        MeshKind::Cube,
    );
    marker.scale = Vec3::new(6., 4., 6.);
    marker.tag = "IrradianceVolume".into();
    marker.has_mesh_renderer = false;
    scene.entities.push(marker);
    scene
}

fn main() -> anyhow::Result<()> {
    let output = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or_else(|| anyhow::anyhow!("supply an output PNG path"))?,
    );
    anyhow::ensure!(
        !output.exists(),
        "refusing to overwrite an existing capture"
    );
    let settled = std::env::args().any(|arg| arg == "--settled");
    let fine = std::env::args().any(|arg| arg == "--fine");
    let sky_bounce = std::env::args().any(|arg| arg == "--sky-bounce");
    let sky_only = std::env::args().any(|arg| arg == "--sky-only");
    anyhow::ensure!(
        !(sky_bounce || sky_only) || settled,
        "sky comparison requires --settled"
    );
    anyhow::ensure!(
        !fine || settled,
        "fine capture requires --settled for an equivalent fully updated room"
    );
    let mode = match std::env::args().nth(2).as_deref() {
        None | Some("shaded") => ShadingMode::Shaded,
        Some("gi") => ShadingMode::IndirectDiffuse,
        Some("sun") => ShadingMode::SunVisibility,
        _ => anyhow::bail!("expected shaded, gi or sun"),
    };
    let (w, h) = (640, 400);
    let gpu = GpuContext::new_headless(w, h)?;
    let mut r = SceneRenderer::new_headless(&gpu.device);
    r.configure_adapter(&gpu.adapter);
    r.set_show_grid(false);
    r.set_local_diffuse_strength(1.);
    anyhow::ensure!(
        r.set_local_diffuse_sky_bounce(sky_bounce),
        "local transport unavailable on this adapter"
    );
    anyhow::ensure!(
        r.set_local_diffuse_spacing(if fine { 1.0 } else { 2.0 }),
        "local transport unavailable on this adapter"
    );
    r.set_temporal_aa(false);
    r.set_auto_exposure(false);
    r.set_contact_occlusion(false);
    r.set_reflection_probes(false);
    r.set_cascade_shadows(false);
    r.set_local_light_shadows(false);
    r.set_water_planar_reflection(false);
    r.set_cloud_quality(cairn_render::next_04_cloud_volume::CloudQuality::Off);
    r.set_spatial_aa(0.);
    r.set_screen_reflections(cairn_render::ssr::SsrSettings {
        enabled: false,
        ..Default::default()
    });
    r.set_pose_time(Some(0.));
    r.set_water_time(Some(0.));
    let camera = FlyCamera {
        position: Vec3::new(0., 2.5, 7.7),
        pitch: -0.14,
        fov_y_radians: 39_f32.to_radians(),
        ..Default::default()
    };
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    // Resolution does not affect world-space probes. Keep all intermediate
    // views tiny, but render and read back the final frame at delivery size.
    let warmup = OffscreenTarget::new(&gpu.device, 64, 40, format);
    let full = OffscreenTarget::new(&gpu.device, w, h, format);
    let mut scene = room();
    if settled {
        // Full bake only when explicitly requested, so a density comparison
        // does not confound the number of already-updated records.
        scene.sun_direction = -Vec3::new(0.72, 1., 0.31).normalize();
        scene.sun_color = [3.3; 3];
        if sky_only {
            // Isolate reflected diffuse environment illumination. Both sides
            // of the comparison have identical direct sky/exposure/materials.
            scene.sun_color = [0.; 3];
            scene.ambient_color = [0.10; 3];
            scene.sky_color = [0.08, 0.12, 0.18];
        }
        r.render_to_png(
            &gpu.device,
            &gpu.queue,
            w,
            h,
            &camera,
            &scene,
            mode,
            &output,
        )?;
        println!(
            "{}: fully converged {} m, {}x{}, {:?}",
            output.display(),
            if fine { 1 } else { 2 },
            w,
            h,
            gpu.adapter.get_info().name
        );
        return Ok(());
    }
    // Exactly 100 probes: (ceil(6/2)+2)*(ceil(4/2)+2)*(ceil(6/2)+2).
    // No frozen extra frame: an offline/full bake would hide the regression.
    for frame in 0..50 {
        let t = frame as f32 / 49.;
        scene.sun_direction = -Vec3::new(0.68 + 0.04 * t, 1., 0.31).normalize();
        scene.sun_color = [3.15 + 0.15 * t; 3];
        let target = if frame == 49 { &full } else { &warmup };
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        r.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &target.view,
            &target.depth.view,
            target.width,
            target.height,
            &camera,
            &scene,
            if frame == 49 {
                mode
            } else {
                ShadingMode::Shaded
            },
        );
        gpu.queue.submit([enc.finish()]);
        // Bound queued work and transient memory on small GPUs.
        if frame % 5 == 4 {
            gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        }
    }
    let rgba = full.readback_bytes(&gpu.device, &gpu.queue);
    image::save_buffer(&output, &rgba, w, h, image::ColorType::Rgba8)?;
    println!(
        "{}: frame 50, {}x{}, {:?}",
        output.display(),
        w,
        h,
        gpu.adapter.get_info().name
    );
    Ok(())
}
