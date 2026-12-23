//! Standalone glTF 2.0 binary export of the same cooked geometry used by TerrainRuntime.
//! Native Cairn asset import reads this format; no renderer dependency or staging OBJ involved.

use crate::voxel_chunk::VoxelId;
use crate::voxel_runtime::TerrainRuntime;
use crate::voxel_terrain::{GRASS, SOIL, STONE};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, Write},
};

const LIMIT: usize = 64 * 1024 * 1024;
fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}
#[must_use]
pub fn terrain_color(id: VoxelId) -> [f32; 4] {
    match id {
        GRASS => [0.14, 0.27, 0.09, 1.],
        SOIL => [0.29, 0.16, 0.08, 1.],
        STONE => [0.31, 0.34, 0.36, 1.],
        _ => [0.49, 0.45, 0.43, 1.],
    }
}
/// Exports the current (already cooked) visible chunk meshes. Positions are relative to a
/// user-supplied anchor in world **cells** so a far-from-origin region can be imported accurately.
/// Pass an RGBA **linear** palette callback. Fails before writing on invalid input/oversize payload.
/// Treat this as an explicit asset export, not a per-frame runtime upload.
pub fn write_glb<W: Write>(
    world: &TerrainRuntime,
    anchor: [i32; 3],
    mut color: impl FnMut(VoxelId) -> [f32; 4],
    mut output: W,
) -> io::Result<()> {
    let chunks: Vec<_> = world
        .chunks()
        .filter(|c| !c.surface.indices.is_empty())
        .collect();
    if chunks.is_empty() {
        return Err(bad("no cooked visible voxel faces"));
    }
    let mut budget = 0usize;
    for c in &chunks {
        let m = &c.surface;
        budget = budget
            .saturating_add(m.vertices.len().saturating_mul(32))
            .saturating_add(m.indices.len().saturating_mul(4))
            .saturating_add(m.draws.len().saturating_mul(1024))
            .saturating_add(2048);
    }
    if budget > LIMIT {
        return Err(bad(
            "GLB preview exceeds 64 MiB export budget; choose a smaller window",
        ));
    }
    let mut bin = Vec::<u8>::new();
    let mut views = Vec::<Value>::new();
    let mut acc = Vec::<Value>::new();
    let mut nodes = Vec::<Value>::new();
    let mut meshes = Vec::<Value>::new();
    let mut materials = Vec::<Value>::new();
    let mut slots = BTreeMap::new();
    for c in chunks {
        let m = &c.surface;
        let vb = bin.len();
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for v in &m.vertices {
            for i in 0..3 {
                lo[i] = lo[i].min(v.position[i]);
                hi[i] = hi[i].max(v.position[i]);
            }
            for f in v.position.into_iter().chain(v.normal).chain(v.uv) {
                bin.extend(f.to_le_bytes());
            }
        }
        let view = views.len();
        views.push(json!({"buffer":0,"byteOffset":vb,"byteLength":bin.len()-vb,"byteStride":32,"target":34962}));
        let pos = acc.len();
        acc.push(json!({"bufferView":view,"byteOffset":0,"componentType":5126,"count":m.vertices.len(),"type":"VEC3","min":lo,"max":hi}));
        acc.push(json!({"bufferView":view,"byteOffset":12,"componentType":5126,"count":m.vertices.len(),"type":"VEC3"}));
        acc.push(json!({"bufferView":view,"byteOffset":24,"componentType":5126,"count":m.vertices.len(),"type":"VEC2"}));
        let ib = bin.len();
        for &i in &m.indices {
            bin.extend(i.to_le_bytes());
        }
        let iv = views.len();
        views.push(json!({"buffer":0,"byteOffset":ib,"byteLength":bin.len()-ib,"target":34963}));
        let mut prims = Vec::new();
        for d in &m.draws {
            let mat = if let Some(&v) = slots.get(&d.material) {
                v
            } else {
                let rgba = color(d.material);
                if !rgba
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
                {
                    return Err(bad("invalid palette color"));
                }
                let i = materials.len();
                materials.push(json!({"name":format!("voxel_{}",d.material),"pbrMetallicRoughness":{"baseColorFactor":rgba,"metallicFactor":0.0,"roughnessFactor":1.0}}));
                slots.insert(d.material, i);
                i
            };
            let ix = acc.len();
            acc.push(json!({"bufferView":iv,"byteOffset":d.first_index*4,"componentType":5125,"count":d.index_count,"type":"SCALAR"}));
            prims.push(json!({"attributes":{"POSITION":pos,"NORMAL":pos+1,"TEXCOORD_0":pos+2},"indices":ix,"material":mat,"mode":4}));
        }
        let name = format!("chunk_{}_{}_{}", c.coord[0], c.coord[1], c.coord[2]);
        let translation: [f64; 3] =
            std::array::from_fn(|i| f64::from(c.origin[i]) - f64::from(anchor[i]));
        nodes.push(json!({"name":name,"mesh":meshes.len(),"translation":translation}));
        meshes.push(json!({"primitives":prims}));
    }
    let scene_nodes: Vec<_> = (0..nodes.len()).collect();
    let doc = json!({"asset":{"version":"2.0","generator":"Cairn TerrainRuntime"},"scene":0,"scenes":[{"nodes":scene_nodes}],"nodes":nodes,"meshes":meshes,"materials":materials,"accessors":acc,"bufferViews":views,"buffers":[{"byteLength":bin.len()}]});
    let mut data = serde_json::to_vec(&doc).map_err(io::Error::other)?;
    while data.len() % 4 != 0 {
        data.push(b' ');
    }
    let total = 12 + 8 + data.len() + 8 + bin.len();
    if total > LIMIT {
        return Err(bad("GLB too large"));
    }
    output.write_all(b"glTF")?;
    output.write_all(&2u32.to_le_bytes())?;
    output.write_all(&(total as u32).to_le_bytes())?;
    output.write_all(&(data.len() as u32).to_le_bytes())?;
    output.write_all(b"JSON")?;
    output.write_all(&data)?;
    output.write_all(&(bin.len() as u32).to_le_bytes())?;
    output.write_all(b"BIN\0")?;
    output.write_all(&bin)
}
