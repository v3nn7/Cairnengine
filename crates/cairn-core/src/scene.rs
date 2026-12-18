use anyhow::{Context, Result};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeshKind {
    Cube,
    Plane,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub id: u64,
    pub name: String,
    pub position: Vec3,
    /// Euler angles in degrees (X, Y, Z).
    pub rotation_deg: Vec3,
    pub scale: Vec3,
    pub color: [f32; 3],
    pub mesh: MeshKind,
    pub visible: bool,
}

impl Entity {
    pub fn model_matrix(&self) -> Mat4 {
        let rot = Quat::from_euler(
            EulerRot::YXZ,
            self.rotation_deg.y.to_radians(),
            self.rotation_deg.x.to_radians(),
            self.rotation_deg.z.to_radians(),
        );
        Mat4::from_scale_rotation_translation(self.scale, rot, self.position)
    }
}

fn default_sky_color() -> [f32; 3] {
    [0.06, 0.075, 0.095]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub entities: Vec<Entity>,
    pub sun_direction: Vec3,
    pub sun_color: [f32; 3],
    pub ambient_color: [f32; 3],
    #[serde(default = "default_sky_color")]
    pub sky_color: [f32; 3],
    next_id: u64,
}

impl Default for Scene {
    fn default() -> Self {
        Self::default_demo()
    }
}

impl Scene {
    pub fn default_demo() -> Self {
        Self {
            name: "Main Scene".to_string(),
            sun_direction: Vec3::new(-0.5, -1.0, -0.35).normalize(),
            sun_color: [1.0, 0.96, 0.90],
            ambient_color: [0.14, 0.17, 0.22],
            sky_color: default_sky_color(),
            next_id: 6,
            entities: vec![
                Entity {
                    id: 1,
                    name: "Ground Plane".to_string(),
                    position: Vec3::new(0.0, -0.05, 0.0),
                    rotation_deg: Vec3::ZERO,
                    scale: Vec3::new(16.0, 0.1, 16.0),
                    color: [0.22, 0.24, 0.27],
                    mesh: MeshKind::Plane,
                    visible: true,
                },
                Entity {
                    id: 2,
                    name: "Cairn Base".to_string(),
                    position: Vec3::new(0.0, 0.45, 0.0),
                    rotation_deg: Vec3::new(0.0, 12.0, 0.0),
                    scale: Vec3::new(2.2, 0.9, 2.2),
                    color: [0.55, 0.57, 0.60],
                    mesh: MeshKind::Cube,
                    visible: true,
                },
                Entity {
                    id: 3,
                    name: "Cairn Midstone".to_string(),
                    position: Vec3::new(0.0, 1.35, 0.0),
                    rotation_deg: Vec3::new(0.0, 35.0, 0.0),
                    scale: Vec3::new(1.4, 0.85, 1.4),
                    color: [0.68, 0.70, 0.73],
                    mesh: MeshKind::Cube,
                    visible: true,
                },
                Entity {
                    id: 4,
                    name: "Cairn Capstone".to_string(),
                    position: Vec3::new(0.0, 2.12, 0.0),
                    rotation_deg: Vec3::new(0.0, -18.0, 0.0),
                    scale: Vec3::new(0.75, 0.65, 0.75),
                    color: [0.88, 0.58, 0.28],
                    mesh: MeshKind::Cube,
                    visible: true,
                },
                Entity {
                    id: 5,
                    name: "Accent Monolith".to_string(),
                    position: Vec3::new(-3.2, 1.0, -2.0),
                    rotation_deg: Vec3::new(0.0, 25.0, 0.0),
                    scale: Vec3::new(0.9, 2.0, 0.9),
                    color: [0.30, 0.56, 0.78],
                    mesh: MeshKind::Cube,
                    visible: true,
                },
            ],
        }
    }

    pub fn add_cube(&mut self, name: impl Into<String>, position: Vec3) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.entities.push(Entity {
            id,
            name: name.into(),
            position,
            rotation_deg: Vec3::ZERO,
            scale: Vec3::ONE,
            color: [0.75, 0.75, 0.78],
            mesh: MeshKind::Cube,
            visible: true,
        });
        id
    }

    /// Spawns a balanced procedural stack of tapered, rotated cairn stones at `base_xz`
    /// and returns the ID of the top capstone.
    pub fn spawn_procedural_cairn(&mut self, base_x: f32, base_z: f32, seed: u64) -> u64 {
        let layers = 5usize;
        let mut current_y = 0.0f32;
        let mut last_id = 0u64;
        let mut rng = seed.wrapping_mul(6364136223846793005).wrapping_add(1);

        let palette = [
            [0.42, 0.45, 0.49],
            [0.54, 0.56, 0.60],
            [0.64, 0.66, 0.69],
            [0.72, 0.68, 0.62],
            [0.86, 0.56, 0.27],
        ];

        for (i, &stone_color) in palette.iter().enumerate().take(layers) {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let t = i as f32 / (layers - 1) as f32;
            let width = 1.9 * (1.0 - t * 0.62);
            let height = 0.45 + (1.0 - t) * 0.25;
            let yaw = (((rng >> 32) % 90) as f32) - 45.0;
            let jitter_x = ((((rng >> 16) & 0xFF) as f32 / 255.0) - 0.5) * 0.14;
            let jitter_z = ((((rng >> 24) & 0xFF) as f32 / 255.0) - 0.5) * 0.14;

            let id = self.next_id;
            self.next_id += 1;
            last_id = id;

            self.entities.push(Entity {
                id,
                name: format!("Cairn Stone #{id}"),
                position: Vec3::new(
                    base_x + jitter_x,
                    current_y + height * 0.5,
                    base_z + jitter_z,
                ),
                rotation_deg: Vec3::new(0.0, yaw, 0.0),
                scale: Vec3::new(width, height, width * 0.92),
                color: stone_color,
                mesh: MeshKind::Cube,
                visible: true,
            });

            current_y += height;
        }

        last_id
    }

    pub fn duplicate_entity(&mut self, source_id: u64) -> Option<u64> {
        let mut cloned = self.entities.iter().find(|e| e.id == source_id)?.clone();
        let id = self.next_id;
        self.next_id += 1;
        cloned.id = id;
        cloned.name = format!("{} (Copy)", cloned.name);
        cloned.position.x += 0.5;
        self.entities.push(cloned);
        Some(id)
    }

    /// Serializes all visible entities in the scene as a Wavefront `.obj` mesh.
    pub fn to_obj_string(&self) -> String {
        let cube_verts: [[f32; 3]; 8] = [
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
        ];
        // 12 triangles (CCW) referencing 1-based local vertex offsets
        let cube_tris: [[usize; 3]; 12] = [
            [0, 1, 2],
            [0, 2, 3], // Front
            [5, 4, 7],
            [5, 7, 6], // Back
            [1, 5, 6],
            [1, 6, 2], // Right
            [4, 0, 3],
            [4, 3, 7], // Left
            [3, 2, 6],
            [3, 6, 7], // Top
            [4, 5, 1],
            [4, 1, 0], // Bottom
        ];

        let mut out = format!(
            "# Cairn Engine Wavefront OBJ Export\n# Scene: {}\n\n",
            self.name
        );
        let mut vert_offset = 1usize;

        for entity in &self.entities {
            if !entity.visible {
                continue;
            }
            let clean_name = entity.name.replace(' ', "_");
            out.push_str(&format!("o {clean_name}\n"));
            let model = entity.model_matrix();
            for v in &cube_verts {
                let p = model.transform_point3(Vec3::from_array(*v));
                out.push_str(&format!("v {:.5} {:.5} {:.5}\n", p.x, p.y, p.z));
            }
            for tri in &cube_tris {
                out.push_str(&format!(
                    "f {} {} {}\n",
                    vert_offset + tri[0],
                    vert_offset + tri[1],
                    vert_offset + tri[2]
                ));
            }
            out.push('\n');
            vert_offset += cube_verts.len();
        }
        out
    }

    pub fn export_obj(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.to_obj_string())
            .with_context(|| format!("Failed to export OBJ: {}", path.display()))?;
        Ok(())
    }

    /// Serializes visible scene entities into a self-contained glTF 2.0 binary (`.glb`) buffer.
    pub fn to_glb_bytes(&self) -> Result<Vec<u8>> {
        // 24-vertex unit cube (4 vertices per face, outward normals) + 36 u16 indices
        const POSITIONS: [[f32; 3]; 24] = [
            // +Z
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
            // -Z
            [0.5, -0.5, -0.5],
            [-0.5, -0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [0.5, 0.5, -0.5],
            // +X
            [0.5, -0.5, 0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [0.5, 0.5, 0.5],
            // -X
            [-0.5, -0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [-0.5, 0.5, 0.5],
            [-0.5, 0.5, -0.5],
            // +Y
            [-0.5, 0.5, 0.5],
            [0.5, 0.5, 0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            // -Y
            [-0.5, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, -0.5, 0.5],
            [-0.5, -0.5, 0.5],
        ];
        const NORMALS: [[f32; 3]; 24] = [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, -1.0, 0.0],
        ];
        const INDICES: [u16; 36] = [
            0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 8, 9, 10, 8, 10, 11, 12, 13, 14, 12, 14, 15, 16,
            17, 18, 16, 18, 19, 20, 21, 22, 20, 22, 23,
        ];

        let mut bin = Vec::with_capacity(24 * 24 + 36 * 2);
        for p in POSITIONS {
            for f in p {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let normals_offset = bin.len();
        for n in NORMALS {
            for f in n {
                bin.extend_from_slice(&f.to_le_bytes());
            }
        }
        let indices_offset = bin.len();
        for idx in INDICES {
            bin.extend_from_slice(&idx.to_le_bytes());
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }

        let visible_entities: Vec<&Entity> = self.entities.iter().filter(|e| e.visible).collect();
        let mut materials = Vec::with_capacity(visible_entities.len());
        let mut meshes = Vec::with_capacity(visible_entities.len());
        let mut nodes = Vec::with_capacity(visible_entities.len());
        let mut scene_nodes = Vec::with_capacity(visible_entities.len());

        for (i, ent) in visible_entities.iter().enumerate() {
            materials.push(serde_json::json!({
                "name": format!("{}_Mat", ent.name),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [ent.color[0], ent.color[1], ent.color[2], 1.0],
                    "metallicFactor": 0.1,
                    "roughnessFactor": 0.55
                }
            }));
            meshes.push(serde_json::json!({
                "name": format!("{}_Mesh", ent.name),
                "primitives": [{
                    "attributes": {
                        "POSITION": 0,
                        "NORMAL": 1
                    },
                    "indices": 2,
                    "material": i
                }]
            }));
            let q = glam::Quat::from_euler(
                glam::EulerRot::YXZ,
                ent.rotation_deg.y.to_radians(),
                ent.rotation_deg.x.to_radians(),
                ent.rotation_deg.z.to_radians(),
            );
            nodes.push(serde_json::json!({
                "name": ent.name,
                "mesh": i,
                "translation": [ent.position.x, ent.position.y, ent.position.z],
                "rotation": [q.x, q.y, q.z, q.w],
                "scale": [ent.scale.x, ent.scale.y, ent.scale.z]
            }));
            scene_nodes.push(i);
        }

        let gltf_json = serde_json::json!({
            "asset": {
                "version": "2.0",
                "generator": "Cairn Engine"
            },
            "scene": 0,
            "scenes": [{
                "name": self.name,
                "nodes": scene_nodes
            }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": materials,
            "buffers": [{
                "byteLength": bin.len()
            }],
            "bufferViews": [
                {
                    "buffer": 0,
                    "byteOffset": 0,
                    "byteLength": 24 * 12,
                    "target": 34962
                },
                {
                    "buffer": 0,
                    "byteOffset": normals_offset,
                    "byteLength": 24 * 12,
                    "target": 34962
                },
                {
                    "buffer": 0,
                    "byteOffset": indices_offset,
                    "byteLength": 36 * 2,
                    "target": 34963
                }
            ],
            "accessors": [
                {
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 24,
                    "type": "VEC3",
                    "min": [-0.5, -0.5, -0.5],
                    "max": [0.5, 0.5, 0.5]
                },
                {
                    "bufferView": 1,
                    "componentType": 5126,
                    "count": 24,
                    "type": "VEC3"
                },
                {
                    "bufferView": 2,
                    "componentType": 5123,
                    "count": 36,
                    "type": "SCALAR"
                }
            ]
        });

        let mut json_bytes = serde_json::to_vec(&gltf_json)?;
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }

        let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        // Header
        glb.extend_from_slice(&0x4654_6C67_u32.to_le_bytes()); // "glTF"
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        // JSON chunk
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534A_u32.to_le_bytes()); // "JSON"
        glb.extend_from_slice(&json_bytes);
        // BIN chunk
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942_u32.to_le_bytes()); // "BIN\0"
        glb.extend_from_slice(&bin);
        Ok(glb)
    }

    pub fn export_glb(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let bytes = self.to_glb_bytes()?;
        fs::write(path, bytes)
            .with_context(|| format!("Failed to export GLB: {}", path.display()))?;
        Ok(())
    }

    /// Computes the world-space axis-aligned bounding box `(min, max)` of all visible entities.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min_v = Vec3::splat(f32::INFINITY);
        let mut max_v = Vec3::splat(f32::NEG_INFINITY);
        let mut any = false;

        for ent in self.entities.iter().filter(|e| e.visible) {
            any = true;
            let mat = ent.model_matrix();
            for sx in [-0.5_f32, 0.5] {
                for sy in [-0.5_f32, 0.5] {
                    for sz in [-0.5_f32, 0.5] {
                        let p = mat.transform_point3(Vec3::new(sx, sy, sz));
                        min_v = min_v.min(p);
                        max_v = max_v.max(p);
                    }
                }
            }
        }

        any.then_some((min_v, max_v))
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read scene: {}", path.display()))?;
        let scene: Self = serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse scene: {}", path.display()))?;
        Ok(scene)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)
            .with_context(|| format!("Failed to write scene: {}", path.display()))?;
        Ok(())
    }

    /// Returns the ID of the closest visible entity intersected by the given world-space ray.
    pub fn pick_entity(&self, ray_origin: Vec3, ray_dir: Vec3) -> Option<u64> {
        let mut closest: Option<(f32, u64)> = None;
        for entity in &self.entities {
            if !entity.visible {
                continue;
            }
            if let Some(t) = intersect_ray_unit_obb(ray_origin, ray_dir, entity)
                && closest.is_none_or(|(best_t, _)| t < best_t)
            {
                closest = Some((t, entity.id));
            }
        }
        closest.map(|(_, id)| id)
    }
}

fn intersect_ray_unit_obb(ray_origin: Vec3, ray_dir: Vec3, entity: &Entity) -> Option<f32> {
    let inv_model = entity.model_matrix().inverse();
    let local_origin = inv_model.transform_point3(ray_origin);
    let local_dir = inv_model.transform_vector3(ray_dir);

    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;

    for axis in 0..3 {
        let o = local_origin[axis];
        let d = local_dir[axis];
        if d.abs() < 1e-6 {
            if o < -0.5 || o > 0.5 {
                return None;
            }
        } else {
            let inv_d = 1.0 / d;
            let mut t1 = (-0.5 - o) * inv_d;
            let mut t2 = (0.5 - o) * inv_d;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
    }

    let hit_t = if t_min >= 0.0 { t_min } else { t_max };
    if hit_t >= 0.0 {
        let world_hit = entity
            .model_matrix()
            .transform_point3(local_origin + local_dir * hit_t);
        Some(world_hit.distance(ray_origin))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::FlyCamera;

    #[test]
    fn ray_picks_center_cairn_entity() {
        let scene = Scene::default_demo();
        let cam = FlyCamera::default();
        let (origin, dir) = cam.screen_ray(glam::Vec2::new(0.5, 0.5), 16.0 / 9.0);
        let hit = scene.pick_entity(origin, dir);
        assert!(hit.is_some());
    }

    #[test]
    fn procedural_cairn_spawns_five_stacked_stones() {
        let mut scene = Scene::default_demo();
        let before = scene.entities.len();
        let top_id = scene.spawn_procedural_cairn(4.0, -3.0, 42);
        assert_eq!(scene.entities.len(), before + 5);
        assert_eq!(scene.entities.last().unwrap().id, top_id);
    }

    #[test]
    fn duplicate_entity_creates_offset_copy() {
        let mut scene = Scene::default_demo();
        let src_id = scene.entities[1].id;
        let src_x = scene.entities[1].position.x;
        let copy_id = scene.duplicate_entity(src_id).unwrap();
        let copy = scene.entities.iter().find(|e| e.id == copy_id).unwrap();
        assert!((copy.position.x - (src_x + 0.5)).abs() < 1e-5);
        assert!(copy.name.ends_with("(Copy)"));
    }

    #[test]
    fn export_obj_outputs_vertices_and_faces_for_visible_entities() {
        let scene = Scene::default_demo();
        let obj = scene.to_obj_string();
        assert!(obj.contains("o Ground_Plane"));
        assert!(obj.contains("o Cairn_Capstone"));
        let v_count = obj.lines().filter(|l| l.starts_with("v ")).count();
        let f_count = obj.lines().filter(|l| l.starts_with("f ")).count();
        assert_eq!(v_count, scene.entities.len() * 8);
        assert_eq!(f_count, scene.entities.len() * 12);
    }

    #[test]
    fn legacy_scene_json_without_sky_color_uses_default() {
        let legacy_json = r#"{
            "name": "Legacy",
            "entities": [],
            "sun_direction": [0.0, -1.0, 0.0],
            "sun_color": [1.0, 1.0, 1.0],
            "ambient_color": [0.2, 0.2, 0.2],
            "next_id": 1
        }"#;
        let scene: Scene = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(scene.name, "Legacy");
        assert_eq!(scene.sky_color, default_sky_color());
        assert!(scene.pick_entity(Vec3::ZERO, Vec3::NEG_Z).is_none());
        assert!(scene.to_obj_string().contains("# Scene: Legacy"));
    }

    #[test]
    fn scene_save_and_load_roundtrip_preserves_sky_and_entities() {
        let temp_path = std::env::temp_dir().join("cairn_scene_roundtrip_test.json");
        let _ = fs::remove_file(&temp_path);

        let mut scene = Scene::default_demo();
        scene.sky_color = [0.16, 0.10, 0.11];
        scene.spawn_procedural_cairn(2.0, -2.0, 99);
        scene.save(&temp_path).unwrap();

        let loaded = Scene::load(&temp_path).unwrap();
        assert_eq!(loaded.entities.len(), scene.entities.len());
        assert_eq!(loaded.sky_color, [0.16, 0.10, 0.11]);

        let _ = fs::remove_file(&temp_path);
    }

    #[test]
    fn export_glb_produces_valid_gltf2_header_and_chunks() {
        let scene = Scene::default_demo();
        let bytes = scene.to_glb_bytes().unwrap();
        assert_eq!(&bytes[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 2);
        let declared_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        assert_eq!(declared_len, bytes.len());

        let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        assert_eq!(&bytes[16..20], b"JSON");
        let parsed: serde_json::Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
        assert_eq!(parsed["asset"]["version"], "2.0");
        assert_eq!(
            parsed["nodes"].as_array().unwrap().len(),
            scene.entities.len()
        );
    }

    #[test]
    fn scene_bounds_encloses_default_demo_entities() {
        let scene = Scene::default_demo();
        let (min_v, max_v) = scene.bounds().unwrap();
        assert!(min_v.x <= -7.9 && max_v.x >= 7.9);
        assert!(min_v.y < 0.0 && max_v.y > 2.0);
    }
}
