use super::*;
use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};
use cairn_dynamics::nav_mesh_bake::{NavBakeConfig, NavMeshBaker};
use cairn_dynamics::physics_runtime::{BodyId, ContactManifold};
use cairn_scene::{BoxColliderComponent, Entity, MeshKind, Scene};
use glam::{Vec2, Vec3};

fn scene(entities: Vec<Entity>) -> Scene {
    let mut scene = Scene::default();
    scene.entities = entities;
    scene
}

fn cube(id: u64, position: Vec3) -> Entity {
    let mut e = Entity::new(id, "Box", position, MeshKind::Cube);
    e.box_collider = Some(BoxColliderComponent::default());
    e
}

fn frame(limit: usize) -> DebugOverlay {
    let mut lines = DebugOverlay::new(limit);
    lines.begin_frame(Layers::ALL);
    lines
}

#[test]
fn affine_collider_matches_transformed_local_corners() {
    let mut parent = Entity::new(1, "Parent", Vec3::new(8.0, 2.0, -3.0), MeshKind::Cube);
    parent.rotation_deg.y = 60.0;
    parent.scale = Vec3::new(-2.0, 3.0, 0.5);
    let mut child = cube(2, Vec3::X);
    child.rotation_deg.z = 40.0;
    child.parent_id = Some(1);
    child.has_mesh_renderer = false;
    let center = Vec3::new(0.25, 0.5, -0.75);
    child.box_collider = Some(BoxColliderComponent {
        center,
        size: Vec3::new(-2.0, 4.0, 6.0),
        is_trigger: false,
    });
    let scene = scene(vec![child, parent]);
    let mut lines = frame(12);
    lines.colliders(&scene);
    assert_eq!(lines.stats().lines(Category::Collider), 12);
    assert!(!lines.stats().truncated);
    for x in [-1.0, 1.0] {
        for y in [-2.0, 2.0] {
            for z in [-3.0, 3.0] {
                let expected = scene
                    .world_matrix(2)
                    .transform_point3(center + Vec3::new(x, y, z));
                let degree = lines
                    .vertices()
                    .iter()
                    .filter(|v| v.position_vec3().abs_diff_eq(expected, 1e-5))
                    .count();
                assert_eq!(degree, 3);
            }
        }
    }
}

#[test]
fn layers_separate_solid_boxes_trigger_boxes_and_gameplay_volumes() {
    let mut solid = cube(1, Vec3::ZERO);
    solid.trigger = Some(TriggerVolumeComponent::new(TriggerShape::Sphere {
        radius: 1.0,
    }));
    let mut sensor = cube(2, Vec3::X);
    sensor.box_collider.as_mut().unwrap().is_trigger = true;
    let mut spent = TriggerVolumeComponent::default().with_one_shot(true);
    spent.triggered = true;
    sensor.trigger = Some(spent);
    let scene = scene(vec![solid, sensor]);
    let mut lines = frame(80);
    let mut layers = Layers::default();
    layers.set(Category::Trigger, true);
    lines.begin_frame(layers);
    lines.colliders(&scene);
    assert_eq!(lines.stats().lines(Category::Trigger), 60);
    assert!(
        lines
            .vertices()
            .iter()
            .all(|v| v.color == Category::Trigger.legend().1)
    );
    layers.set(Category::Trigger, false);
    layers.set(Category::Collider, true);
    lines.begin_frame(layers);
    lines.colliders(&scene);
    assert_eq!(lines.vertices().len(), 24);
    assert_eq!(lines.stats().lines(Category::Trigger), 0);
    lines.begin_frame(Layers::default());
    lines.colliders(&scene);
    assert!(lines.vertices().is_empty());
    assert_eq!(lines.stats(), OverlayStats::default());
}

#[test]
fn rotated_capsule_uses_gameplay_offset_and_ignores_mesh_scale() {
    let mut e = Entity::new(4, "Sensor", Vec3::new(1.0, 2.0, 3.0), MeshKind::Cube);
    e.rotation_deg.z = 90.0;
    e.scale = Vec3::splat(4.0);
    e.trigger = Some(
        TriggerVolumeComponent::new(TriggerShape::Capsule {
            radius: 0.5,
            half_height: 1.5,
        })
        .with_offset(Vec3::X),
    );
    let scene = scene(vec![e]);
    let mut lines = frame(68);
    lines.colliders(&scene);
    assert_eq!(lines.stats().lines(Category::Trigger), 68);
    for tip in [Vec3::new(-1.0, 3.0, 3.0), Vec3::new(3.0, 3.0, 3.0)] {
        assert!(
            lines
                .vertices()
                .iter()
                .any(|v| v.position_vec3().abs_diff_eq(tip, 1e-5))
        );
    }
    let mut short = frame(67);
    short.colliders(&scene);
    assert!(short.vertices().is_empty() && short.stats().truncated);
}

#[test]
fn budgets_are_hard_and_reset_without_retaining_old_shapes() {
    let scene = scene(vec![cube(1, Vec3::ZERO), cube(2, Vec3::Y)]);
    for (limit, expected) in [
        (0, 0),
        (11, 0),
        (12, 12),
        (23, 12),
        (24, 24),
        (usize::MAX, 24),
    ] {
        let mut lines = frame(limit);
        lines.colliders(&scene);
        assert_eq!(lines.batch.max_vertices(), limit.min(MAX_LINES) * 2);
        assert_eq!(lines.vertices().len(), expected * 2);
        assert_eq!(lines.stats().truncated, limit < 24);
        lines.begin_frame(Layers::ALL);
        assert!(lines.vertices().is_empty());
        assert_eq!(lines.stats(), OverlayStats::default());
    }
}

#[test]
fn overflowing_geometry_is_rolled_back_without_losing_earlier_lines() {
    let mut e = Entity::new(2, "Bad sphere", Vec3::splat(f32::MAX), MeshKind::Cube);
    e.trigger = Some(TriggerVolumeComponent::new(TriggerShape::Sphere {
        radius: f32::MAX,
    }));
    let mut bad = cube(3, Vec3::ZERO);
    bad.box_collider.as_mut().unwrap().center.x = f32::NAN;
    let mut lines = frame(64);
    lines.colliders(&scene(vec![cube(1, Vec3::ZERO), e, bad, cube(4, Vec3::Y)]));
    assert_eq!(lines.stats().invalid_shapes, 2);
    assert!(!lines.stats().truncated);
    assert_eq!(lines.vertices().len(), 48);
    assert!(
        lines
            .vertices()
            .iter()
            .all(|v| v.position_vec3().is_finite())
    );
}

#[test]
fn portal_is_unique_and_never_overdrawn_by_outline() {
    let config = NavBakeConfig {
        cell_size: 2.0,
        origin: Vec2::new(-4.0, 7.0),
        max_region_extent: 0,
    };
    let mesh = NavMeshBaker::from_walkable_mask(2, 2, &[true, true, true, false], config)
        .unwrap()
        .bake();
    let mut lines = frame(8);
    lines.navmesh(&mesh, 3.0);
    assert_eq!(mesh.portal_count(), 2);
    assert_eq!(lines.stats().lines(Category::NavPortal), 1);
    assert_eq!(lines.stats().lines(Category::NavBoundary), 7);
    let mut perimeter = 0.0;
    for pair in lines.vertices().as_chunks::<2>().0 {
        let a = pair[0].position_vec3();
        let b = pair[1].position_vec3();
        assert_eq!((a.y, b.y), (3.0, 3.0));
        if pair[0].color == Category::NavPortal.legend().1 {
            assert_eq!(a, Vec3::new(-4.0, 3.0, 9.0));
            assert_eq!(b, Vec3::new(-2.0, 3.0, 9.0));
        } else {
            perimeter += a.distance(b);
        }
    }
    assert_eq!(perimeter, 16.0);
}

#[test]
fn holes_remain_visible_with_portals_hidden() {
    let mut baker = NavMeshBaker::new(3, 3, NavBakeConfig::default()).unwrap();
    baker.fill_rect(1, 1, 1, 1, false);
    let mesh = baker.bake();
    let mut layers = Layers::default();
    layers.set(Category::NavBoundary, true);
    let mut lines = frame(100);
    lines.begin_frame(layers);
    lines.navmesh(&mesh, 0.0);
    let perimeter: f32 = lines
        .vertices()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| v[0].position_vec3().distance(v[1].position_vec3()))
        .sum();
    assert_eq!(perimeter, 16.0);
    assert_eq!(lines.stats().lines(Category::NavPortal), 0);
    lines.begin_frame(Layers::ALL);
    lines.navmesh(&mesh, f32::NAN);
    assert!(lines.vertices().is_empty());
    assert_eq!(lines.stats().invalid_shapes, 1);
}

#[test]
fn routes_pass_through_openings_and_reject_broken_links_atomically() {
    let mesh = NavMeshBaker::new(
        3,
        1,
        NavBakeConfig {
            max_region_extent: 1,
            ..Default::default()
        },
    )
    .unwrap()
    .bake();
    let path = mesh.find_region_path(0, 2).unwrap();
    let mut lines = frame(8);
    lines.nav_path(&mesh, &path, 2.0);
    assert_eq!(lines.stats().lines(Category::NavPath), 4);
    assert_eq!(lines.vertices()[1].position, [1.0, 2.0, 0.5]);
    lines.nav_path(&mesh, &[0, 1, 99], 2.0);
    assert_eq!(lines.vertices().len(), 8);
    assert_eq!(lines.stats().invalid_shapes, 1);
    let mut short = frame(3);
    short.nav_path(&mesh, &path, 2.0);
    assert!(short.vertices().is_empty() && short.stats().truncated);
}

#[test]
fn contact_arrows_have_world_length_and_reject_zero_normals() {
    let c = ContactManifold {
        body_a: BodyId(1),
        body_b: BodyId(2),
        normal: Vec3::Y * 4.0,
        penetration: 0.1,
        contact_point: Vec3::X,
    };
    let mut lines = frame(10);
    lines.contacts(
        &[
            c,
            ContactManifold {
                normal: Vec3::ZERO,
                ..c
            },
        ],
        0.75,
    );
    assert_eq!(lines.stats().lines(Category::Contact), 5);
    assert_eq!(lines.vertices()[1].position, [1.0, 0.75, 0.0]);
    assert_eq!(lines.stats().invalid_shapes, 1);
}

#[test]
fn shader_passes_renderer_validation() {
    cairn_render::validate_wgsl_source(gpu::SHADER, "next_46_debug_overlay/lines.wgsl").unwrap();
}

#[test]
#[ignore = "Requires a headless wgpu adapter"]
fn offscreen_scene_contains_all_six_overlay_colors() {
    use cairn_render::{HeadlessGpu, OffscreenTarget, SceneRenderer, ShadingMode};
    use cairn_scene::FlyCamera;
    let gpu = HeadlessGpu::new().unwrap();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let target = OffscreenTarget::new(device, 1152, 720, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut renderer = SceneRenderer::new_headless(device);
    renderer.set_show_grid(false);
    let mut camera = FlyCamera {
        yaw: -1.87,
        pitch: -0.82,
        is_2d: true,
        ortho_half_height: 5.9,
        ..Default::default()
    };
    camera.focus_on(Vec3::new(0.0, 0.3, 0.0), 8.0);
    let origin = Vec2::new(-7.0, -4.5);
    let mut baker = NavMeshBaker::new(
        14,
        9,
        NavBakeConfig {
            cell_size: 1.0,
            origin,
            max_region_extent: 5,
        },
    )
    .unwrap();
    let mut floor = Entity::new(1, "Ground", -0.05 * Vec3::Y, MeshKind::Plane);
    floor.scale = Vec3::new(48.0, 0.1, 48.0);
    floor.color = [0.055, 0.072, 0.095];
    let mut scene = scene(vec![floor]);
    for (x, z, w, d, h) in [(2, 2, 2, 3, 1.2), (6, 4, 2, 4, 1.6), (9, 1, 3, 2, 0.9)] {
        baker.fill_rect(x, z, x + w - 1, z + d - 1, false);
        let pos = origin + Vec2::new(x as f32 + w as f32 * 0.5, z as f32 + d as f32 * 0.5);
        let mut block = cube(
            scene.entities.len() as u64 + 1,
            Vec3::new(pos.x, h * 0.5, pos.y),
        );
        block.scale = Vec3::new(w as f32 - 0.35, h, d as f32 - 0.35);
        block.box_collider.as_mut().unwrap().size = Vec3::splat(1.03);
        block.color = [0.18, 0.24, 0.32];
        scene.entities.push(block);
    }
    for (position, shape) in [
        (
            Vec3::new(-5.3, 1.2, 2.6),
            TriggerShape::Capsule {
                radius: 0.5,
                half_height: 0.7,
            },
        ),
        (
            Vec3::new(4.8, 0.9, 2.2),
            TriggerShape::Sphere { radius: 0.9 },
        ),
    ] {
        let mut trigger = Entity::new(
            scene.entities.len() as u64 + 1,
            "Trigger",
            position,
            MeshKind::Cube,
        );
        trigger.has_mesh_renderer = false;
        trigger.trigger = Some(TriggerVolumeComponent::new(shape));
        scene.entities.push(trigger);
    }
    let mesh = baker.bake();
    let start = mesh.region_at_world(Vec2::new(-5.3, 2.6)).unwrap();
    let goal = mesh.region_at_world(Vec2::new(4.8, 2.2)).unwrap();
    let path = mesh.find_region_path(start, goal).unwrap();
    let mut lines = frame(512);
    lines.colliders(&scene);
    lines.navmesh(&mesh, 0.02);
    lines.nav_path(&mesh, &path, 0.03);
    lines.contacts(
        &[ContactManifold {
            body_a: BodyId(2),
            body_b: BodyId(5),
            contact_point: Vec3::new(-4.0, 1.2, -1.0),
            normal: Vec3::Y,
            penetration: 0.0,
        }],
        1.1,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render_to_view_with_mode(
        device,
        queue,
        &mut encoder,
        &target.view,
        &target.depth.view,
        target.width,
        target.height,
        &camera,
        &scene,
        ShadingMode::Shaded,
    );
    lines
        .record(device, queue, &mut encoder, &target, &camera)
        .unwrap();
    queue.submit(Some(encoder.finish()));
    let rgba = target.readback_bytes(device, queue);
    for category in Category::ALL {
        let rgb = category
            .legend()
            .1
            .map(|f| ((1.055 * f.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel.iter().zip(rgb).all(|(v, c)| v.abs_diff(c) <= 1)),
            "{category:?}"
        );
    }
    if let Some(path) = std::env::var_os("CAIRN_OVERLAY_PREVIEW") {
        use image::ImageEncoder;
        let png = std::fs::File::create_new(path).unwrap();
        image::codecs::png::PngEncoder::new(png)
            .write_image(
                &rgba,
                target.width,
                target.height,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
    }
}

// Compare the compressed region representation against unit cell edges. This
// covers concave corners, disconnected islands, holes and split portal spans.
#[test]
fn every_three_by_three_mask_has_exact_walkable_boundaries() {
    use std::collections::BTreeSet;
    for bits in 0_u16..512 {
        let mask: [bool; 9] = std::array::from_fn(|i| bits & (1 << i) != 0);
        let mesh = NavMeshBaker::from_walkable_mask(3, 3, &mask, NavBakeConfig::default())
            .unwrap()
            .bake();
        let mut expected = BTreeSet::new();
        for i in (0..9).filter(|&i| mask[i]) {
            let (x, z) = ((i % 3) as i32, (i / 3) as i32);
            for edge in [(x, z, 0), (x, z + 1, 0), (x, z, 1), (x + 1, z, 1)] {
                if !expected.insert(edge) {
                    expected.remove(&edge);
                }
            }
        }
        let mut lines = frame(64);
        lines.navmesh(&mesh, 0.0);
        assert_eq!(
            lines.stats().lines(Category::NavPortal) * 2,
            mesh.portal_count()
        );
        assert!(!lines.stats().truncated);
        assert_eq!(lines.stats().invalid_shapes, 0);
        for pair in lines.vertices().as_chunks::<2>().0 {
            if pair[0].color != Category::NavBoundary.legend().1 {
                continue;
            }
            let a = pair[0].position_vec3();
            let b = pair[1].position_vec3();
            assert!((a.x == b.x) ^ (a.z == b.z));
            let lo = a.min(b);
            let hi = a.max(b);
            for x in lo.x as i32..hi.x as i32 {
                assert!(expected.remove(&(x, lo.z as i32, 0)), "mask {bits}");
            }
            for z in lo.z as i32..hi.z as i32 {
                assert!(expected.remove(&(lo.x as i32, z, 1)), "mask {bits}");
            }
        }
        assert!(expected.is_empty(), "mask {bits} missed {expected:?}");
    }
}

#[test]
fn a_short_buffer_never_keeps_half_a_boundary() {
    let mesh = NavMeshBaker::new(
        2,
        1,
        NavBakeConfig {
            max_region_extent: 1,
            ..Default::default()
        },
    )
    .unwrap()
    .bake();
    let mut layers = Layers::default();
    layers.set(Category::NavBoundary, true);
    let mut lines = frame(2);
    lines.begin_frame(layers);
    lines.navmesh(&mesh, 0.0);
    assert!(lines.vertices().is_empty());
    assert!(lines.stats().truncated);
    assert_eq!(lines.stats().lines(Category::NavBoundary), 0);
    assert_eq!(lines.stats().invalid_shapes, 0);
    layers.set(Category::NavBoundary, false);
    layers.set(Category::NavPortal, true);
    lines.begin_frame(layers);
    lines.navmesh(&mesh, 0.0);
    assert_eq!(lines.stats().lines(Category::NavPortal), 1);
    assert!(!lines.stats().truncated);
}
