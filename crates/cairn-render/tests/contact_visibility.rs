//! Optional real GPU pixel regression for contact shading; no image files are written.
use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode};
use cairn_scene::{FlyCamera, Scene};
use std::path::Path;

#[test]
#[ignore = "requires a wgpu adapter; run explicitly on renderer hardware"]
fn contact_visibility_changes_crevices_not_sky_or_an_empty_floor() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut scene = Scene::load(&root.join("tests/fixtures/stone_arcade_contact.cairn")).unwrap();
    let gpu = GpuContext::new_headless(321, 181).unwrap();
    let mut renderer = SceneRenderer::new_headless(&gpu.device);
    renderer.set_project_root(&root.join("../../examples/stone-arch"));
    renderer.set_show_grid(false);
    // Isolate lighting from the intentionally contrast-adaptive final filter.
    renderer.set_spatial_aa(0.0);
    let target = OffscreenTarget::new(&gpu.device, 321, 181, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut frame = |scene: &Scene, enabled, mode| {
        renderer.set_contact_occlusion(enabled);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            321,
            181,
            &FlyCamera::default(),
            scene,
            mode,
        );
        gpu.queue.submit(Some(encoder.finish()));
        target.readback_bytes(&gpu.device, &gpu.queue)
    };
    let no = frame(&scene, false, ShadingMode::Shaded);
    let yes = frame(&scene, true, ShadingMode::Shaded);
    let mut changed = 0usize;
    for (a, b) in no.as_chunks::<4>().0.iter().zip(yes.as_chunks::<4>().0) {
        let mut diff = 0u32;
        for i in 0..3 {
            assert!(
                b[i] <= a[i].saturating_add(1),
                "contact occlusion added energy"
            );
            diff += a[i].saturating_sub(b[i]) as u32;
        }
        changed += usize::from(diff > 5);
    }
    assert!(
        changed > 100,
        "contact darkening should be visible at a useful number of pixels; found {changed}"
    );
    assert_eq!(&no[..12 * 4], &yes[..12 * 4], "sky must not darken");
    assert_eq!(
        frame(&scene, false, ShadingMode::Unlit),
        frame(&scene, true, ShadingMode::Unlit)
    );
    scene.entities.retain(|e| e.name == "Slate");
    let bare = frame(&scene, false, ShadingMode::Shaded);
    let shaded = frame(&scene, true, ShadingMode::Shaded);
    assert!(
        bare.iter().zip(shaded).all(|(&a, b)| a.abs_diff(b) <= 1),
        "an isolated flat receiver must not self-shadow"
    );
    println!("{changed} shaded pixels visibly affected of {}", 321 * 181);
}
