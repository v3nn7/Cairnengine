//! Renders one still of a scene file.
//! `vista <scene.cairn> <out.png> [--eye x,y,z] [--look x,y,z] [--fov deg] [--size WxH] [--frames n] [--time s]
//! [--root dir] [--no-lamp-shadows] [--no-ao] [--no-ssr]
//! [--mode name] [--upscale model] [--warmup n] [--samples n] [--bounces n] [--turn degrees]
//! [--push name:x,y,z] [--fly x,y,z] [--keep n] [--no-taa]`.
//! `--push` moves an object and `--fly` the camera in every measured frame, at 60 frames a
//! second. `--keep` also saves the last n frames.
//! Without `--eye` the scene's main camera is used. `--frames` also reports GPU frame times.
use anyhow::{Context, Result};
use cairn_render::{
    GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba,
};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;

fn numbers<const N: usize>(text: &str, separator: char) -> Result<[f32; N]> {
    let values: Vec<f32> = text
        .split(separator)
        .map(|v| v.trim().parse::<f32>())
        .collect::<Result<_, _>>()?;
    values
        .try_into()
        .map_err(|_| anyhow::anyhow!("expected {N} numbers in '{text}'"))
}

/// Prints renderer warnings, such as models that failed to load.
struct Warnings;
impl log::Log for Warnings {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Warn && m.target().starts_with("cairn")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            eprintln!("{}", r.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> Result<()> {
    let _ = log::set_logger(&Warnings).map(|()| log::set_max_level(log::LevelFilter::Warn));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let option = |name: &str| {
        let i = args.iter().position(|a| a == name)?;
        args.get(i + 1).cloned()
    };
    let (input, output) = (
        args.first().context("missing scene file")?,
        args.get(1).context("missing output file")?,
    );
    let mut scene: Scene = serde_json::from_str(&std::fs::read_to_string(input)?)?;
    let [w, h] = option("--size")
        .map_or(Ok([1312., 640.]), |v| numbers(&v, 'x'))?
        .map(|v| v as u32);
    let mut camera = FlyCamera::default();
    if let Some((entity, lens)) = scene.entities.iter().find_map(|e| {
        let lens = e.camera_component.as_ref().filter(|c| c.is_main)?;
        Some((e, lens))
    }) {
        camera.position = entity.position;
        camera.pitch = entity.rotation_deg.x.to_radians();
        camera.yaw = entity.rotation_deg.y.to_radians();
        camera.fov_y_radians = lens.fov_deg.to_radians();
        (camera.near, camera.far) = (lens.near, lens.far);
    }
    if let Some(eye) = option("--eye") {
        camera.position = Vec3::from(numbers(&eye, ',')?);
    }
    if let Some(look) = option("--look") {
        let d = (Vec3::from(numbers(&look, ',')?) - camera.position).normalize_or(Vec3::NEG_Z);
        camera.yaw = d.z.atan2(d.x);
        camera.pitch = d.y.asin();
    }
    if let Some(fov) = option("--fov") {
        camera.fov_y_radians = fov.parse::<f32>()?.to_radians();
    }
    let frames = option("--frames").map_or(Ok(0), |v| v.parse::<usize>())?;
    let started = std::time::Instant::now();
    let gpu = GpuContext::new_headless(w, h)?;
    let gpu_ready = started.elapsed();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = OffscreenTarget::new(&gpu.device, w, h, format);
    let mut renderer = SceneRenderer::new(&gpu.device, format);
    renderer.configure_adapter(&gpu.adapter);
    let renderer_ready = started.elapsed();
    renderer.set_show_grid(false);
    let root = option("--root").map(std::path::PathBuf::from);
    if let Some(root) = root.or_else(|| Some(std::path::Path::new(input).parent()?.to_owned())) {
        renderer.set_project_root(&root);
    }
    if let Some(time) = option("--time") {
        let time: f64 = time.parse()?;
        renderer.set_water_time(Some(time));
        renderer.set_pose_time(Some(time));
    }
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--no-lamp-shadows") {
        renderer.set_local_light_shadows(false);
    }
    if has("--no-ao") {
        renderer.set_contact_occlusion(false);
    }
    if has("--no-ssr") {
        renderer.set_screen_reflections(cairn_render::ssr::SsrSettings {
            enabled: false,
            ..Default::default()
        });
    }
    let mode = option("--mode").map_or(Ok(ShadingMode::Shaded), |name| {
        ShadingMode::ALL
            .into_iter()
            .find(|m| m.label().eq_ignore_ascii_case(&name))
            .with_context(|| format!("unknown mode '{name}'"))
    })?;
    let mut times = Vec::new();
    let mut upscaler = match option("--upscale") {
        Some(name) => {
            let path = cairn_render::cunny::find_model(&name, std::path::Path::new("."))
                .context("upscaling model not found")?;
            let model = cairn_render::cunny::Model::load(&path)?;
            Some(cairn_render::cunny::Upscaler::new(
                &gpu.device,
                &model,
                format,
            )?)
        }
        None => None,
    };
    let clock = option("--time").map_or(Ok(0.), |v| v.parse::<f64>())?;
    let push = option("--push")
        .map(|v| {
            let (name, by) = v.split_once(':').context("--push name:x,y,z")?;
            let by: Vec<f32> = by.split(',').map(str::parse).collect::<Result<_, _>>()?;
            anyhow::ensure!(by.len() == 3, "--push needs three numbers");
            Ok::<_, anyhow::Error>((name.to_owned(), Vec3::new(by[0], by[1], by[2])))
        })
        .transpose()?;
    let fly = option("--fly").map_or(Ok(vec![0.; 3]), |v| {
        v.split(',')
            .map(str::parse)
            .collect::<Result<Vec<f32>, _>>()
    })?;
    anyhow::ensure!(fly.len() == 3, "--fly needs three numbers");
    let keep = option("--keep").map_or(Ok(0), |v| v.parse::<usize>())?;
    if has("--no-taa") {
        renderer.set_temporal_aa(false);
    }
    let orbit = option("--turn").map_or(Ok(0.0), |v| v.parse::<f32>())?;
    if mode == ShadingMode::PathTraced && frames == 0 {
        let samples = option("--samples").map_or(Ok(64), |v| v.parse::<u32>())?;
        if let Some(n) = option("--bounces") {
            renderer.set_path_bounces(n.parse()?);
        }
        renderer.set_path_samples(samples);
        let start = std::time::Instant::now();
        let (device, queue) = (&gpu.device, &gpu.queue);
        renderer.render_to_png(
            device,
            queue,
            w,
            h,
            &camera,
            &scene,
            mode,
            std::path::Path::new(output),
        )?;
        println!(
            "{:?} after {:.1} s",
            renderer.path_status(),
            start.elapsed().as_secs_f32()
        );
        return Ok(());
    }
    // Probes and streamed data settle during the first frames, which are not measured.
    let warmup = option("--warmup").map_or(Ok(3), |v| v.parse::<usize>())?;
    for i in 0..warmup + frames {
        while mode == ShadingMode::PathTraced
            && i == warmup
            && renderer.path_status() == cairn_render::path_tracer::PathStatus::Building
        {
            // The worker thread prepares the scene while the view keeps running.
            std::thread::sleep(std::time::Duration::from_millis(50));
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            renderer.render_to_view_with_mode(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &target.view,
                &target.depth.view,
                w,
                h,
                &camera,
                &scene,
                mode,
            );
            gpu.queue.submit([encoder.finish()]);
        }
        if push.is_some() || option("--fly").is_some() {
            let second = clock + i as f64 / 60.;
            renderer.set_water_time(Some(second));
            renderer.set_pose_time(Some(second));
            if i >= warmup
                && let Some((name, by)) = &push
                && let Some(e) = scene.entities.iter_mut().find(|e| e.name == *name)
            {
                e.position += *by;
            }
        }
        if i >= warmup {
            camera.yaw += orbit.to_radians();
            camera.position += Vec3::new(fly[0], fly[1], fly[2]);
        }
        let start = std::time::Instant::now();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let (color, depth, [rw, rh]) = match &mut upscaler {
            Some(u) => u.prepare(&gpu.device, [w, h]),
            None => (&target.view, &target.depth, [w, h]),
        };
        renderer.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            color,
            &depth.view,
            rw,
            rh,
            &camera,
            &scene,
            mode,
        );
        if let Some(u) = &upscaler {
            u.encode(&mut encoder, &target.view);
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.device.poll(wgpu::PollType::wait_indefinitely())?;
        if i == 0 {
            let [gpu, renderer, frame] =
                [gpu_ready, renderer_ready, started.elapsed()].map(|t| t.as_secs_f32());
            println!("start: GPU {gpu:.2} s, renderer {renderer:.2} s, first frame {frame:.2} s");
        }
        let left = warmup + frames - i;
        if left <= keep {
            let rgba = readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, w, h);
            let path = output.replace(".png", &format!("-{}.png", keep - left));
            image::save_buffer(path, &rgba, w, h, image::ColorType::Rgba8)?;
        }
        if i >= warmup {
            times.push(start.elapsed().as_secs_f32() * 1000.);
        }
    }
    let rgba = readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, w, h);
    image::save_buffer(output, &rgba, w, h, image::ColorType::Rgba8)?;
    if !times.is_empty() {
        times.sort_by(f32::total_cmp);
        println!(
            "{w}x{h} {}: median {:.2} ms, p95 {:.2} ms over {} frames",
            gpu.adapter.get_info().name,
            times[times.len() / 2],
            times[(times.len() * 95 / 100).min(times.len() - 1)],
            times.len()
        );
    }
    if mode == ShadingMode::PathTraced {
        println!("{:?}", renderer.path_status());
    }
    println!("bounce light: {}", renderer.last_irradiance_source());
    if let Some(s) = renderer.forest_stats() {
        println!("{s:?}");
    }
    Ok(())
}
