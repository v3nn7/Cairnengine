//! Decodes a skin and optional TRS clip from glTF 2.0 JSON and already-resolved buffers.
//! No filesystem/URI reads, renderer dependency, geometry import, or GPU state.
use crate::{
    InterpolationMode, RigNode, RotationTrack, Skeleton, SkeletonAsset, SkinJoint, Timeline,
    Vec3Track, scene_graph_eval::Transform, skeleton::affine,
};
use anyhow::{Context, Result, bail, ensure};
use glam::{Mat4, Quat, Vec3};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Doc {
    asset: Header,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    skins: Vec<Skin>,
    #[serde(default)]
    animations: Vec<Anim>,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default, rename = "bufferViews")]
    views: Vec<View>,
    #[serde(default)]
    buffers: Vec<Buf>,
}
#[derive(Deserialize)]
struct Header {
    version: String,
}
#[derive(Deserialize)]
struct Buf {
    #[serde(rename = "byteLength")]
    length: usize,
}
#[derive(Deserialize)]
struct Node {
    #[serde(default)]
    children: Vec<usize>,
    skin: Option<usize>,
    mesh: Option<usize>,
    matrix: Option<[f32; 16]>,
    translation: Option<[f32; 3]>,
    rotation: Option<[f32; 4]>,
    scale: Option<[f32; 3]>,
}
#[derive(Deserialize)]
struct Skin {
    joints: Vec<usize>,
    #[serde(rename = "inverseBindMatrices")]
    inverse: Option<usize>,
}
#[derive(Deserialize)]
struct Anim {
    channels: Vec<Channel>,
    samplers: Vec<Sampler>,
}
#[derive(Deserialize)]
struct Channel {
    sampler: usize,
    target: Target,
}
#[derive(Deserialize)]
struct Target {
    node: Option<usize>,
    path: String,
}
#[derive(Deserialize)]
struct Sampler {
    input: usize,
    output: usize,
    interpolation: Option<String>,
}
#[derive(Deserialize)]
struct View {
    buffer: usize,
    #[serde(default, rename = "byteOffset")]
    offset: usize,
    #[serde(rename = "byteLength")]
    length: usize,
    #[serde(rename = "byteStride")]
    stride: Option<usize>,
}
#[derive(Deserialize)]
struct Accessor {
    #[serde(rename = "bufferView")]
    view: Option<usize>,
    #[serde(default, rename = "byteOffset")]
    offset: usize,
    #[serde(rename = "componentType")]
    ct: u32,
    #[serde(rename = "type")]
    kind: String,
    count: usize,
    #[serde(default)]
    normalized: bool,
    sparse: Option<serde_json::Value>,
}

impl Doc {
    fn floats<const N: usize>(
        &self,
        id: usize,
        kind: &str,
        data: &[&[u8]],
    ) -> Result<Vec<[f32; N]>> {
        let a = self.accessors.get(id).context("unknown accessor")?;
        ensure!(
            a.ct == 5126 && !a.normalized && a.kind == kind && a.sparse.is_none(),
            "accessor {id}: expected nonsparse FLOAT {kind}"
        );
        ensure!(a.count > 0, "empty accessor {id}");
        let v = self
            .views
            .get(a.view.context("accessor has no view")?)
            .context("unknown bufferView")?;
        let declared = self.buffers.get(v.buffer).context("unknown buffer")?.length;
        let buf = data.get(v.buffer).context("unresolved buffer")?;
        ensure!(buf.len() >= declared, "buffer shorter than declared");
        let view_end = v.offset.checked_add(v.length).context("view overflow")?;
        ensure!(view_end <= declared, "view exceeds declared buffer");
        let view = &buf[v.offset..view_end];
        let stride = v.stride.unwrap_or(N * 4);
        ensure!(
            stride >= N * 4
                && stride % 4 == 0
                && stride <= 252
                && a.offset % 4 == 0
                && v.offset.wrapping_add(a.offset) % 4 == 0,
            "invalid FLOAT accessor layout"
        );
        let len = (a.count - 1)
            .checked_mul(stride)
            .and_then(|n| n.checked_add(N * 4))
            .and_then(|n| n.checked_add(a.offset))
            .context("accessor overflow")?;
        ensure!(len <= view.len(), "accessor exceeds view");
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let at = a.offset + i * stride;
            let mut row = [0.; N];
            for (j, val) in row.iter_mut().enumerate() {
                let b = at + 4 * j;
                *val = f32::from_le_bytes(view[b..b + 4].try_into().unwrap());
                ensure!(val.is_finite(), "non-finite sample in accessor {id}");
            }
            out.push(row);
        }
        Ok(out)
    }
}
/// Source node indices are used as track IDs; one skin/one mesh instance per call.
/// Supports dense float STEP/LINEAR TRS; rejects unsupported CUBICSPLINE and sparse
/// accessors for relevant tracks. Morph weights and tracks unrelated to this skin are skipped.
/// The caller supplies the JSON chunk and the GLB BIN chunk (or resolved .gltf buffers).
pub fn decode_gltf_skin(
    json: &[u8],
    data: &[&[u8]],
    skin_id: usize,
    mesh_node: usize,
    animation: Option<usize>,
) -> Result<(Skeleton, Timeline)> {
    decode_mapped(json, data, skin_id, mesh_node, animation, None)
}

/// Use when node indices must be mapped to new or existing entity IDs in a scene.
/// The mapping is in document node order and must contain distinct IDs.
pub fn decode_gltf_skin_for_scene(
    json: &[u8],
    data: &[&[u8]],
    skin_id: usize,
    mesh_node: usize,
    animation: Option<usize>,
    entity_ids: &[u64],
) -> Result<(Skeleton, Timeline)> {
    decode_mapped(json, data, skin_id, mesh_node, animation, Some(entity_ids))
}
fn decode_mapped(
    json: &[u8],
    data: &[&[u8]],
    skin_id: usize,
    mesh_node: usize,
    animation: Option<usize>,
    mapping: Option<&[u64]>,
) -> Result<(Skeleton, Timeline)> {
    let d: Doc = serde_json::from_slice(json).context("invalid rig JSON")?;
    ensure!(d.asset.version == "2.0", "expected glTF 2.0");
    if let Some(ids) = mapping {
        ensure!(
            ids.len() == d.nodes.len()
                && ids.iter().copied().collect::<HashSet<_>>().len() == ids.len(),
            "invalid scene node-ID mapping"
        );
    }
    let entity = |i: usize| mapping.map_or(i as u64, |ids| ids[i]);
    let skin = d.skins.get(skin_id).context("unknown skin")?;
    let mesh = d.nodes.get(mesh_node).context("unknown mesh node")?;
    ensure!(
        mesh.skin == Some(skin_id) && mesh.mesh.is_some(),
        "mesh node does not reference this skin and a mesh"
    );
    let mut parents = vec![None; d.nodes.len()];
    for (p, n) in d.nodes.iter().enumerate() {
        for &c in &n.children {
            let parent = parents.get_mut(c).context("unknown child node")?;
            ensure!(
                parent.replace(p).is_none(),
                "node has multiple parent edges"
            );
        }
    }
    let mut relevant = HashSet::new();
    for &leaf in std::iter::once(&mesh_node).chain(&skin.joints) {
        let mut next = Some(leaf);
        while let Some(i) = next {
            let parent = *parents.get(i).context("joint index outside document")?;
            if !relevant.insert(i) {
                break;
            }
            next = parent;
        }
    }
    let mut nodes = Vec::new();
    for (i, n) in d
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| relevant.contains(i))
    {
        let rest = if let Some(cols) = n.matrix {
            ensure!(
                n.translation.is_none() && n.rotation.is_none() && n.scale.is_none(),
                "node combines matrix and TRS"
            );
            let m = Mat4::from_cols_array(&cols);
            ensure!(affine(m), "projective node transform");
            let tr = Transform::from_matrix(m);
            let round = tr.to_matrix().to_cols_array();
            ensure!(
                cols.iter()
                    .zip(round)
                    .all(|(&x, y)| (x - y).abs() <= 1e-4 * (1. + x.abs())),
                "node matrix cannot be represented by TRS"
            );
            tr
        } else {
            Transform::from_trs(
                Vec3::from(n.translation.unwrap_or([0.; 3])),
                Quat::from_array(n.rotation.unwrap_or([0., 0., 0., 1.])),
                Vec3::from(n.scale.unwrap_or([1.; 3])),
            )
        };
        nodes.push(RigNode {
            id: entity(i),
            parent: parents[i].map(entity),
            rest,
        });
    }
    let inverse = if let Some(a) = skin.inverse {
        let mats = d.floats::<16>(a, "MAT4", data)?;
        ensure!(
            mats.len() >= skin.joints.len(),
            "too few inverse-bind matrices"
        );
        Some(mats)
    } else {
        None
    };
    let joints = skin
        .joints
        .iter()
        .enumerate()
        .map(|(i, &n)| SkinJoint {
            node: entity(n),
            inverse_bind: inverse
                .as_ref()
                .map_or(Mat4::IDENTITY, |m| Mat4::from_cols_array(&m[i])),
        })
        .collect();
    let rig = SkeletonAsset {
        nodes,
        joints,
        mesh_node: entity(mesh_node),
    }
    .compile()?;
    let mut clip = Timeline {
        duration: 1.,
        ..Timeline::default()
    };
    if let Some(idx) = animation {
        let anim = d.animations.get(idx).context("unknown animation")?;
        let mut last_time = 0_f32;
        // Playback uses the animation's clock, not the last key on this one skin.
        let mut times = HashMap::new();
        for sampler in &anim.samplers {
            if times.contains_key(&sampler.input) {
                continue;
            }
            let ts = d.floats::<1>(sampler.input, "SCALAR", data)?;
            ensure!(
                ts[0][0] >= 0. && ts.windows(2).all(|p| p[0][0] < p[1][0]),
                "non-increasing animation key times"
            );
            last_time = last_time.max(ts.last().unwrap()[0]);
            times.insert(sampler.input, ts);
        }
        for ch in &anim.channels {
            let Some(n) = ch.target.node else { continue };
            if !relevant.contains(&n) || ch.target.path == "weights" {
                continue;
            }
            ensure!(
                d.nodes[n].matrix.is_none(),
                "TRS channel targets matrix-authored node"
            );
            let s = anim.samplers.get(ch.sampler).context("unknown sampler")?;
            let mode = match s.interpolation.as_deref().unwrap_or("LINEAR") {
                "STEP" => InterpolationMode::Step,
                "LINEAR" => InterpolationMode::Linear,
                v => bail!("unsupported skin interpolation {v}"),
            };
            let ts = &times[&s.input];
            match ch.target.path.as_str() {
                "translation" | "scale" => {
                    let values = d.floats::<3>(s.output, "VEC3", data)?;
                    ensure!(values.len() == ts.len(), "TRS key count mismatch");
                    let mut tr = Vec3Track::new(entity(n), mode);
                    for (t, v) in ts.iter().zip(values) {
                        tr.add_keyframe(t[0], Vec3::from(v));
                    }
                    if ch.target.path == "scale" {
                        clip.scale_tracks.push(tr)
                    } else {
                        clip.position_tracks.push(tr)
                    }
                }
                "rotation" => {
                    let values = d.floats::<4>(s.output, "VEC4", data)?;
                    ensure!(values.len() == ts.len(), "rotation key count mismatch");
                    let mut tr = RotationTrack::new(entity(n), mode);
                    for (t, v) in ts.iter().zip(values) {
                        ensure!(
                            tr.add_keyframe(t[0], Quat::from_array(v)),
                            "invalid rotation key"
                        );
                    }
                    clip.rotation_tracks.push(tr)
                }
                v => bail!("unknown animation path {v}"),
            }
        }
        clip.duration = if last_time > 0. { last_time } else { 1. };
        clip.playing = true;
    }
    clip.validate().map_err(anyhow::Error::msg)?;
    Ok((rig, clip))
}
