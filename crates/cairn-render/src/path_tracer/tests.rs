use super::*;

#[test]
fn shaders_validate() {
    for source in [TRACE, DISPLAY] {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }
}

use crate::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode, readback_texture_rgba};
use cairn_scene::{Entity, FlyCamera, LightComponent, MeshKind};

const SIZE: u32 = 64;

struct Lab {
    gpu: GpuContext,
    target: OffscreenTarget,
    renderer: SceneRenderer,
    camera: FlyCamera,
}

impl Lab {
    fn new() -> Self {
        let gpu = GpuContext::new_headless(SIZE, SIZE).unwrap();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SceneRenderer::new(&gpu.device, format);
        renderer.set_show_grid(false);
        Self {
            target: OffscreenTarget::new(&gpu.device, SIZE, SIZE, format),
            renderer,
            camera: FlyCamera {
                position: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                fov_y_radians: 1.2,
                ..Default::default()
            },
            gpu,
        }
    }

    fn samples(&self) -> u32 {
        match self.renderer.path_status() {
            PathStatus::Tracing { samples, .. } => samples,
            other => panic!("not tracing: {other:?}"),
        }
    }

    fn frame(&mut self, scene: &Scene) {
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        self.renderer.render_to_view_with_mode(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &self.target.view,
            &self.target.depth.view,
            SIZE,
            SIZE,
            &self.camera,
            scene,
            ShadingMode::PathTraced,
        );
        self.gpu.queue.submit([encoder.finish()]);
        let wait = wgpu::PollType::wait_indefinitely();
        self.gpu.device.poll(wait).unwrap();
    }

    /// Average display value of the picture after `samples` samples.
    fn brightness(&mut self, scene: &Scene, samples: u32) -> f32 {
        self.frame(scene);
        while self.samples() < samples {
            self.frame(scene);
        }
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        let rgba = readback_texture_rgba(device, queue, &self.target.texture, SIZE, SIZE);
        let sum: u32 = rgba
            .chunks(4)
            .map(|p| u32::from(p[0]) + u32::from(p[1]))
            .sum();
        sum as f32 / (2 * SIZE * SIZE) as f32
    }
}

fn slab(id: u64, at: Vec3, scale: Vec3) -> Entity {
    let mut e = Entity::new(id, "wall", at, MeshKind::Cube);
    (e.scale, e.color, e.roughness) = (scale, [0.8; 3], 1.0);
    e
}

/// A closed room around the origin, under a bright sun and sky.
fn room() -> Scene {
    let mut scene = Scene::default();
    scene.entities.clear();
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let mut at = Vec3::ZERO;
            at[axis] = side * 3.0;
            let mut scale = Vec3::splat(6.2);
            scale[axis] = 0.2;
            scene
                .entities
                .push(slab(scene.entities.len() as u64 + 1, at, scale));
        }
    }
    (scene.sun_color, scene.sky_color) = ([4.0; 3], [1.0; 3]);
    scene.clear_air = 1.0;
    scene
}

#[test]
fn stage_keeps_only_what_surrounds_the_picture() {
    let mut scene = room();
    scene.entities[0].tag = "ReflectionProbe".into();
    scene.entities[1].tag = "AutoExposure".into();
    scene.entities[2].light = Some(LightComponent::default());
    let stage = stage(&scene);
    assert_eq!(stage.entities.len(), scene.entities.len());
    assert!(
        stage
            .entities
            .iter()
            .all(|e| !e.has_mesh_renderer && e.light.is_none())
    );
    assert!(stage.entities[0].tag.is_empty());
    assert_eq!(stage.entities[1].tag, "AutoExposure");
}

#[test]
#[ignore = "needs a GPU"]
fn closed_rooms_are_dark_and_lamps_fill_them_with_bounced_light() {
    let mut lab = Lab::new();
    let mut scene = room();
    // Not zero: three meters of air scatter about 0.0002 of sunlight towards the camera, which
    // rounds up to the first display level in some pixels.
    let dark = lab.brightness(&scene, 4);
    assert!(dark < 0.2, "light leaks into a closed room: {dark}");
    let mut lamp = Entity::new(20, "lamp", Vec3::new(0.0, 2.0, 0.0), MeshKind::Cube);
    lamp.has_mesh_renderer = false;
    lamp.light = Some(LightComponent {
        intensity: 2.0,
        range: 20.0,
        ..Default::default()
    });
    scene.entities.push(lamp);
    lab.renderer.set_path_bounces(1);
    let once = lab.brightness(&scene, 24);
    lab.renderer.set_path_bounces(8);
    let often = lab.brightness(&scene, 24);
    assert!(once > 10.0 && often > once * 1.1, "{once} then {often}");
    // An open roof lets the sky in.
    scene.entities[3].visible = false;
    assert!(lab.brightness(&scene, 24) > often);
}

#[test]
#[ignore = "needs a GPU"]
fn samples_add_up_until_the_view_or_the_light_changes() {
    let mut lab = Lab::new();
    let mut scene = room();
    lab.brightness(&scene, 3);
    lab.camera.yaw += 0.1;
    lab.frame(&scene);
    assert_eq!(lab.samples(), 0);
    lab.brightness(&scene, 2);
    scene.sun_color[0] += 0.5;
    lab.frame(&scene);
    assert_eq!(lab.samples(), 0);
    lab.brightness(&scene, 2);
    scene.entities[2].position.x += 0.1;
    lab.frame(&scene);
    assert_eq!(lab.samples(), 0);
    // A forest cannot be traced and keeps ordinary shading.
    scene.forest = Some(Default::default());
    lab.frame(&scene);
    assert_eq!(lab.renderer.path_status(), PathStatus::Idle);
}

#[test]
#[ignore = "needs a GPU"]
fn a_second_still_does_not_reuse_the_count_of_the_first() {
    let mut lab = Lab::new();
    let mut scene = room();
    scene.entities[3].visible = false;
    lab.renderer.set_path_samples(4);
    let path = std::env::temp_dir().join(format!("cairn-path-{}.png", std::process::id()));
    for yaw in [0.0, 1.5] {
        lab.camera.yaw = yaw;
        let (device, queue) = (&lab.gpu.device, &lab.gpu.queue);
        let mode = ShadingMode::PathTraced;
        let still =
            lab.renderer
                .render_to_png(device, queue, SIZE, SIZE, &lab.camera, &scene, mode, &path);
        still.unwrap();
        let image = image::open(&path).unwrap().to_rgb8();
        std::fs::remove_file(&path).unwrap();
        let sum: u64 = image.as_raw().iter().map(|&v| u64::from(v)).sum();
        assert!(sum / u64::from(3 * SIZE * SIZE) > 20, "view {yaw} is black");
    }
}
