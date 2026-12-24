//! Real forward-pipeline A/B capture at a fixed camera and scene. Run with an output directory.
use anyhow::{Context, Result, ensure};
use cairn_components::comp_post_process::{PostProcessSettings, PostProcessVolumeComponent};
use cairn_render::{GpuContext, SceneRenderer, ShadingMode};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;
use std::path::PathBuf;
fn main() -> Result<()> {
    let output = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("Usage: post_volume_demo OUTPUT_DIR")?,
    );
    std::fs::create_dir_all(&output)?;
    let (w, h) = (640, 360);
    let gpu = GpuContext::new_headless(w, h)?;
    let camera = FlyCamera::default();
    let mut scene = Scene::default_demo();
    let mut r = SceneRenderer::new_headless(&gpu.device);
    r.configure_adapter(&gpu.adapter);
    r.set_show_grid(false);
    r.set_temporal_aa(false);
    r.set_pose_time(Some(0.));
    r.set_water_time(Some(0.));
    r.set_auto_exposure(false);
    r.set_cloud_quality(cairn_render::next_04_cloud_volume::CloudQuality::Off);
    let mut capture = |name: &str, s: &Scene| -> Result<f64> {
        let path = output.join(format!("{name}.png"));
        r.render_to_png(
            &gpu.device,
            &gpu.queue,
            w,
            h,
            &camera,
            s,
            ShadingMode::Shaded,
            &path,
        )?;
        let img = image::open(&path)?.to_rgb8();
        let sum: f64 = img
            .pixels()
            .map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
            .sum();
        let mean = sum / f64::from(w * h);
        println!("{name}: mean display luma {mean:.2}");
        Ok(mean)
    };
    let before = capture("post-volume-before", &scene)?;
    let global_id = scene.add_empty("Global volume", None);
    let global = PostProcessVolumeComponent::new_global(
        0,
        PostProcessSettings {
            exposure: -1.25,
            bloom_intensity: 0.,
            ..Default::default()
        },
    );
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == global_id)
        .unwrap()
        .post_process_volume = Some(global);
    let outside = capture("post-volume-global", &scene)?;
    let local_id = scene.add_empty("Camera local sphere", None);
    let local = scene
        .entities
        .iter_mut()
        .find(|e| e.id == local_id)
        .unwrap();
    local.position = camera.position;
    local.post_process_volume = Some(PostProcessVolumeComponent::new_sphere(
        2.,
        2.,
        5,
        PostProcessSettings {
            exposure: 1.5,
            bloom_intensity: 0.35,
            bloom_threshold: 0.5,
            ..Default::default()
        },
    ));
    let inside = capture("post-volume-local", &scene)?;
    // Fixed camera & unchanged geometry establish actual renderer consumption.
    ensure!(
        outside + 2. < before && inside > before + 2.,
        "Authored exposure should darken global and brighten camera-local view, got {outside}, {before}, {inside}"
    );
    // Move only the non-rendering volume marker to demonstrate spatial fallback.
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == local_id)
        .unwrap()
        .position = camera.position + 100. * Vec3::X;
    let far = capture("post-volume-fallback", &scene)?;
    ensure!(
        (far - outside).abs() < 2.,
        "Leaving a volume must restore global fallback ({far} vs {outside})"
    );
    // Vignette-only proof: do not change the underlying exposure, lighting,
    // bloom or camera. Exercise global, local and falloff profiles.
    let global_v = scene
        .entities
        .iter_mut()
        .find(|e| e.id == global_id)
        .unwrap()
        .post_process_volume
        .as_mut()
        .unwrap();
    global_v.settings.vignette_intensity = 0.25;
    global_v.settings.vignette_smoothness = 0.5;
    let global_settings = global_v.settings;
    let _ = capture("vignette-global", &scene)?;
    let local = scene
        .entities
        .iter_mut()
        .find(|e| e.id == local_id)
        .unwrap();
    local.position = camera.position;
    local.post_process_volume = Some(PostProcessVolumeComponent::new_sphere(
        2.,
        2.,
        5,
        PostProcessSettings {
            vignette_intensity: 0.65,
            vignette_smoothness: 0.5,
            ..global_settings
        },
    ));
    let _ = capture("vignette-local", &scene)?;
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == local_id)
        .unwrap()
        .position = camera.position + 3.0 * Vec3::X;
    let _ = capture("vignette-blend", &scene)?;
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == local_id)
        .unwrap()
        .position = camera.position + 100.0 * Vec3::X;
    let _ = capture("vignette-exit", &scene)?;
    let read = |name: &str| -> Result<image::RgbaImage> {
        Ok(image::open(output.join(format!("{name}.png")))?.to_rgba8())
    };
    let neutral = read("post-volume-global")?;
    let global = read("vignette-global")?;
    let local = read("vignette-local")?;
    let blend = read("vignette-blend")?;
    let exit = read("vignette-exit")?;
    let edge = |img: &image::RgbaImage| -> f64 {
        let mut sum = 0.;
        for y in 0..8 {
            for x in 0..8 {
                let p = img.get_pixel(x, y);
                sum +=
                    0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]);
            }
        }
        sum / 64.
    };
    let center = neutral.get_pixel(w / 2, h / 2);
    for grade in [&global, &local, &blend, &exit] {
        let pixel = grade.get_pixel(w / 2, h / 2);
        ensure!(
            pixel
                .0
                .into_iter()
                .zip(center.0)
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "center changed: {center:?} vs {pixel:?}"
        );
        ensure!(
            grade
                .pixels()
                .zip(neutral.pixels())
                .all(|(a, b)| a[3] == b[3]),
            "alpha was modified"
        );
    }
    let edges = [
        edge(&neutral),
        edge(&global),
        edge(&blend),
        edge(&local),
        edge(&exit),
    ];
    println!("Vignette edge luma (neutral, global, blended, local, exit): {edges:?}");
    ensure!(
        edges[0] > edges[1] + 2. && edges[1] > edges[2] + 2. && edges[2] > edges[3] + 2.,
        "wrong radial or spatial blend: {edges:?}"
    );
    ensure!(
        exit.as_raw() == global.as_raw(),
        "leaving sphere must restore the global grade exactly"
    );
    Ok(())
}
