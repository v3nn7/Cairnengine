use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode};
use cairn_scene::{FlyCamera, Scene};
use std::path::Path;
fn main() -> anyhow::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.len() >= 2,
        "scene.cairn output.png [--no-probes] [--no-ssr] [--no-planar] [--no-lamps] [--no-csm] [--no-clouds] [--yaw=degrees] [--pitch=degrees] [--time=seconds] [--taa=frames]"
    );
    let scene_path = Path::new(&args[0]);
    let scene = Scene::load(scene_path)?;
    let w = 960;
    let h = 540;
    let gpu = GpuContext::new_headless(w, h)?;
    let mut r = SceneRenderer::new_headless(&gpu.device);
    r.configure_adapter(&gpu.adapter);
    let flag = |x: &str| args.iter().any(|a| a == x);
    let param = |prefix: &str| {
        args.iter()
            .find_map(|s| s.strip_prefix(prefix))
            .and_then(|s| s.parse::<f64>().ok())
    };
    if flag("--bloom") {
        r.set_hdr_bloom(Some(Default::default()));
    }
    r.set_auto_exposure(flag("--auto"));
    r.set_volumetric_lights(flag("--volume"));
    r.set_project_root(scene_path.parent().unwrap_or(Path::new(".")));
    r.set_show_grid(false);
    r.set_reflection_probes(!flag("--no-probes"));
    r.set_water_planar_reflection(!flag("--no-planar"));
    r.set_local_light_shadows(!flag("--no-lamps"));
    r.set_cascade_shadows(!flag("--no-csm"));
    if flag("--no-clouds") {
        r.set_cloud_quality(cairn_render::next_04_cloud_volume::CloudQuality::Off);
    }
    if flag("--no-ssr") {
        r.set_screen_reflections(cairn_render::ssr::SsrSettings {
            enabled: false,
            ..Default::default()
        });
    }
    let time = param("--time=").unwrap_or(0.0);
    r.set_pose_time(Some(time));
    r.set_water_time(Some(time));
    let mut camera = FlyCamera::default();
    if let Some(y) = param("--yaw=") {
        camera.yaw = (y as f32).to_radians();
    }
    if let Some(y) = param("--pitch=") {
        camera.pitch = (y as f32).to_radians();
    }
    if let Some(frames) = param("--taa=") {
        let t = OffscreenTarget::new(&gpu.device, w, h, wgpu::TextureFormat::Rgba8UnormSrgb);
        r.set_temporal_aa(frames > 0.);
        for frame in 0..(frames as usize).clamp(1, 32) {
            if let Some(step) = param("--advance=") {
                r.set_water_time(Some(time + frame as f64 * step));
                r.set_pose_time(Some(time + frame as f64 * step));
            }
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            r.render_to_view(
                &gpu.device,
                &gpu.queue,
                &mut enc,
                &t.view,
                &t.depth.view,
                w,
                h,
                &camera,
                &scene,
            );
            gpu.queue.submit(Some(enc.finish()));
        }
        let rgba = t.readback_bytes(&gpu.device, &gpu.queue);
        image::save_buffer(&args[1], &rgba, w, h, image::ColorType::Rgba8)?;
    } else {
        r.render_to_png(
            &gpu.device,
            &gpu.queue,
            w,
            h,
            &camera,
            &scene,
            ShadingMode::Shaded,
            Path::new(&args[1]),
        )?;
    }
    if let Some(st) = r.material_streaming_stats() {
        println!(
            "GPU materials: resident={} reserved={} frame_upload={} in_flight={} queued={}",
            st.resident_bytes, st.reserved_bytes, st.frame_upload_bytes, st.in_flight, st.queued
        );
    }
    if let Some(st) = r.probe_stream_progress().filter(|s| s.published > 0) {
        println!(
            "Diffuse pages: {} active, {} published probes",
            st.active_pages, st.published
        );
    }
    println!("{} -> {}", scene.name, args[1]);
    Ok(())
}
