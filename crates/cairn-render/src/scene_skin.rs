//! Native skin host: a self-contained glTF 2.0 binary, one skinned mesh node.
//! Never apply JOINTS from the asset to the transform-baked static importer.
use crate::next_23_gpu_skin as gpu;
use anyhow::{Context, Result, ensure};
use cairn_scene::{Skeleton, Timeline};
use glam::Mat4;
use std::{collections::HashMap, ops::Range, path::Path};
use wgpu::util::DeviceExt;

/// CPU compatibility information for the existing first-clip skeletal rendering route.
#[derive(Clone, Copy, Debug)]
pub struct EmbeddedSkinClip {
    pub clip_count: usize,
    pub duration_seconds: f32,
}
struct DecodedSkin {
    rig: Skeleton,
    timeline: Timeline,
    geometry: gpu::SkinGeometry,
    clip_count: usize,
    embedded: bool,
}
fn decode_embedded_skin(bytes: &[u8], parts: usize) -> Result<DecodedSkin> {
    let (json, bin) = crate::gltf_import::parse_glb(bytes)?;
    let doc: serde_json::Value = serde_json::from_slice(&json)?;
    let nodes = doc["nodes"].as_array().context("missing skin nodes")?;
    let mut meshes = nodes.iter().enumerate().filter(|(_, n)| n["mesh"].is_u64());
    let (node, def) = meshes.next().context("missing mesh node")?;
    ensure!(
        meshes.next().is_none() && def["skin"].is_u64(),
        "expected a single skinned mesh node"
    );
    let geometry = gpu::decode_skin_geometry(&json, &[&bin], node)?;
    ensure!(
        geometry.mesh.draw_ranges.len() == parts && parts > 0,
        "skin material/primitive order differs from authored geometry"
    );
    let clip_count = doc["animations"].as_array().map_or(0, Vec::len);
    let animation = (clip_count > 0).then_some(0);
    let (rig, timeline) =
        cairn_scene::gltf_rig::decode_gltf_skin(&json, &[&bin], geometry.skin_id, node, animation)?;
    let embedded = doc["buffers"]
        .as_array()
        .is_some_and(|buffers| buffers.len() == 1 && buffers[0].get("uri").is_none());
    Ok(DecodedSkin {
        rig,
        timeline,
        geometry,
        clip_count,
        embedded,
    })
}
/// The caller must validate static geometry and materials before passing its part count.
/// Reject unsupported content instead of creating an entity that claims to animate.
/// Actual GPU buffer/dispatch limits still need checking by the native renderer.
pub fn inspect_embedded_skin_clip(bytes: &[u8], parts: usize) -> Result<EmbeddedSkinClip> {
    let decoded = decode_embedded_skin(bytes, parts)?;
    ensure!(decoded.embedded, "scene skin requires a self-contained GLB");
    ensure!(decoded.clip_count > 0, "GLB has no animation clips");
    ensure!(
        !decoded.timeline.position_tracks.is_empty()
            || !decoded.timeline.rotation_tracks.is_empty()
            || !decoded.timeline.scale_tracks.is_empty(),
        "first clip contains no supported skeletal TRS channels"
    );
    let count = decoded.rig.joint_count();
    crate::skinning::validate_bone_count(count)?;
    ensure!(count > 0, "empty skin palette");
    ensure!(
        decoded.geometry.mesh.vertices.len() == decoded.geometry.influences.len(),
        "skin attribute count mismatch"
    );
    for (vertex, influence) in decoded
        .geometry
        .mesh
        .vertices
        .iter()
        .zip(&decoded.geometry.influences)
    {
        crate::skinning::validate_skin_influence(&influence.joints, &influence.weights, count)?;
        ensure!(
            influence.weights.iter().sum::<f32>().is_finite(),
            "weight sum overflow"
        );
        let length = glam::Vec3::from(vertex.normal).length_squared();
        ensure!(
            vertex
                .position
                .iter()
                .chain(&vertex.uv)
                .chain(&vertex.tangent)
                .all(|x| x.is_finite())
                && length.is_finite()
                && length > 1e-20,
            "invalid bind-pose vertex or normal"
        );
    }
    let mut sampler = decoded.rig.bind_clip(&decoded.timeline)?;
    sampler.sample_at(0.)?;
    Ok(EmbeddedSkinClip {
        clip_count: decoded.clip_count,
        duration_seconds: decoded.timeline.duration,
    })
}

pub(crate) struct SceneSkin {
    rig: Skeleton,
    timeline: Timeline,
    mesh: gpu::SkinMesh,
    poses: HashMap<u64, gpu::SkinInstance>,
    pub indices: wgpu::Buffer,
    pub ranges: Vec<Range<u32>>,
}
impl SceneSkin {
    pub fn load(
        device: &wgpu::Device,
        pipeline: &gpu::SkinPipeline,
        path: &Path,
        parts: usize,
    ) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        let DecodedSkin {
            rig,
            timeline,
            geometry: data,
            ..
        } = decode_embedded_skin(&bytes, parts)?;
        let mesh = pipeline.upload(&rig, &data.mesh.vertices, &data.influences)?;
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn animated mesh indices"),
            contents: bytemuck::cast_slice(&data.mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let ranges = data
            .mesh
            .draw_ranges
            .iter()
            .map(|r| r.first_index..r.first_index + r.index_count)
            .collect();
        Ok(Self {
            rig,
            timeline,
            mesh,
            poses: HashMap::new(),
            indices,
            ranges,
        })
    }
    pub fn remove_stale(&mut self, active: &std::collections::HashSet<u64>) {
        self.poses.retain(|id, _| active.contains(id));
    }
    pub fn sample(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        id: u64,
        time: f64,
    ) -> Result<(wgpu::Buffer, wgpu::Buffer, Mat4)> {
        let t = time.rem_euclid(self.timeline.duration as f64) as f32;
        let mut sampler = self.rig.bind_clip(&self.timeline)?;
        let pose = self
            .poses
            .entry(id)
            .or_insert_with(|| self.mesh.instantiate());
        let streams = pose.encode(queue, encoder, sampler.sample_at(t)?)?;
        Ok((
            streams.vertices.clone(),
            streams.uv.clone(),
            sampler.sampled_mesh_world(),
        ))
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;
    const JSON: &[u8] = include_bytes!("../../cairn-scene/examples/joint_palette.gltf");
    const BIN: &[u8] = include_bytes!("../../cairn-scene/examples/joint_palette.bin");
    // Package only the repository's existing neutral two-joint test triangle.
    fn fixture(mut edit: impl FnMut(&mut serde_json::Value)) -> Vec<u8> {
        let mut doc: serde_json::Value = serde_json::from_slice(JSON).unwrap();
        doc["buffers"][0].as_object_mut().unwrap().remove("uri");
        edit(&mut doc);
        let mut json = serde_json::to_vec(&doc).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bin = BIN.to_vec();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let total = 12 + 8 + json.len() + 8 + bin.len();
        let mut glb = b"glTF".to_vec();
        glb.extend(2u32.to_le_bytes());
        glb.extend((total as u32).to_le_bytes());
        glb.extend((json.len() as u32).to_le_bytes());
        glb.extend(b"JSON");
        glb.extend(json);
        glb.extend((bin.len() as u32).to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend(bin);
        glb
    }

    #[test]
    fn supported_neutral_glb_has_sampleable_first_clip() {
        let bytes = fixture(|_| {});
        let static_mesh = crate::gltf_import::import_gltf_bytes(&bytes, None).unwrap();
        let info = inspect_embedded_skin_clip(&bytes, static_mesh.parts.len()).unwrap();
        assert_eq!(info.clip_count, 1);
        assert!(info.duration_seconds > 0.);
        let decoded = decode_embedded_skin(&bytes, static_mesh.parts.len()).unwrap();
        let mut sampler = decoded.rig.bind_clip(&decoded.timeline).unwrap();
        let rest = sampler.sample_at(0.).unwrap().to_vec();
        let moved = sampler.sample_at(info.duration_seconds).unwrap();
        assert_eq!(rest.len(), 2);
        assert!(rest.iter().zip(moved).any(|(a, b)| *a != *b));
    }

    #[test]
    fn nonanimated_and_unsupported_assets_do_not_opt_in() {
        let no_clips = fixture(|d| {
            d.as_object_mut().unwrap().remove("animations");
        });
        let static_mesh = crate::gltf_import::import_gltf_bytes(&no_clips, None).unwrap();
        assert!(inspect_embedded_skin_clip(&no_clips, static_mesh.parts.len()).is_err());
        let unsupported = fixture(|d| {
            d["animations"][0]["samplers"][0]["interpolation"] = serde_json::json!("CUBICSPLINE");
        });
        assert!(inspect_embedded_skin_clip(&unsupported, static_mesh.parts.len()).is_err());
        let unskinned = fixture(|d| {
            d["nodes"][0].as_object_mut().unwrap().remove("skin");
        });
        assert!(inspect_embedded_skin_clip(&unskinned, static_mesh.parts.len()).is_err());
        let valid = fixture(|_| {});
        assert!(inspect_embedded_skin_clip(&valid, 0).is_err());
        assert!(inspect_embedded_skin_clip(b"invalid", 1).is_err());
    }
}
