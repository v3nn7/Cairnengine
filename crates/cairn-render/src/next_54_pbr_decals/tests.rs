use super::*;
use crate::decal_system::AtlasUvRect;
use glam::{Mat4, Quat};

fn size() -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: 32,
        height: 16,
        depth_or_array_layers: 3,
    }
}

#[test]
fn shader_layout_matches_rust_and_capacity() {
    crate::validate_wgsl_source(WGSL, "isolated decals").unwrap();
    let module = naga::front::wgsl::parse_str(WGSL).unwrap();
    let check = |name, expected_size: usize, expected_offsets: &[usize]| {
        let (_, ty) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some(name))
            .unwrap();
        let naga::TypeInner::Struct { members, span } = &ty.inner else {
            panic!("expected struct")
        };
        assert_eq!(*span as usize, expected_size);
        assert_eq!(
            members
                .iter()
                .map(|m| m.offset as usize)
                .collect::<Vec<_>>(),
            expected_offsets
        );
    };
    use std::mem::offset_of;
    check(
        "DecalProjector",
        size_of::<Projector>(),
        &[
            offset_of!(Projector, world_to_box),
            offset_of!(Projector, u_edge),
            offset_of!(Projector, z_strength),
            offset_of!(Projector, rect),
            offset_of!(Projector, tint_opacity),
            offset_of!(Projector, orm_amount),
            offset_of!(Projector, fade),
            offset_of!(Projector, layer),
            offset_of!(Projector, flags),
        ],
    );
    check(
        "DecalBatch",
        size_of::<Batch>(),
        &[0, offset_of!(Batch, items)],
    );
    assert_eq!(size_of::<Batch>(), 16 + MAX_DECALS * 160);
    let bindings: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, g)| g.binding.as_ref().map(|b| (b.group, b.binding)))
        .collect();
    assert_eq!(bindings, [(3, 1), (3, 2), (3, 3), (3, 4), (3, 5)]);
}

#[test]
fn composed_forward_with_and_without_probes_keeps_shadow_and_grid() {
    for probes in [false, true] {
        let original = crate::forward_source::source(probes);
        let shader = forward_variant(&original).unwrap();
        for entry in ["fn vs_shadow(", "fn fs_grid(", "fn fs_main(", "fn vs_main("] {
            assert_eq!(shader.matches(entry).count(), 1);
        }
        let wet = shader.find("let wet_route =").unwrap();
        let apply = shader.find("let stamped = pbr_decals_apply").unwrap();
        let light = shader.find("let ndotl = max(dot(n, l)").unwrap();
        assert!(wet < apply && apply < light);
        assert_eq!(shader.contains("fn transport_diffuse("), probes);
        assert!(!original.contains("pbr_decals_apply"));
        assert!(forward_variant(&shader).is_err());
        assert!(forward_variant(&original.replace("let ndotl", "let new_ndotl")).is_err());
    }
}

#[test]
fn packed_obb_uses_the_engine_convention_even_for_nonuniform_scale() {
    let transform = DecalTransform::new(
        Vec3::new(2.0, 1.0, -5.0),
        Quat::from_rotation_y(1.1) * Quat::from_rotation_x(0.8),
        Vec3::new(0.8, 2.0, 0.04),
    );
    let d = Stamp::BootPrint.project(transform);
    let item = d.pack(size()).unwrap();
    let inverse = Mat4::from_cols_array_2d(&item.world_to_box);
    let local = Vec3::new(-0.5, 0.25, 0.8);
    let world = transform.position + transform.rotation * (transform.half_extents * local);
    assert!(inverse.transform_point3(world).abs_diff_eq(local, 2e-5));
    assert!(Vec3::from_slice(&item.u_edge).abs_diff_eq(transform.rotation * Vec3::X, 1e-6));
    assert!(Vec3::from_slice(&item.z_strength).abs_diff_eq(transform.rotation * Vec3::Z, 1e-6));
}

#[test]
fn priority_is_stable_empty_is_zero_and_overflow_is_reported() {
    let mut mud = Stamp::Mud.project(DecalTransform::default());
    let boot = Stamp::BootPrint.project(DecalTransform::default());
    let wear = Stamp::Wear.project(DecalTransform::default());
    mud.descriptor.priority = 19;
    let batch = Batch::pack(&[mud, wear, boot], size()).unwrap();
    assert_eq!(batch.header, [3, 0, 0, 0]);
    assert_eq!(
        batch.items[..3].iter().map(|i| i.layer).collect::<Vec<_>>(),
        [2, 1, 0]
    );
    assert!(
        bytemuck::bytes_of(&Batch::pack(&[], size()).unwrap())
            .iter()
            .all(|x| *x == 0)
    );
    assert!(Batch::pack(&[mud; MAX_DECALS], size()).is_ok());
    assert!(Batch::pack(&[mud; MAX_DECALS + 1], size()).is_err());
}

#[test]
fn bad_transforms_fades_layers_and_materials_do_not_reach_gpu() {
    let base = Stamp::Mud.project(DecalTransform::default());
    let invalid: &[fn(&mut PbrDecal)] = &[
        |d| d.descriptor.transform.half_extents.z = 0.0,
        |d| d.descriptor.transform.rotation = Quat::NAN,
        |d| d.descriptor.transform.position.x = f32::INFINITY,
        |d| d.descriptor.normal_fade.fade_end_cos = 0.95,
        |d| d.descriptor.opacity = f32::NAN,
        |d| d.descriptor.edge_fade = -0.1,
        |d| d.descriptor.uv_rect.max.y = 0.0,
        |d| d.descriptor.uv_rect.min.x = 0.01,
        |d| d.descriptor.blend_mode = DecalBlendMode::Additive,
        |d| d.layer = 3,
        |d| d.normal_strength = f32::INFINITY,
        |d| d.tint = Vec3::NAN,
        |d| d.orm_opacity = 1.1,
        |d| d.orm_scale.y = -0.5,
    ];
    for (i, change) in invalid.iter().enumerate() {
        let mut d = base;
        change(&mut d);
        assert!(
            Batch::pack(&[base, d], size()).is_err(),
            "invalid case {i} accepted"
        );
    }
}

#[test]
fn per_channel_flags_and_single_pixel_atlas_rect() {
    let mut d = Stamp::Wear.project(DecalTransform::default());
    d.descriptor.uv_rect = AtlasUvRect {
        min: Vec2::ZERO,
        max: Vec2::new(1.0 / 32.0, 1.0 / 16.0),
    };
    d.descriptor.normal_fade.two_sided = true;
    for (mode, flags) in [
        (DecalBlendMode::NormalOnly, NORMAL),
        (DecalBlendMode::AlbedoOnly, COLOR),
        (DecalBlendMode::Multiply, COLOR | NORMAL | ORM | MULTIPLY),
    ] {
        d.descriptor.blend_mode = mode;
        assert_eq!(d.pack(size()).unwrap().flags, flags | TWO_SIDED | CROPPED);
    }
}

#[test]
fn each_stamp_has_coverage_cutouts_relief_and_a_full_mip_chain() {
    let [color, normal, orm] = stamps::generate();
    let side = stamps::SIDE as usize;
    let stride = (4 * side * side - 1) / 3;
    for len in [color.len(), normal.len(), orm.len()] {
        assert_eq!(len, 3 * stride);
    }
    for layer in 0..3 {
        let start = layer * stride;
        let base = start..start + side * side;
        assert!(color[base.clone()].iter().any(|p| p[3] == 0));
        let solid: Vec<_> = base.filter(|&i| color[i][3] > 128).collect();
        assert!(solid.len() > 500);
        assert!(solid.iter().any(|&i| normal[i][0].abs_diff(128) > 12));
        assert!(solid.iter().any(|&i| orm[i][1] > 45 && orm[i][1] < 220));
        assert_eq!(solid.iter().any(|&i| orm[i][2] > 200), layer == 2);
        let last_alpha = color[start + stride - 1][3];
        assert!((1..255).contains(&last_alpha));
    }
}
