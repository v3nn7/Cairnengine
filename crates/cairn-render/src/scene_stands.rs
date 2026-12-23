use super::GpuMesh;
use crate::{
    instancing::{BatchKey, CullingFrustum, RenderQueue},
    mesh::InstanceRaw,
    next_12_foliage_instances as f,
};
use cairn_scene::Scene;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};
pub(super) struct Stands {
    pub pipe: f::FoliageRenderer,
    pub tile_groups: Vec<wgpu::BindGroup>,
    pub authored: HashSet<u64>,
    paths: Vec<String>,
    chunks: Vec<f::FoliageChunk>,
    key: Option<u64>,
}
impl Stands {
    pub fn new(
        d: &wgpu::Device,
        pipe: f::FoliageRenderer,
        cascades: &crate::scene_cascades::SceneCascades,
    ) -> Self {
        let tile_groups = cascades
            .cameras()
            .map(|b| pipe.camera_binding(d, b))
            .collect();
        Self {
            tile_groups,
            pipe,
            authored: Default::default(),
            paths: Vec::new(),
            chunks: Vec::new(),
            key: None,
        }
    }
    pub fn refresh(
        &mut self,
        d: &wgpu::Device,
        s: &Scene,
        meshes: &HashMap<String, Option<GpuMesh>>,
        epoch: u64,
    ) {
        let mut h = DefaultHasher::new();
        epoch.hash(&mut h);
        let mut placements = Vec::new();
        for e in s.entities.iter().filter(|e| {
            e.has_mesh_renderer
                && e.tag.eq_ignore_ascii_case("Foliage")
                && s.is_effectively_visible(e.id)
        }) {
            let Some(path) = e.mesh_path.as_ref().map(|p| p.trim()) else {
                continue;
            };
            let Some(Some(mesh)) = meshes.get(path) else {
                continue;
            };
            let Some((lo, hi)) = mesh.bounds else {
                continue;
            };
            if hi.y - lo.y <= 1e-4 {
                continue;
            }
            let m = s.world_matrix(e.id);
            if !m.is_finite() || m.determinant().abs() < 1e-6 {
                continue;
            }
            e.id.hash(&mut h);
            path.hash(&mut h);
            m.to_cols_array().map(f32::to_bits).hash(&mut h);
            e.color.map(f32::to_bits).hash(&mut h);
            e.ao.to_bits().hash(&mut h);
            placements.push((e, m, path, mesh, lo, hi));
        }
        let key = h.finish();
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.paths.clear();
        self.chunks.clear();
        self.authored.clear();
        let mut cells = BTreeMap::<(i32, i32), Vec<f::Placement>>::new();
        let mut paths = HashMap::<String, u32>::new();
        for (e, m, path, mesh, lo, hi) in placements {
            let id = *paths.entry(path.into()).or_insert_with(|| {
                let i = self.paths.len() as u32;
                self.paths.push(path.into());
                i
            });
            let pos = m.w_axis;
            let cell = ((pos.x / 16.).floor() as i32, (pos.z / 16.).floor() as i32);
            let phase = ((e.id.wrapping_mul(11400714819323198485) >> 40) as f32) / 16777216.;
            for (i, p) in mesh.parts.iter().enumerate() {
                let c = p.material.base_color_factor;
                let raw = InstanceRaw {
                    model: m.to_cols_array_2d(),
                    color: [c[0] * e.color[0], c[1] * e.color[1], c[2] * e.color[2], 1.],
                    pbr: [
                        p.material.roughness_factor,
                        p.material.metallic_factor,
                        e.ao,
                        0.,
                    ],
                };
                cells.entry(cell).or_default().push(f::Placement {
                    key: BatchKey {
                        queue: RenderQueue::Opaque,
                        mesh_id: id,
                        material_id: i as u32,
                        lod: 0,
                    },
                    instance: raw,
                    min: lo,
                    max: hi,
                    phase,
                    flexibility: 0.72,
                });
            }
            self.authored.insert(e.id);
        }
        for items in cells.into_values() {
            match f::FoliageChunk::upload(d, items) {
                Ok(Some(c)) => self.chunks.push(c),
                Ok(None) => {}
                Err(e) => {
                    self.chunks.clear();
                    self.authored.clear();
                    log::warn!("Foliage fallback: {e:#}");
                    return;
                }
            }
        }
    }
    pub fn draw(
        &self,
        p: &mut wgpu::RenderPass<'_>,
        kind: f::FoliagePass<'_>,
        vp: glam::Mat4,
        meshes: &HashMap<String, Option<GpuMesh>>,
    ) {
        self.pipe.draw(
            p,
            kind,
            &CullingFrustum::from_view_proj(vp),
            &self.chunks,
            |k| {
                let m = meshes.get(self.paths.get(k.mesh_id as usize)?)?.as_ref()?;
                let i = k.material_id as usize;
                Some(f::FoliageMesh {
                    vertices: &m.vertex_buffer,
                    indices: &m.index_buffer,
                    index_format: wgpu::IndexFormat::Uint32,
                    range: m.parts.get(i)?.indices.clone(),
                    uv_tangents: &m.uv,
                    material: m.bindings.get(i)?,
                })
            },
        );
    }
}
