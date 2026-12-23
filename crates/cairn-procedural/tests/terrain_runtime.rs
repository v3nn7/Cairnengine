use cairn_procedural::{
    voxel_chunk::{AIR_ID, CHUNK_SIZE as N},
    voxel_glb::{terrain_color, write_glb},
    voxel_runtime::TerrainRuntime,
};
use std::collections::BTreeSet;
fn settle(w: &mut TerrainRuntime, p: [i32; 3], h: u8, v: u8) {
    loop {
        let d = w.tick(p, h, v, 5, 3).unwrap();
        assert!(d.replaced.len() <= 3);
        if d.stream_remaining == 0 && d.cook_remaining == 0 {
            break;
        }
    }
}
fn verify(w: &TerrainRuntime) {
    for c in w.chunks() {
        let dense = w.world().chunk(c.coord).unwrap().as_slice();
        let mut occupancy = [false; N * N * N];
        for b in &c.colliders {
            for i in 0..3 {
                assert!(b.min[i] < b.max[i] && usize::from(b.max[i]) <= N);
                assert_eq!(b.center()[i] - b.size()[i] * 0.5, f32::from(b.min[i]));
            }
            for y in b.min[1]..b.max[1] {
                for z in b.min[2]..b.max[2] {
                    for x in b.min[0]..b.max[0] {
                        let occupied =
                            &mut occupancy[x as usize + N * (z as usize + N * y as usize)];
                        assert!(!*occupied, "overlapping colliders");
                        *occupied = true;
                    }
                }
            }
        }
        for (&airflag, &mat) in occupancy.iter().zip(dense) {
            assert_eq!(airflag, mat != AIR_ID);
        }
        let expected: BTreeSet<_> = w
            .world()
            .mesh(c.coord)
            .unwrap()
            .iter()
            .map(|q| (q.cell, q.dir.normal(), q.voxel))
            .collect();
        let mut actual = BTreeSet::new();
        let m = &c.surface;
        let mut next = 0;
        for draw in &m.draws {
            assert_eq!(draw.first_index, next);
            next += draw.index_count;
            for rect in m.indices[draw.first_index as usize..next as usize]
                .as_chunks::<6>()
                .0
            {
                assert_eq!(rect[0], rect[3]);
                assert_eq!(rect[2], rect[4]);
                let vertices = [rect[0], rect[1], rect[2], rect[5]].map(|i| m.vertices[i as usize]);
                let v = vertices.map(|v| glam::Vec3::from_array(v.position));
                let n = vertices[0].normal;
                assert!(
                    (v[1] - v[0])
                        .cross(v[2] - v[0])
                        .dot(glam::Vec3::from_array(n))
                        > 0.
                );
                assert!(
                    (v[2] - v[0])
                        .cross(v[3] - v[0])
                        .dot(glam::Vec3::from_array(n))
                        > 0.
                );
                assert_eq!((v[1] - v[0]).length(), vertices[1].uv[0]);
                assert_eq!((v[3] - v[0]).length(), vertices[3].uv[1]);
                let a = n.iter().position(|k| *k != 0.).unwrap();
                let u = (a + 1) % 3;
                let b = (a + 2) % 3;
                let lo: [u8; 3] = std::array::from_fn(|i| {
                    vertices.iter().map(|v| v.position[i] as u8).min().unwrap()
                });
                let hi: [u8; 3] = std::array::from_fn(|i| {
                    vertices.iter().map(|v| v.position[i] as u8).max().unwrap()
                });
                for bu in lo[u]..hi[u] {
                    for bv in lo[b]..hi[b] {
                        let mut cell = lo;
                        cell[u] = bu;
                        cell[b] = bv;
                        if n[a] > 0. {
                            cell[a] -= 1;
                        }
                        assert!(
                            actual.insert((cell, n.map(|x| x as i32), draw.material)),
                            "overlapping face"
                        );
                    }
                }
            }
        }
        assert_eq!(next as usize, m.indices.len());
        assert_eq!(expected, actual);
    }
}
#[test]
fn full_chunk_becomes_twelve_triangles_and_one_box_then_dig_updates_them_together() {
    let mut w = TerrainRuntime::new(1);
    let p = [0, -10, 0];
    settle(&mut w, p, 0, 0);
    let initial = w.chunk(p).unwrap();
    assert_eq!(initial.surface.indices.len() / 3, 12);
    assert_eq!(initial.colliders.len(), 1);
    assert_eq!(initial.colliders[0].size(), [16.; 3]);
    let version = initial.version;
    assert!(w.set_voxel([5, -155, 5], AIR_ID));
    let idle = w.tick(p, 0, 0, 0, 0).unwrap();
    assert!(idle.replaced.is_empty());
    assert_eq!(idle.cook_remaining, 1);
    assert_eq!(w.chunk(p).unwrap().version, version);
    let d = w.tick(p, 0, 0, 0, 1).unwrap();
    assert_eq!(d.replaced.len(), 1);
    assert!(d.replaced[0].version > version);
    assert_eq!(d.replaced[0].surface.indices.len() / 3, 24);
    verify(&w);
    assert!(w.tick(p, 0, 0, 0, 1).unwrap().replaced.is_empty());
}
#[test]
fn streamed_seams_materials_and_checkerboard_exactly_match_reference_surfaces_and_volume() {
    let mut w = TerrainRuntime::new(42);
    let p = [0, 1, 0];
    settle(&mut w, p, 1, 0);
    for x in 14..=17 {
        for z in 0..8 {
            for y in 17..32 {
                w.set_voxel([x, y, z], if (x + y + z) % 2 == 0 { 93 } else { AIR_ID });
            }
        }
    }
    settle(&mut w, p, 1, 0);
    verify(&w);
    let d = w.tick([100, 0, 0], 0, 0, 1, 0).unwrap();
    assert_eq!(d.removed.len(), 1);
    assert!(w.chunk(d.removed[0]).is_none());
}
#[test]
fn glb_uses_valid_draw_ranges_normals_uvs_and_relative_chunk_transforms() {
    let mut w = TerrainRuntime::new(42);
    let f = [1000000, 1, -1000000];
    settle(&mut w, f, 1, 1);
    let anchor = f.map(|n| n * 16);
    let mut bytes = Vec::new();
    write_glb(&w, anchor, terrain_color, &mut bytes).unwrap();
    let word = |a: usize| u32::from_le_bytes(bytes[a..a + 4].try_into().unwrap()) as usize;
    assert_eq!(&bytes[0..4], b"glTF");
    assert_eq!(word(4), 2);
    assert_eq!(word(8), bytes.len());
    let json_len = word(12);
    assert_eq!(&bytes[16..20], b"JSON");
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let b = 20 + json_len;
    assert_eq!(&bytes[b + 4..b + 8], b"BIN\0");
    let blob = &bytes[b + 8..];
    assert_eq!(word(b), blob.len());
    let visible: Vec<_> = w
        .chunks()
        .filter(|c| !c.surface.indices.is_empty())
        .collect();
    assert!(!visible.is_empty());
    assert_eq!(json["nodes"].as_array().unwrap().len(), visible.len());
    let idx = |j: &serde_json::Value| j.as_u64().unwrap() as usize;
    for (i, c) in visible.iter().enumerate() {
        for ax in 0..3 {
            assert_eq!(
                json["nodes"][i]["translation"][ax].as_f64().unwrap(),
                f64::from(c.origin[ax]) - f64::from(anchor[ax])
            );
        }
        let prims = json["meshes"][i]["primitives"].as_array().unwrap();
        assert_eq!(prims.len(), c.surface.draws.len());
        for (pr, draw) in prims.iter().zip(&c.surface.draws) {
            let get = |j: &serde_json::Value| &json["accessors"][idx(j)];
            let id = get(&pr["indices"]);
            assert_eq!(idx(&id["componentType"]), 5125);
            assert_eq!(idx(&id["count"]), draw.index_count as usize);
            let view = &json["bufferViews"][idx(&id["bufferView"])];
            let start = idx(&view["byteOffset"]) + idx(&id["byteOffset"]);
            for (j, chunk) in blob[start..start + draw.index_count as usize * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                assert_eq!(
                    u32::from_le_bytes(*chunk),
                    c.surface.indices[draw.first_index as usize + j]
                );
            }
            for (key, offset) in [("POSITION", 0), ("NORMAL", 12), ("TEXCOORD_0", 24)] {
                let a = get(&pr["attributes"][key]);
                assert_eq!(idx(&a["byteOffset"]), offset);
                assert_eq!(idx(&a["count"]), c.surface.vertices.len());
            }
        }
    }
    let mut out = Vec::new();
    assert!(write_glb(&w, anchor, |_| [f32::NAN; 4], &mut out).is_err());
    assert!(out.is_empty());
    assert!(write_glb(&TerrainRuntime::new(42), anchor, terrain_color, &mut out).is_err());
}
