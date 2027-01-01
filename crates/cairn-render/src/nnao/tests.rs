use super::*;
use crate::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;

#[test]
fn filters_and_shaders_are_valid() {
    for tga in FILTERS {
        // 32x32, 32 bits, uncompressed, bottom-left origin.
        assert_eq!(tga[2], 2);
        assert_eq!(tga[12..18], [32, 0, 32, 0, 32, 8]);
        assert_eq!(rgba(tga).len(), 4096);
    }
    let contact = concat!(
        include_str!("../contact_visibility.wgsl"),
        "\n",
        include_str!("../contact_direct.wgsl")
    );
    for source in [format!("{contact}\n{SHADER}"), BLUR.to_owned()] {
        let module = naga::front::wgsl::parse_str(&source).unwrap();
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}

/// The network darkens the crease below a box and leaves the open floor alone.
#[test]
#[ignore = "requires a wgpu adapter"]
fn creases_darken_and_open_floor_stays_lit_gpu() -> anyhow::Result<()> {
    const W: u32 = 320;
    const H: u32 = 240;
    let gpu = GpuContext::new_headless(W, H)?;
    let target = OffscreenTarget::new(&gpu.device, W, H, wgpu::TextureFormat::Rgba8Unorm);
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    for (name, position, scale) in [
        ("Floor", Vec3::new(0., -0.5, 0.), Vec3::new(40., 1., 40.)),
        ("Box", Vec3::new(0., 0.75, -1.), Vec3::new(2., 1.5, 1.)),
    ] {
        let id = scene.add_cube(name, position);
        let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        (e.scale, e.color) = (scale, [0.7; 3]);
    }
    let camera = FlyCamera {
        position: Vec3::new(0., 1.8, 3.5),
        pitch: -0.42,
        ..Default::default()
    };
    let mut renderer = SceneRenderer::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    renderer.set_show_grid(false);
    let mut frame = |contact: bool, neural: bool, direct: bool| {
        renderer.set_contact_occlusion(contact);
        renderer.set_neural_occlusion(Some(neural));
        renderer.set_direct_contact_shadows(Some(direct));
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        renderer.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            W,
            H,
            &camera,
            &scene,
            ShadingMode::IndirectDiffuse,
        );
        gpu.queue.submit([encoder.finish()]);
        readback_texture_rgba(&gpu.device, &gpu.queue, &target.texture, W, H)
    };
    let (open, horizon) = (frame(false, false, false), frame(true, false, false));
    let (neural, with_sun) = (frame(true, true, false), frame(true, true, true));
    let vp = camera.view_projection_matrix(W as f32 / H as f32);
    let share = |image: &[u8], p: Vec3| {
        let q = vp.project_point3(p);
        let (x, y) = ((q.x + 1.) * 0.5 * W as f32, (1. - q.y) * 0.5 * H as f32);
        let (mut a, mut b) = (0, 0);
        for j in y as u32 - 2..y as u32 + 3 {
            for i in x as u32 - 2..x as u32 + 3 {
                let k = ((j * W + i) * 4 + 1) as usize;
                a += u32::from(image[k]);
                b += u32::from(open[k]);
            }
        }
        a as f32 / b as f32
    };
    let (crease, floor) = (Vec3::new(0., 0., -0.42), Vec3::new(1.6, 0., 1.2));
    println!(
        "crease: horizon {:.3}, neural {:.3}; floor: horizon {:.3}, neural {:.3}",
        share(&horizon, crease),
        share(&neural, crease),
        share(&horizon, floor),
        share(&neural, floor)
    );
    assert!(share(&neural, crease) < 0.93);
    assert!(share(&neural, floor) > 0.95);
    // Sun contact shadows use another target format but the same occlusion.
    assert!((share(&with_sun, crease) - share(&neural, crease)).abs() < 0.02);
    Ok(())
}
