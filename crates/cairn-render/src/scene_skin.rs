//! Native skin host: a self-contained glTF 2.0 binary, one skinned mesh node.
//! Never apply JOINTS from the asset to the transform-baked static importer.
use crate::next_23_gpu_skin as gpu;
use anyhow::{Context, Result, ensure};
use cairn_scene::{Skeleton, Timeline};
use glam::Mat4;
use std::{collections::HashMap, ops::Range, path::Path};
use wgpu::util::DeviceExt;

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
        let (json, bin) = crate::gltf_import::parse_glb(&bytes)?;
        let doc: serde_json::Value = serde_json::from_slice(&json)?;
        let nodes = doc["nodes"].as_array().context("missing skin nodes")?;
        let mut meshes = nodes.iter().enumerate().filter(|(_, n)| n["mesh"].is_u64());
        let (node, def) = meshes.next().context("missing mesh node")?;
        ensure!(
            meshes.next().is_none() && def["skin"].is_u64(),
            "expected a single skinned mesh node"
        );
        let data = gpu::decode_skin_geometry(&json, &[&bin], node)?;
        ensure!(
            data.mesh.draw_ranges.len() == parts && parts > 0,
            "skin material/primitive order differs from authored geometry"
        );
        let animation = doc["animations"]
            .as_array()
            .filter(|a| !a.is_empty())
            .map(|_| 0);
        let (rig, timeline) =
            cairn_scene::gltf_rig::decode_gltf_skin(&json, &[&bin], data.skin_id, node, animation)?;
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
