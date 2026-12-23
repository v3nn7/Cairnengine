use super::*;

const ATLAS: u32 = 2048;
const LIGHT: Vec3 = Vec3::new(-0.3, -1.0, 0.6);
const ASPECT: f32 = 16.0 / 9.0;
const TILES: [AtlasRect; MAX_CASCADES] = [
    AtlasRect {
        x: 0,
        y: 0,
        size: 1024,
    },
    AtlasRect {
        x: 1024,
        y: 512,
        size: 512,
    },
    AtlasRect {
        x: 0,
        y: 1024,
        size: 512,
    },
    AtlasRect {
        x: 1536,
        y: 1536,
        size: 256,
    },
];

fn prepare(camera: &FlyCamera) -> Frame {
    Settings::default()
        .prepare(camera, ASPECT, LIGHT, ATLAS, &TILES)
        .unwrap()
}

fn atlas_matrix(frame: &Frame, index: usize) -> Mat4 {
    let cols = &frame.uniform()[index * 4..index * 4 + 4];
    Mat4::from_cols_array_2d(cols.try_into().unwrap())
}

#[test]
fn layout_and_logical_depths_follow_the_engine_splits() {
    let camera = FlyCamera::default();
    let frame = prepare(&camera);
    assert_eq!(UNIFORM_BYTES, 384);
    let data = frame.uniform();
    let settings = Settings::default();
    let splits = compute_csm_splits(4, camera.near, settings.max_distance, settings.lambda);
    assert_eq!(data[20].as_slice(), splits.as_slice());
    assert_eq!(data[22], camera.forward().extend(camera.near).to_array());
    assert_eq!(data[23], camera.position.extend(4.0).to_array());
    assert_eq!(frame.cascades().len(), 4);
    let mut near = camera.near;
    for c in frame.cascades() {
        assert_eq!(c.near_plane, near);
        assert_eq!(c.far_plane, splits[c.index]);
        near = c.far_plane;
    }
    let shorter = FlyCamera {
        far: 25.0,
        ..camera
    };
    assert_eq!(prepare(&shorter).cascades()[3].far_plane, 25.0);
}

#[test]
fn camera_motion_and_rotation_do_not_change_texel_density() {
    let original = prepare(&FlyCamera::default());
    for angle in [-2.6, 0.0, 1.0, 2.7] {
        let moved = prepare(&FlyCamera {
            position: Vec3::new(320.0, -26.2, 42.0),
            yaw: angle,
            pitch: angle / 2.0,
            far: 8000.0,
            ..Default::default()
        });
        for (a, b) in original.cascades().iter().zip(moved.cascades()) {
            assert_eq!(a.texel_size_world, b.texel_size_world);
            assert_eq!(a.light_view_proj.x_axis, b.light_view_proj.x_axis);
            assert_eq!(a.light_view_proj.y_axis, b.light_view_proj.y_axis);
            assert_eq!(a.light_view_proj.z_axis, b.light_view_proj.z_axis);
        }
    }
}

#[test]
fn subtexel_motion_holds_and_larger_motion_advances_in_integer_texels() {
    let mut camera = FlyCamera::default();
    let first = prepare(&camera).cascades()[0];
    camera.position = -camera.forward() * (camera.near + first.depth_span() * 0.5);
    let origin = camera.position;
    let basis = first.light_view_proj.transpose();
    let x = basis.x_axis.truncate().normalize();
    let y = basis.y_axis.truncate().normalize();
    let pixel_scale = TILES[0].size as f32 * 0.5;
    let anchor = |c: &FlyCamera| {
        let vp = prepare(c).cascades()[0].light_view_proj;
        (vp * Vec3::new(1.0, 2.0, 3.0).extend(1.0))
            .truncate()
            .truncate()
            * pixel_scale
    };
    let before = anchor(&camera);
    for shift in [
        Vec2::new(0.4, -0.4),
        Vec2::new(-0.8, 1.75),
        Vec2::new(6.2, -7.2),
    ] {
        camera.position = origin + (x * shift.x + y * shift.y) * first.texel_size_world;
        let delta = anchor(&camera) - before;
        assert!(
            delta.abs_diff_eq(-shift.round(), 0.001),
            "pixel delta {delta:?}"
        );
    }
}

#[test]
fn both_projections_cover_the_blend_with_room_for_transport_taps() {
    for is_2d in [false, true] {
        for sun in [LIGHT, Vec3::NEG_Y, Vec3::Y] {
            let camera = FlyCamera {
                position: Vec3::new(-22.5, 8.0, -12.0),
                yaw: 0.8,
                pitch: -0.43,
                is_2d,
                ..Default::default()
            };
            let frame = Settings::default()
                .prepare(&camera, ASPECT, sun, ATLAS, &TILES)
                .unwrap();
            for c in frame.cascades() {
                let tile = TILES[c.index];
                let atlas = atlas_matrix(&frame, c.index);
                let row = atlas.transpose().x_axis.truncate();
                let pitch = 2.0 / (row.length() * ATLAS as f32);
                assert!((pitch / c.texel_size_world - 1.0).abs() < 1e-5);
                assert!(atlas.transform_vector3(sun).z > 0.0);
                let start = if c.index == 0 {
                    camera.near
                } else {
                    frame.uniform()[21][c.index - 1]
                };
                for depth in [start, c.near_plane, c.far_plane] {
                    let h = if is_2d {
                        camera.ortho_half_height
                    } else {
                        depth * (camera.fov_y_radians * 0.5).tan()
                    };
                    for sx in [-1.0, 1.0] {
                        for sy in [-1.0, 1.0] {
                            let world = camera.position
                                + camera.forward() * depth
                                + camera.right() * (sx * h * ASPECT)
                                + camera.up() * (sy * h);
                            let local = c.light_view_proj.transform_point3(world);
                            let clip = atlas.transform_point3(world);
                            assert!(clip.z > 0.0 && clip.z < 1.0);
                            assert!((clip.z - local.z).abs() < 1e-6);
                            let uv = |p: Vec3| p.truncate() * Vec2::new(0.5, -0.5) + 0.5;
                            let pixel = uv(clip) * ATLAS as f32;
                            let origin = Vec2::new(tile.x as f32, tile.y as f32);
                            let inside = pixel - origin;
                            assert!(inside.abs_diff_eq(uv(local) * tile.size as f32, 0.002));
                            assert!(inside.min_element() >= 13.0);
                            assert!(inside.max_element() <= tile.size as f32 - 13.0);
                            let [u0, v0, u1, v1] = frame.uniform()[16 + c.index];
                            assert!(uv(clip).cmpge(Vec2::new(u0, v0)).all());
                            assert!(uv(clip).cmple(Vec2::new(u1, v1)).all());
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn visibility_reaches_the_next_slice_continuously_then_fades_to_light() {
    let camera = FlyCamera {
        near: 1.0,
        far: 41.0,
        ..Default::default()
    };
    let settings = Settings {
        lambda: 0.0,
        blend_fraction: 0.25,
        ..Default::default()
    };
    let frame = settings
        .prepare(&camera, ASPECT, LIGHT, ATLAS, &TILES)
        .unwrap();
    for i in 0..4 {
        let end = 11.0 + i as f32 * 10.0;
        let next = (i < 3).then_some(i + 1);
        for (offset, weight) in [(2.5, 0.0), (1.875, 0.15625), (1.25, 0.5), (0.0, 1.0)] {
            assert_eq!(
                frame.blend(end - offset),
                Some(Blend {
                    current: i,
                    next,
                    weight
                })
            );
        }
        assert_eq!(frame.blend(end + 0.001).map(|b| b.current), next);
    }
    assert_eq!(frame.blend(1.0).unwrap().current, 0);
    for outside in [0.9, -10.0, 41.01, f32::NAN, f32::INFINITY] {
        assert_eq!(frame.blend(outside), None);
    }
}

#[test]
fn zero_blend_and_a_single_tile_need_no_neighbor() {
    let settings = Settings {
        blend_fraction: 0.0,
        ..Default::default()
    };
    let frame = settings
        .prepare(&FlyCamera::default(), ASPECT, LIGHT, ATLAS, &TILES[..1])
        .unwrap();
    assert_eq!(frame.uniform()[23][3], 1.0);
    assert_eq!(
        frame.blend(settings.max_distance),
        Some(Blend {
            current: 0,
            next: None,
            weight: 0.0
        })
    );
    assert_eq!(frame.blend(settings.max_distance + 0.01), None);
}

#[test]
fn invalid_views_ranges_and_atlas_tiles_fail_before_upload() {
    let camera = FlyCamera::default();
    let settings = Settings::default();
    let invalid = |tiles: &[AtlasRect]| {
        settings
            .prepare(&camera, ASPECT, LIGHT, ATLAS, tiles)
            .is_none()
    };
    assert!(invalid(&[]));
    assert!(invalid(&[TILES[0]; 5]));
    assert!(invalid(&[TILES[0], TILES[0]]));
    assert!(invalid(&[AtlasRect {
        x: u32::MAX,
        ..TILES[0]
    }]));
    assert!(invalid(&[AtlasRect {
        size: 16,
        ..TILES[0]
    }]));
    assert!(invalid(&[AtlasRect {
        size: 4096,
        ..TILES[0]
    }]));
    assert!(
        settings
            .prepare(&camera, ASPECT, Vec3::ZERO, ATLAS, &TILES)
            .is_none()
    );
    assert!(
        settings
            .prepare(&camera, f32::NAN, LIGHT, ATLAS, &TILES)
            .is_none()
    );
    for bad in [
        Settings {
            lambda: f32::NAN,
            ..settings
        },
        Settings {
            depth_padding: -0.5,
            ..settings
        },
        Settings {
            depth_padding: f32::MAX,
            ..settings
        },
        Settings {
            max_distance: camera.near,
            ..settings
        },
        Settings {
            blend_fraction: 1.01,
            ..settings
        },
    ] {
        assert!(bad.prepare(&camera, ASPECT, LIGHT, ATLAS, &TILES).is_none());
    }
}

#[test]
fn forward_shader_validates_with_the_shared_sun_filter() {
    // Exercise a fragment entry point even when the runtime chooses the
    // legacy variant. The test is independent of the text of fs_main.
    let combined = [
        include_str!("../shader.wgsl"),
        include_str!("../experimental_transport/sun.wgsl"),
        WGSL,
        r#"
        @fragment
        fn csm_probe(@location(0) world: vec3<f32>) -> @location(0) vec4<f32> {
            let normal = cross(dpdx(world), dpdy(world));
            return vec4<f32>(csm_shadow(world, normal, 0.00465));
        }
        "#,
    ]
    .join("\n");
    crate::shader_check::validate_wgsl_source(&combined, "cascaded forward sun").unwrap();
}
