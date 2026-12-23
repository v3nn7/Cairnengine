use super::*;

fn near(a: Vec3, b: Vec3) {
    assert!((a - b).abs().max_element() < 2e-5, "{a:?} != {b:?}");
}

fn room() -> ReflectionProbe {
    ReflectionProbe::new(Vec3::new(-1.0, 0.0, 0.0), 12.0)
        .with_box_bounds(Vec3::splat(-4.0), Vec3::splat(4.0))
        .with_blend_distance(1.0)
        .with_mip_count(5)
}

#[test]
fn off_center_capture_axis_parallel_corner_and_negative_ray() {
    let p = room();
    let set = ProbeSet::new(&[p]).unwrap();
    let world = Vec3::new(1.0, 0.0, 0.0);
    for (ray, expected) in [
        (Vec3::Y, Vec3::new(2.0, 4.0, 0.0)),
        (Vec3::NEG_Z, Vec3::new(2.0, 0.0, -4.0)),
        (Vec3::new(3.0, 4.0, -4.0), Vec3::new(5.0, 4.0, -4.0)),
        (Vec3::new(-1e-12, -2.0, 0.0), Vec3::new(2.0, -4.0, 0.0)),
    ] {
        let read = set.resolve(world, ray, 0.5, Vec3::ZERO, None, |i, dir, lod| {
            assert_eq!((i, lod), (0, 2.0));
            near(dir, expected.normalize());
            near(dir, p.parallax_correct_direction(world, ray));
            Some(Vec3::ONE)
        });
        near(read, Vec3::ONE);
    }
}

#[test]
fn room_wall_fades_to_original_without_leaking() {
    let set = ProbeSet::new(&[room()]).unwrap();
    for (x, expected) in [
        (3.0, 1.0),
        (3.25, 0.84375),
        (3.5, 0.5),
        (4.0, 0.0),
        (5.0, 0.0),
    ] {
        let rgb = set.resolve(Vec3::X * x, Vec3::NEG_X, 0.0, Vec3::Z, None, |_, _, _| {
            assert!(x < 4.0);
            Some(Vec3::X)
        });
        near(rgb, Vec3::Z.lerp(Vec3::X, expected));
    }
}

#[test]
fn spherical_weight_matches_cairn_and_preserves_ray() {
    let p = ReflectionProbe::new(Vec3::ZERO, 4.0).with_blend_distance(2.0);
    let set = ProbeSet::new(&[p]).unwrap();
    for i in 0..100 {
        let world = Vec3::X * (i as f32 / 20.0);
        let got = set.resolve(
            world,
            Vec3::Z * 3.0,
            0.8,
            Vec3::ZERO,
            None,
            |_, ray, lod| {
                near(ray, Vec3::Z);
                assert_eq!(lod, 0.0);
                Some(Vec3::ONE)
            },
        );
        near(got, Vec3::splat(p.weight_at(world)));
    }
}

#[test]
fn overlap_normalizes_only_excess_and_missing_samples_never_dim() {
    let probe = ReflectionProbe::new(Vec3::ZERO, 2.0).with_blend_distance(2.0);
    let set = ProbeSet::new(&[probe, probe]).unwrap();
    let color = |x, missing| {
        set.resolve(Vec3::X * x, Vec3::Y, 1.0, Vec3::Z, None, |i, _, _| {
            if i == 0 {
                Some(Vec3::X)
            } else if missing {
                None
            } else {
                Some(Vec3::Y)
            }
        })
    };
    near(color(0.0, false), Vec3::new(0.5, 0.5, 0.0));
    near(color(1.0, false), Vec3::new(0.5, 0.5, 0.0));
    near(color(1.5, false), Vec3::new(0.15625, 0.15625, 0.6875));
    near(color(1.0, true), Vec3::new(0.5, 0.0, 0.5));
}

#[test]
fn disabled_slots_keep_indices_tint_hdr_and_independent_lods() {
    let p = room()
        .with_tint(Vec3::new(1.0, 0.5, 0.0))
        .with_intensity(4.0);
    let set = ProbeSet::new(&[p.with_intensity(0.0), p, p.with_mip_count(2)]).unwrap();
    for r in [-2.0_f32, 0.0, 0.375, 1.0, 2.0] {
        let rgb = set.resolve(Vec3::ZERO, Vec3::Y, r, Vec3::Z, None, |i, _, lod| {
            assert!(i == 1 || i == 2);
            assert_eq!(lod, r.clamp(0.0, 1.0) * if i == 1 { 4.0 } else { 1.0 });
            Some(Vec3::splat(2.0))
        });
        near(rgb, Vec3::new(8.0, 4.0, 0.0));
    }
}

#[test]
fn confidence_replaces_instead_of_adding_radiance() {
    let set = ProbeSet::new(&[room()]).unwrap();
    for c in [-1.0_f32, 0.0, 0.25, 0.9, 1.0, 2.0] {
        let color = set.resolve(
            Vec3::ZERO,
            Vec3::Y,
            0.4,
            Vec3::X,
            Some((Vec3::Z, c)),
            |_, _, _| {
                assert!(c < 1.0);
                Some(Vec3::Y)
            },
        );
        near(color, Vec3::Y.lerp(Vec3::Z, c.clamp(0.0, 1.0)));
    }
    let miss = set.resolve(
        Vec3::ZERO,
        Vec3::Y,
        0.4,
        Vec3::X,
        Some((Vec3::NAN, 1.0)),
        |_, _, _| Some(Vec3::Y),
    );
    near(miss, Vec3::Y);
}

#[test]
fn empty_and_invalid_queries_keep_the_original_environment() {
    let set = ProbeSet::new(&[room()]).unwrap();
    let empty = ProbeSet::new(&[]).unwrap();
    assert!(empty.is_empty());
    for (probes, pos, ray, r) in [
        (&set, Vec3::NAN, Vec3::X, 0.2),
        (&set, Vec3::ZERO, Vec3::ZERO, 0.2),
        (&set, Vec3::ZERO, Vec3::X, f32::NAN),
        (&empty, Vec3::ZERO, Vec3::X, 1.0),
    ] {
        near(
            probes.resolve(pos, ray, r, Vec3::Z, None, |_, _, _| unreachable!()),
            Vec3::Z,
        );
    }
    near(
        set.resolve(Vec3::ZERO, Vec3::Y, 0.5, Vec3::Z, None, |_, _, _| {
            Some(Vec3::NAN)
        }),
        Vec3::Z,
    );
}

#[test]
fn reject_bad_metadata_and_overflow_without_reordering() {
    let p = room();
    for invalid in [
        ReflectionProbe { box_min: None, ..p },
        ReflectionProbe {
            box_max: Some(p.position),
            ..p
        },
        ReflectionProbe {
            radius: f32::NAN,
            ..p
        },
        ReflectionProbe {
            intensity: f32::INFINITY,
            ..p
        },
        ReflectionProbe {
            tint: Vec3::NEG_X,
            ..p
        },
        ReflectionProbe {
            blend_distance: -1.0,
            ..p
        },
        ReflectionProbe { mip_count: 0, ..p },
    ] {
        assert!(ProbeSet::new(&[invalid]).is_err());
    }
    assert!(ProbeSet::new(&[p; MAX_PROBES + 1]).is_err());
    assert_eq!(ProbeSet::new(&[p; MAX_PROBES]).unwrap().len(), MAX_PROBES);
}

#[test]
fn validate_abi_bake_and_both_forward_variants() {
    assert_eq!(size_of::<Record>(), 64);
    assert_eq!(size_of::<Params>(), 1040);
    assert_eq!(layout_entries().map(|e| e.binding), [10, 11, 12]);
    crate::validate_wgsl_source(PREFILTER_WGSL, "rp52 convolution").unwrap();
    for transport in [false, true] {
        let original = crate::forward_source::source(transport);
        let shader = forward_variant(&original).unwrap();
        let (prefix, _) = original.split_once("let ibl_spec =").unwrap();
        assert!(
            shader.starts_with(prefix),
            "forward lighting changed before IBL"
        );
        assert_eq!(
            shader.contains("transport_diffuse(in.world_pos,"),
            transport
        );
        assert!(
            shader
                .contains("let ibl_spec = env_radiance * mirror_fresnel * ibl_strength * ibl_ao;")
        );
        assert!(forward_variant(&shader).is_err());
        assert!(forward_variant(&original.replace("let ibl_spec", "let specular")).is_err());
    }
}

#[test]
fn capture_matrices_match_cube_uv_and_webgpu_depth() {
    let left = room();
    let right = ReflectionProbe::new(Vec3::new(1.0, 2.0, -3.0), 5.0);
    let set = ProbeSet::new(&[left, right]).unwrap();
    assert!(set.capture_faces(0.0, 5.0).is_err());
    assert!(set.capture_faces(3.0, 2.0).is_err());
    let faces = set.capture_faces(0.25, 8.0).unwrap();
    assert_eq!(faces.len(), 12);
    let (u, v) = (0.3, -0.7);
    let rays = [
        Vec3::new(1.0, -v, -u),
        Vec3::new(-1.0, -v, u),
        Vec3::new(u, 1.0, v),
        Vec3::new(u, -1.0, -v),
        Vec3::new(u, -v, 1.0),
        Vec3::new(-u, -v, -1.0),
    ];
    for (index, face) in faces.iter().enumerate() {
        assert_eq!(face.layer, index as u32);
        assert_eq!(face.eye, [left, right][index / 6].position);
        for (distance, z) in [(0.25, 0.0), (8.0, 1.0)] {
            let point = face.eye + rays[index % 6] * distance;
            near(face.view_proj.project_point3(point), Vec3::new(u, -v, z));
        }
    }
}

#[test]
fn offscreen_panel_survives_an_ssr_miss_only_at_its_reflected_position() {
    // Camera looks down -Z. A small panel at z=4 is behind it. The capture
    // at (-1,0,0) sees the panel offset on its +Z face.
    let p = room();
    let set = ProbeSet::new(&[p]).unwrap();
    let eye = Vec3::Z * 2.0;
    let panel = Vec3::Z * 4.0;
    let emission = Vec3::new(5.0, 1.0, 0.25);
    assert!((panel - eye).dot(Vec3::NEG_Z) < 0.0);
    let reflected = |world: Vec3| {
        let ray = ssr::compute_reflect_dir(eye - world, Vec3::Z);
        set.resolve(
            world,
            ray,
            0.0,
            Vec3::ONE,
            Some((Vec3::Y, 0.0)),
            |_, d, _| {
                let point = p.position + d * ((panel.z - p.position.z) / d.z);
                Some(if point.distance(panel) < 0.25 {
                    emission
                } else {
                    Vec3::ZERO
                })
            },
        )
    };
    near(reflected(Vec3::ZERO), emission);
    near(reflected(Vec3::X * 0.5), Vec3::ZERO);
}
