use super::*;

#[test]
fn shader_validates() {
    crate::validate_wgsl_source(&source(), "falling leaves").unwrap();
}

#[test]
fn pieces_settle_on_meshes_and_on_open_ground() {
    let (vertices, indices) = crate::mesh::unit_cube_geometry();
    let positions: Vec<Vec3> = vertices.iter().map(|v| Vec3::from(v.position)).collect();
    let indices: Vec<u32> = indices.iter().map(|&i| u32::from(i)).collect();
    let surface = Surface {
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(4., 2., 2.),
            glam::Quat::IDENTITY,
            Vec3::new(0., 1., 0.),
        ),
        positions: &positions,
        indices: &indices,
    };
    let map = height_map(
        Vec3::ZERO,
        Vec3::new(16., 8., 16.),
        |x, _| 0.01 * x,
        &[surface],
    );
    let at = |x: f32, z: f32| {
        let i = |v: f32| ((v / 16. + 0.5) * SIDE as f32) as usize;
        map[i(z) * SIDE as usize + i(x)]
    };
    assert!((at(0., 0.) - 2.).abs() < 1e-4, "{}", at(0., 0.));
    assert!((at(1.9, 0.9) - 2.).abs() < 1e-4);
    assert!((at(5., 0.) - 0.05).abs() < 0.002);
    assert!(at(0., 1.5).abs() < 0.002);
}
