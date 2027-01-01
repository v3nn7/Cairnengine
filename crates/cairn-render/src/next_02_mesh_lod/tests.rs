use super::*;
use crate::{
    geometry_gen::generate_icosphere,
    gltf_import::{ImportedMesh, MeshPart},
    mesh::Vertex,
};
use cairn_scene::FlyCamera;
use glam::{Mat4, Vec3};
use std::{collections::HashMap, ops::Range, sync::OnceLock};

fn part(indices: Range<u32>) -> MeshPart {
    MeshPart {
        indices,
        material: Default::default(),
        maps: [None; 3],
        normal_scale: 1.0,
        blend: false,
        emission: [0.; 3],
        transmission: [0.; 4],
        cutoff: 0.,
    }
}

fn sphere() -> ImportedMesh {
    let src = generate_icosphere(1.0, 2);
    let vertices = src
        .vertices
        .iter()
        .map(|v| Vertex {
            position: v.position.to_array(),
            normal: v.normal.to_array(),
        })
        .collect();
    ImportedMesh {
        vertices,
        uvs: src.vertices.iter().map(|v| v.uv.to_array()).collect(),
        tangents: vec![[0.; 4]; src.vertices.len()],
        images: HashMap::new(),
        parts: vec![part(0..src.indices.len() as u32)],
        indices: src.indices,
        warnings: vec![],
    }
}

fn ranges() -> &'static LodRanges {
    static LODS: OnceLock<LodRanges> = OnceLock::new();
    LODS.get_or_init(|| IndexLods::cook(&sphere()).unwrap().ranges)
}

#[test]
fn indexed_levels_are_smaller_deterministic_closed_and_outward() {
    let mesh = sphere();
    let lods = IndexLods::cook(&mesh).unwrap();
    assert_eq!(&lods.indices[..mesh.indices.len()], &mesh.indices);
    assert_eq!(lods.indices, IndexLods::cook(&mesh).unwrap().indices);
    assert_eq!(lods.ranges.level_count(), 3);
    assert_eq!(lods.ranges.range(0, 3), None);
    assert_eq!(lods.ranges.range(1, 0), None);
    let mut counts = Vec::new();
    for level in 0..3 {
        let r = lods.ranges.range(0, level).unwrap();
        let indices = &lods.indices[r.start as usize..r.end as usize];
        assert_eq!(indices.len() % 3, 0);
        counts.push(indices.len() / 3);
        let mut edges = HashMap::new();
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            let [pa, pb, pc] = [a, b, c].map(|i| Vec3::from(mesh.vertices[i as usize].position));
            assert!((pb - pa).cross(pc - pa).dot(pa) > 0.0);
            for (x, y) in [(a, b), (b, c), (c, a)] {
                assert!(edges.insert((x, y), ()).is_none());
            }
        }
        assert!(edges.keys().all(|&(a, b)| edges.contains_key(&(b, a))));
    }
    println!("icosphere triangles {counts:?}");
    assert!(counts[0] > counts[1] && counts[1] > counts[2] && counts[2] > 0);
}

#[test]
fn open_part_keeps_its_original_range_even_beside_a_reducible_part() {
    let mut mesh = sphere();
    let start = mesh.indices.len() as u32;
    mesh.indices.extend([0, 1, 2]);
    mesh.parts.push(part(start..start + 3));
    let lods = IndexLods::cook(&mesh).unwrap();
    for level in 0..3 {
        assert_eq!(lods.ranges.range(1, level), Some(start..start + 3));
    }
    mesh.indices = vec![0, 1, 2];
    mesh.parts = vec![part(0..3)];
    let single = IndexLods::cook(&mesh).unwrap();
    assert_eq!(single.ranges.level_count(), 1);
    assert_eq!(single.indices, mesh.indices);
    assert_eq!(single.ranges.range(0, 1), None);
}

#[test]
fn indices_above_u16_survive_and_do_not_cross_materials() {
    let mut mesh = sphere();
    let high = 65536;
    mesh.vertices.splice(0..0, vec![mesh.vertices[0]; high]);
    mesh.uvs.splice(0..0, vec![[0.; 2]; high]);
    mesh.tangents.splice(0..0, vec![[0.; 4]; high]);
    for v in &mut mesh.indices {
        *v += high as u32;
    }
    let lods = IndexLods::cook(&mesh).unwrap();
    assert_eq!(lods.ranges.level_count(), 3);
    assert!(
        lods.indices
            .iter()
            .all(|&i| i >= 65536 && (i as usize) < mesh.vertices.len())
    );
}

#[test]
fn invalid_streams_and_ranges_fail_before_geometry_access() {
    let mut mesh = sphere();
    mesh.indices[3] = u32::MAX;
    assert!(IndexLods::cook(&mesh).is_err());
    let mut mesh = sphere();
    mesh.parts[0].indices.start = 3;
    assert!(IndexLods::cook(&mesh).is_err());
    mesh.parts[0].indices.start = 0;
    mesh.parts[0].indices.end -= 1;
    assert!(IndexLods::cook(&mesh).is_err());
    let mut mesh = sphere();
    mesh.uvs.pop();
    assert!(IndexLods::cook(&mesh).is_err());
    let mut mesh = sphere();
    mesh.vertices[0].position[0] = f32::NAN;
    assert!(IndexLods::cook(&mesh).is_err());
}

fn camera() -> FlyCamera {
    FlyCamera {
        position: Vec3::ZERO,
        pitch: 0.0,
        yaw: -std::f32::consts::FRAC_PI_2,
        fov_y_radians: std::f32::consts::FRAC_PI_2,
        ..Default::default()
    }
}

const BOUNDS: (Vec3, Vec3) = (Vec3::NEG_ONE, Vec3::ONE);

fn model(span: f32) -> Mat4 {
    // At 90 deg vertical FOV the front of this box projects to exactly span.
    Mat4::from_translation(Vec3::NEG_Z * (1.0 + span.recip()))
}

fn sample(view: &mut LodView, span: f32, dt: f32) -> LodChoice {
    view.begin_frame(1, &camera(), [1600, 900], dt)
        .select(42, 9, ranges(), model(span), BOUNDS)
}

fn draws(choice: LodChoice) -> Vec<LodDraw> {
    let draws: Vec<_> = choice.draws().collect();
    let mut next = 0;
    for d in &draws {
        assert!(d.level < 3);
        assert_eq!(d.coverage[0], next);
        assert!(d.coverage[1] > next);
        next = d.coverage[1];
    }
    assert_eq!(next, 256);
    draws
}

#[test]
fn both_hysteresis_bands_hold_in_both_directions() {
    let mut view = LodView::default();
    for (span, expected) in [
        (0.4, 0),
        (0.27, 0),
        (0.259, 1),
        (0.29, 1),
        (0.301, 0),
        (0.15, 1),
        (0.08, 1),
        (0.069, 2),
        (0.10, 2),
        (0.111, 1),
    ] {
        let state = sample(&mut view, span, 1.0);
        assert_eq!(state.target(), expected, "span {span}");
        assert_eq!(state.dominant(), expected);
        assert_eq!(draws(state).len(), 1);
    }
}

#[test]
fn fade_is_continuous_on_reversal_and_redirect() {
    let mut view = LodView::default();
    assert_eq!(sample(&mut view, 0.4, 0.0), LodChoice::FULL);
    let half = sample(&mut view, 0.2, 0.125);
    assert_eq!(
        draws(half),
        vec![
            LodDraw {
                level: 0,
                coverage: [0, 128]
            },
            LodDraw {
                level: 1,
                coverage: [128, 256]
            },
        ]
    );
    let reversal = sample(&mut view, 0.5, 0.0);
    assert_eq!(reversal.target(), 0);
    assert_eq!(draws(reversal), draws(half));
    assert_eq!(draws(sample(&mut view, 0.5, f32::NAN)), draws(half));
    let third = sample(&mut view, 0.03, 0.125);
    assert_eq!(
        draws(third),
        vec![
            LodDraw {
                level: 0,
                coverage: [0, 64]
            },
            LodDraw {
                level: 1,
                coverage: [64, 128]
            },
            LodDraw {
                level: 2,
                coverage: [128, 256]
            },
        ]
    );
    let settled = sample(&mut view, 0.03, 0.125);
    assert_eq!(
        draws(settled),
        vec![LodDraw {
            level: 2,
            coverage: [0, 256]
        }]
    );
}

#[test]
fn camera_switch_asset_swap_or_cut_resamples_without_old_pixels() {
    let mut view = LodView::default();
    sample(&mut view, 0.5, 0.0);
    assert_eq!(draws(sample(&mut view, 0.12, 0.125)).len(), 2);
    let mut frame = view.begin_frame(2, &camera(), [800, 600], 0.0);
    let switched = frame.select(42, 9, ranges(), model(0.04), BOUNDS);
    assert_eq!(
        draws(switched),
        vec![LodDraw {
            level: 2,
            coverage: [0, 256]
        }]
    );
    let mut frame = view.begin_frame(2, &camera(), [800, 600], 0.0);
    assert_eq!(
        frame.select(42, 10, ranges(), model(0.5), BOUNDS),
        LodChoice::FULL
    );
    view.reset();
    assert_eq!(
        view.begin_frame(2, &camera(), [800, 600], 0.0)
            .select(42, 10, ranges(), model(0.04), BOUNDS)
            .dominant(),
        2
    );
}

#[test]
fn projection_mode_changes_snap_but_ortho_zoom_and_fov_animate() {
    let mut view = LodView::default();
    sample(&mut view, 0.2, 0.0);
    let mut cam = camera();
    cam.fov_y_radians = 40.0_f32.to_radians();
    let mut select = |cam: &FlyCamera, distance, dt| {
        view.begin_frame(1, cam, [900, 1200], dt)
            .select(42, 9, ranges(), model(distance), BOUNDS)
    };
    let zoom = select(&cam, 0.2, 0.125);
    assert_eq!(zoom.target(), 0);
    assert_eq!(draws(zoom).len(), 2);
    cam.is_2d = true;
    cam.ortho_half_height = 20.0;
    let ortho = select(&cam, 0.2, 0.0);
    assert_eq!(
        draws(ortho),
        vec![LodDraw {
            level: 2,
            coverage: [0, 256]
        }]
    );
    assert_eq!(select(&cam, 0.5, 0.0), ortho);
    cam.ortho_half_height = 2.0;
    let ortho_zoom = select(&cam, 0.5, 0.125);
    assert_eq!(ortho_zoom.target(), 0);
    assert_eq!(draws(ortho_zoom).len(), 2);
}

#[test]
fn instances_are_independent_and_repeated_passes_do_not_advance_time() {
    let mut view = LodView::default();
    let mut frame = view.begin_frame(1, &camera(), [900, 900], 0.125);
    assert_eq!(
        frame.select(42, 9, ranges(), model(0.5), BOUNDS),
        LodChoice::FULL
    );
    assert_eq!(
        frame
            .select(43, 9, ranges(), model(0.02), BOUNDS)
            .dominant(),
        2
    );
    let mut frame = view.begin_frame(1, &camera(), [900, 900], 0.125);
    let choice = frame.select(42, 9, ranges(), model(0.2), BOUNDS);
    assert_eq!(draws(choice).len(), 2);
    assert_eq!(frame.select(42, 9, ranges(), model(0.2), BOUNDS), choice);
    let mut frame = view.begin_frame(1, &camera(), [900, 900], 0.0);
    assert_eq!(
        frame.select(43, 9, ranges(), model(0.5), BOUNDS),
        LodChoice::FULL
    );
}

#[test]
fn near_plane_nonuniform_scale_and_invalid_data_are_conservative() {
    let mut view = LodView::default();
    let mut frame = view.begin_frame(3, &camera(), [1000, 500], 0.0);
    assert_eq!(
        frame.select(0, 9, ranges(), Mat4::IDENTITY, BOUNDS),
        LodChoice::FULL
    );
    let scaled = model(0.04) * Mat4::from_scale(Vec3::new(-10.0, 0.1, 1.0));
    assert_eq!(
        frame.select(1, 9, ranges(), scaled, BOUNDS),
        LodChoice::FULL
    );
    assert_eq!(
        frame.select(2, 9, ranges(), Mat4::NAN, BOUNDS),
        LodChoice::FULL
    );
    let mut frame = view.begin_frame(3, &camera(), [0, 0], 0.0);
    assert_eq!(
        frame.select(1, 9, ranges(), model(0.03), BOUNDS),
        LodChoice::FULL
    );
}

#[test]
fn coverage_compiles_with_the_forward_shader() {
    let mut source = include_str!("../shader.wgsl").replace("\r\n", "\n");
    // Exercise the exact proposed pipeline interface without modifying the
    // shared shader. Once wired, validate the native entry points directly.
    if !source.contains("cairn_lod_keep(") {
        for (before, after) in [
            (
                "@location(9) tangent: vec4<f32>) -> VertexOutput",
                "@location(9) tangent: vec4<f32>, @location(10) lod_mask: vec2<u32>) -> VertexOutput",
            ),
            (
                "@location(7) tangent: vec4<f32>,",
                "@location(7) tangent: vec4<f32>,\n    @location(8) @interpolate(flat) lod_mask: vec2<u32>,",
            ),
            (
                "out.color = inst.color.rgb;",
                "out.color = inst.color.rgb;\n    out.lod_mask = lod_mask;",
            ),
            (
                "let geo_n = normalize(in.world_normal);",
                "if (!cairn_lod_keep(in.clip_position.xy, in.lod_mask)) { discard; }\n    let geo_n = normalize(in.world_normal);",
            ),
        ] {
            assert!(
                source.contains(before),
                "forward shader changed at {before}"
            );
            source = source.replacen(before, after, 1);
        }
    }
    if !source.contains("fn cairn_lod_keep(") {
        source.push('\n');
        source.push_str(COVERAGE_WGSL);
    }
    crate::validate_wgsl_source(&source, "LOD + forward").unwrap();
    assert_eq!(COVERAGE_LAYOUT.array_stride, 8);
    assert_eq!(COVERAGE_LAYOUT.attributes[0].shader_location, 10);
}

#[test]
fn nonindexed_charts_reduce_without_erasing_uv_seams_or_hard_normals() {
    let source = sphere();
    let mut mesh = sphere();
    mesh.vertices = source
        .indices
        .iter()
        .map(|&i| source.vertices[i as usize])
        .collect();
    mesh.uvs = source
        .indices
        .iter()
        .map(|&i| source.uvs[i as usize])
        .collect();
    mesh.tangents = vec![[0.; 4]; mesh.vertices.len()];
    mesh.indices = (0..mesh.vertices.len() as u32).collect();
    let lods = IndexLods::cook(&mesh).unwrap();
    assert_eq!(lods.ranges.level_count(), 3);
    assert_eq!(&lods.indices[..mesh.indices.len()], &mesh.indices);
    let r = lods.ranges.range(0, 1).unwrap();
    let coarse = &lods.indices[r.start as usize..r.end as usize];
    // At least one untouched triangle must still reference its own original corners.
    assert!(
        coarse
            .as_chunks::<3>()
            .0
            .iter()
            .any(|&[a, b, c]| a % 3 == 0 && b == a + 1 && c == a + 2)
    );

    let mut split = mesh.clone();
    for (i, uv) in split.uvs.iter_mut().enumerate() {
        uv[0] += i as f32 * 2.;
    }
    assert_eq!(IndexLods::cook(&split).unwrap().ranges.level_count(), 1);
    let mut visited = std::collections::HashSet::new();
    for (vertex, &id) in mesh.vertices.iter_mut().zip(&source.indices) {
        if !visited.insert(id) {
            vertex.normal = (-Vec3::from(vertex.normal)).to_array();
        }
    }
    let lods = IndexLods::cook(&mesh).unwrap();
    let r = lods.ranges.range(0, 1).unwrap_or(0..0);
    for face in lods.indices[r.start as usize..r.end as usize]
        .as_chunks::<3>()
        .0
    {
        let [a, b, c] = face.map(|i| Vec3::from(mesh.vertices[i as usize].position));
        let outward = (b - a).cross(c - a).normalize();
        for &i in face {
            // Neither side of a hard edge may take over the normal of the other side.
            let normal = Vec3::from(mesh.vertices[i as usize].normal);
            assert!(normal.dot(outward).abs() > 0.5);
        }
    }
}

/// A box of flat, finely divided sides that share no vertices, like most machine parts.
fn hard_box(n: u32) -> ImportedMesh {
    let mut mesh = sphere();
    (mesh.vertices, mesh.uvs, mesh.indices) = Default::default();
    for (axis, sign) in (0..6).map(|i| (i / 2, if i % 2 == 0 { 1.0 } else { -1.0 })) {
        let mut normal = Vec3::ZERO;
        normal[axis] = sign;
        let (u, v) = normal.any_orthonormal_pair();
        let base = mesh.vertices.len() as u32;
        for i in 0..(n + 1) * (n + 1) {
            let at = [i % (n + 1), i / (n + 1)].map(|k| k as f32 / n as f32 * 2.0 - 1.0);
            mesh.vertices.push(Vertex {
                position: (normal + u * at[0] + v * at[1]).to_array(),
                normal: normal.to_array(),
            });
            mesh.uvs.push([at[0] * 0.01, at[1] * 0.01]);
        }
        for i in (0..n * n).map(|i| base + i / n * (n + 1) + i % n) {
            mesh.indices
                .extend([i, i + 1, i + n + 2, i, i + n + 2, i + n + 1]);
        }
    }
    mesh.tangents = vec![[0.; 4]; mesh.vertices.len()];
    mesh.parts = vec![part(0..mesh.indices.len() as u32)];
    mesh
}

#[test]
fn flat_sides_with_hard_edges_lose_triangles_but_not_their_shape() {
    let mesh = hard_box(12);
    let lods = IndexLods::cook(&mesh).unwrap();
    assert_eq!(lods.ranges.level_count(), 3);
    let counts = [0, 1, 2].map(|i| lods.ranges.range(0, i).unwrap().len() / 3);
    assert!(
        counts[1] <= counts[0] * 6 / 10 && counts[2] <= counts[0] / 4,
        "{counts:?}"
    );
    for level in 1..3 {
        let r = lods.ranges.range(0, level).unwrap();
        let mut area = 0.0;
        for face in lods.indices[r.start as usize..r.end as usize]
            .as_chunks::<3>()
            .0
        {
            let [a, b, c] = face.map(|i| Vec3::from(mesh.vertices[i as usize].position));
            let cross = (b - a).cross(c - a);
            area += cross.length() * 0.5;
            for &i in face {
                let normal = Vec3::from(mesh.vertices[i as usize].normal);
                assert!(normal.dot(cross.normalize()) > 0.99);
            }
        }
        assert!((area - 24.0).abs() < 0.05, "level {level} covers {area}");
    }
}

#[path = "gpu_test.rs"]
mod gpu_test;
#[test]
fn clusters_preserve_material_and_u32_indices_in_worker_cooker() {
    // Deliberately non-reducible disconnected triangles, case which used to
    // cause the LOD worker to discard the result. Include high u32 vertex IDs.
    let mut mesh = ImportedMesh {
        vertices: vec![
            Vertex {
                position: [0.; 3],
                normal: [0., 0., 1.]
            };
            65536
        ],
        indices: Vec::new(),
        uvs: vec![[0.; 2]; 65536],
        tangents: vec![[0.; 4]; 65536],
        images: HashMap::new(),
        parts: Vec::new(),
        warnings: Vec::new(),
    };
    for part_idx in 0..2 {
        let start = mesh.indices.len() as u32;
        for i in 0..2048 {
            let x = if part_idx == 1 || i % 2 == 1 { 50. } else { 0. };
            let y = (i % 64) as f32 * 0.01 - 0.32;
            let z = 0.1 + (i / 64) as f32 * 0.02;
            let base = mesh.vertices.len() as u32;
            for position in [[x, y, z], [x + 0.001, y, z], [x, y + 0.001, z]] {
                mesh.vertices.push(Vertex {
                    position,
                    normal: [0., 0., 1.],
                });
                mesh.uvs.push([0., 0.]);
                mesh.tangents.push([0.; 4]);
            }
            mesh.indices.extend([base, base + 1, base + 2]);
        }
        mesh.parts.push(part(start..mesh.indices.len() as u32));
    }
    let cooked = IndexLods::cook(&mesh).unwrap();
    assert!(cooked.ranges.has_clusters());
    assert_eq!(cooked.ranges.level_count(), 1);
    assert_eq!(&cooked.indices[..mesh.indices.len()], &mesh.indices);
    let slices = cooked
        .ranges
        .visible_cluster_ranges(0, 0, Mat4::IDENTITY, Mat4::IDENTITY)
        .unwrap();
    let mut seen = 0;
    for r in slices {
        for &v in &cooked.indices[r.start as usize..r.end as usize] {
            assert!((65536..65536 + 2048 * 3).contains(&v));
            assert!(mesh.vertices[v as usize].position[0] < 1.);
            seen += 1;
        }
    }
    assert_eq!(seen, 3072);
    assert_eq!(
        cooked
            .ranges
            .visible_cluster_ranges(1, 0, Mat4::IDENTITY, Mat4::IDENTITY),
        Some(vec![])
    );
    assert!(
        cooked
            .ranges
            .visible_cluster_ranges(2, 0, Mat4::IDENTITY, Mat4::IDENTITY)
            .is_none()
    );
}
