use anyhow::{Context, Result};
use cairn_components::comp_blocks::BlocksComponent;
use cairn_components::comp_checkpoint::CheckpointComponent;
use cairn_components::comp_falling_leaves::FallingLeavesComponent;
use cairn_components::comp_health::HealthComponent;
use cairn_components::comp_post_process::PostProcessVolumeComponent;
use cairn_components::comp_spawner::SpawnerComponent;
use cairn_components::comp_trigger::TriggerVolumeComponent;
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MeshKind {
    Cube,
    Plane,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigidbodyComponent {
    pub mass: f32,
    pub use_gravity: bool,
    pub is_kinematic: bool,
    pub drag: f32,
}

impl Default for RigidbodyComponent {
    fn default() -> Self {
        Self {
            mass: 1.0,
            use_gravity: true,
            is_kinematic: false,
            drag: 0.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoxColliderComponent {
    pub is_trigger: bool,
    pub center: Vec3,
    pub size: Vec3,
}

impl Default for BoxColliderComponent {
    fn default() -> Self {
        Self {
            is_trigger: false,
            center: Vec3::ZERO,
            size: Vec3::ONE,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LightComponent {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
}

impl Default for LightComponent {
    fn default() -> Self {
        Self {
            kind: LightKind::Point,
            color: [1.0, 0.95, 0.85],
            intensity: 1.0,
            range: 10.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraComponent {
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
    pub is_main: bool,
}

impl Default for CameraComponent {
    fn default() -> Self {
        Self {
            fov_deg: 60.0,
            near: 0.1,
            far: 500.0,
            is_main: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptComponent {
    pub name: String,
    pub enabled: bool,
}

impl Default for ScriptComponent {
    fn default() -> Self {
        Self {
            name: "NewBehaviour".to_string(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSourceComponent {
    pub clip: String,
    pub volume: f32,
    pub looping: bool,
    pub play_on_awake: bool,
}

impl Default for AudioSourceComponent {
    fn default() -> Self {
        Self {
            clip: String::new(),
            volume: 1.0,
            looping: false,
            play_on_awake: false,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_tag() -> String {
    "Untagged".to_string()
}

fn default_layer() -> String {
    "Default".to_string()
}

fn default_roughness() -> f32 {
    0.65
}

fn default_ao() -> f32 {
    1.0
}

fn default_opacity() -> f32 {
    1.0
}

fn is_opaque(opacity: &f32) -> bool {
    *opacity >= 1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<u64>,
    #[serde(default)]
    pub is_static: bool,
    #[serde(default = "default_tag")]
    pub tag: String,
    #[serde(default = "default_layer")]
    pub layer: String,
    pub position: Vec3,
    /// Euler angles in degrees (X, Y, Z).
    pub rotation_deg: Vec3,
    pub scale: Vec3,
    pub color: [f32; 3],
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_ao")]
    pub ao: f32,
    #[serde(default)]
    pub normal_map: bool,
    /// `1` is solid, lower values blend with the scene behind. Applies to models too.
    #[serde(default = "default_opacity", skip_serializing_if = "is_opaque")]
    pub opacity: f32,
    pub mesh: MeshKind,
    pub visible: bool,
    #[serde(default = "default_true")]
    pub has_mesh_renderer: bool,
    #[serde(default)]
    pub rigidbody: Option<RigidbodyComponent>,
    #[serde(default)]
    pub box_collider: Option<BoxColliderComponent>,
    #[serde(default)]
    pub light: Option<LightComponent>,
    #[serde(default)]
    pub camera_component: Option<CameraComponent>,
    #[serde(default)]
    pub script: Option<ScriptComponent>,
    #[serde(default)]
    pub audio_source: Option<AudioSourceComponent>,
    /// Absolute or project-relative path to a `.gltf` / `.glb` mesh.
    /// When set, the renderer draws this mesh instead of the unit cube.
    #[serde(default)]
    pub mesh_path: Option<String>,
    #[serde(default)]
    pub health: Option<HealthComponent>,
    #[serde(default)]
    pub trigger: Option<TriggerVolumeComponent>,
    #[serde(default)]
    pub checkpoint: Option<CheckpointComponent>,
    #[serde(default)]
    pub spawner: Option<SpawnerComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_process_volume: Option<PostProcessVolumeComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falling_leaves: Option<FallingLeavesComponent>,
    /// Visual block scripts, run during Play by the editor and the Player.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocks: Option<BlocksComponent>,
    #[serde(default)]
    pub extra_components: Vec<String>,
}

impl Entity {
    pub fn new(id: u64, name: impl Into<String>, position: Vec3, mesh: MeshKind) -> Self {
        Self {
            id,
            name: name.into(),
            parent_id: None,
            is_static: false,
            tag: default_tag(),
            layer: default_layer(),
            position,
            rotation_deg: Vec3::ZERO,
            scale: Vec3::ONE,
            color: [0.75, 0.75, 0.78],
            roughness: default_roughness(),
            metallic: 0.05,
            ao: default_ao(),
            normal_map: false,
            opacity: default_opacity(),
            mesh,
            visible: true,
            has_mesh_renderer: true,
            rigidbody: None,
            box_collider: None,
            light: None,
            camera_component: None,
            script: None,
            audio_source: None,
            mesh_path: None,
            health: None,
            trigger: None,
            checkpoint: None,
            spawner: None,
            post_process_volume: None,
            falling_leaves: None,
            blocks: None,
            extra_components: Vec::new(),
        }
    }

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

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn default_sky_color() -> [f32; 3] {
    [0.06, 0.075, 0.095]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forest: Option<crate::ForestSettings>,
    pub entities: Vec<Entity>,
    pub sun_direction: Vec3,
    pub sun_color: [f32; 3],
    pub ambient_color: [f32; 3],
    #[serde(default = "default_sky_color")]
    pub sky_color: [f32; 3],
    /// Removes the minimum daylight of the shaders in `[0, 1]`. At `1` only the sun, the sky
    /// color and lamps light the scene.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub night: f32,
    /// Removes the ground mist that surfaces get with distance, in `[0, 1]`. Forests keep the
    /// mist between their trees.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clear_air: f32,
    /// Snow on the ground and on objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snow: Option<crate::Snow>,
    /// Share of the ambient light replaced by light that bounces inside an `IrradianceVolume`,
    /// in `[0, 1]`. Without a value the renderer keeps its own mild default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce_light: Option<f32>,
    /// Optional local transform animation played on a copy during Play Mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_timeline: Option<crate::timeline::Timeline>,
    /// Optional per-actor clip graphs; empty scenes retain their existing wire representation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub play_animators: Vec<crate::actor_animation::ActorAnimation>,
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
            forest: None,
            sun_direction: Vec3::new(-0.5, -1.0, -0.35).normalize(),
            sun_color: [1.0, 0.96, 0.90],
            ambient_color: [0.14, 0.17, 0.22],
            sky_color: default_sky_color(),
            night: 0.0,
            clear_air: 0.0,
            snow: None,
            bounce_light: None,
            play_timeline: None,
            play_animators: Vec::new(),
            next_id: 8,
            entities: vec![
                {
                    let mut e = Entity::new(
                        1,
                        "Ground Plane",
                        Vec3::new(0.0, -0.05, 0.0),
                        MeshKind::Plane,
                    );
                    e.scale = Vec3::new(48.0, 0.1, 48.0);
                    e.color = [0.22, 0.24, 0.27];
                    e.box_collider = Some(BoxColliderComponent::default());
                    e
                },
                {
                    let mut e =
                        Entity::new(2, "Cairn Base", Vec3::new(0.0, 0.45, 0.0), MeshKind::Cube);
                    e.rotation_deg = Vec3::new(0.0, 12.0, 0.0);
                    e.scale = Vec3::new(2.2, 0.9, 2.2);
                    e.color = [0.55, 0.57, 0.60];
                    e.box_collider = Some(BoxColliderComponent::default());
                    e
                },
                {
                    let mut e = Entity::new(
                        3,
                        "Cairn Midstone",
                        Vec3::new(0.0, 1.35, 0.0),
                        MeshKind::Cube,
                    );
                    e.rotation_deg = Vec3::new(0.0, 35.0, 0.0);
                    e.scale = Vec3::new(1.4, 0.85, 1.4);
                    e.color = [0.68, 0.70, 0.73];
                    e
                },
                {
                    let mut e = Entity::new(
                        4,
                        "Cairn Capstone",
                        Vec3::new(0.0, 2.12, 0.0),
                        MeshKind::Cube,
                    );
                    e.rotation_deg = Vec3::new(0.0, -18.0, 0.0);
                    e.scale = Vec3::new(0.75, 0.65, 0.75);
                    e.color = [0.88, 0.58, 0.28];
                    e
                },
                {
                    let mut e = Entity::new(
                        5,
                        "Accent Monolith",
                        Vec3::new(-3.2, 1.0, -2.0),
                        MeshKind::Cube,
                    );
                    e.rotation_deg = Vec3::new(0.0, 25.0, 0.0);
                    e.scale = Vec3::new(0.9, 2.0, 0.9);
                    e.color = [0.30, 0.56, 0.78];
                    e
                },
                {
                    let mut e =
                        Entity::new(6, "Main Camera", Vec3::new(0.0, 1.7, 6.8), MeshKind::Cube);
                    e.has_mesh_renderer = false;
                    e.camera_component = Some(CameraComponent::default());
                    e
                },
                {
                    let mut e = Entity::new(
                        7,
                        "Directional Light",
                        Vec3::new(0.0, 5.5, 0.0),
                        MeshKind::Cube,
                    );
                    e.has_mesh_renderer = false;
                    e.rotation_deg = Vec3::new(-55.0, 35.0, 0.0);
                    e.light = Some(LightComponent {
                        kind: LightKind::Directional,
                        color: [1.0, 0.96, 0.90],
                        intensity: 1.0,
                        range: 100.0,
                    });
                    e
                },
            ],
        }
    }

    /// Allocate instance IDs through the same cursor as normal authored entities.
    pub(crate) fn reserve_entity_ids(&mut self, count: usize) -> Option<std::ops::Range<u64>> {
        let live = self
            .entities
            .iter()
            .map(|e| e.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)?;
        let first = self.next_id.max(live);
        let end = first.checked_add(u64::try_from(count).ok()?)?;
        if end == u64::MAX {
            return None;
        }
        self.next_id = end;
        Some(first..end)
    }

    pub fn add_cube(&mut self, name: impl Into<String>, position: Vec3) -> u64 {
        self.add_entity_with_mesh(name, position, MeshKind::Cube, None)
    }

    pub fn add_entity_with_mesh(
        &mut self,
        name: impl Into<String>,
        position: Vec3,
        mesh: MeshKind,
        parent_id: Option<u64>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut entity = Entity::new(id, name, position, mesh);
        entity.parent_id = parent_id.filter(|pid| self.entities.iter().any(|e| e.id == *pid));
        self.entities.push(entity);
        id
    }

    pub fn add_empty(&mut self, name: impl Into<String>, parent_id: Option<u64>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut entity = Entity::new(id, name, Vec3::ZERO, MeshKind::Cube);
        entity.has_mesh_renderer = false;
        entity.parent_id = parent_id.filter(|pid| self.entities.iter().any(|e| e.id == *pid));
        self.entities.push(entity);
        id
    }

    pub fn children_of(&self, parent_id: Option<u64>) -> Vec<u64> {
        self.entities
            .iter()
            .filter(|e| match parent_id {
                None => e
                    .parent_id
                    .is_none_or(|pid| !self.entities.iter().any(|p| p.id == pid)),
                Some(pid) => e.parent_id == Some(pid),
            })
            .map(|e| e.id)
            .collect()
    }

    pub fn is_descendant(&self, potential_child: u64, ancestor: u64) -> bool {
        let mut current = Some(potential_child);
        for _ in 0..64 {
            let Some(cid) = current else {
                return false;
            };
            if cid == ancestor {
                return true;
            }
            current = self
                .entities
                .iter()
                .find(|e| e.id == cid)
                .and_then(|e| e.parent_id);
        }
        false
    }

    pub fn set_parent(&mut self, child_id: u64, new_parent: Option<u64>) -> bool {
        if let Some(pid) = new_parent {
            if pid == child_id || self.is_descendant(pid, child_id) {
                return false;
            }
            if !self.entities.iter().any(|e| e.id == pid) {
                return false;
            }
        }
        if let Some(ent) = self.entities.iter_mut().find(|e| e.id == child_id) {
            ent.parent_id = new_parent;
            true
        } else {
            false
        }
    }

    /// Reparent while preserving world-space placement when the new local transform is TRS.
    pub fn reparent_keep_world(&mut self, child: u64, parent: Option<u64>) -> bool {
        let Some(entity) = self.entities.iter().find(|e| e.id == child) else {
            return false;
        };
        if entity.parent_id == parent
            || parent.is_some_and(|id| {
                self.is_descendant(id, child) || !self.entities.iter().any(|e| e.id == id)
            })
        {
            return false;
        }
        let world = self.world_matrix(child);
        let local = parent.map_or(Mat4::IDENTITY, |id| self.world_matrix(id).inverse()) * world;
        if !local.is_finite() || local.determinant().abs() < 1e-12 {
            return false;
        }
        let (scale, rotation, position) = local.to_scale_rotation_translation();
        let (y, x, z) = rotation.to_euler(EulerRot::YXZ);
        let rotation_deg = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
        let mut candidate = entity.clone();
        candidate.position = position;
        candidate.scale = scale;
        candidate.rotation_deg = rotation_deg;
        // A rotated non-uniform parent can require shear. Editing TRS cannot represent it.
        if !candidate.model_matrix().abs_diff_eq(local, 1e-4) || !self.set_parent(child, parent) {
            return false;
        }
        let entity = self.entities.iter_mut().find(|e| e.id == child).unwrap();
        entity.position = position;
        entity.scale = scale;
        entity.rotation_deg = rotation_deg;
        true
    }

    pub fn delete_entity_recursive(&mut self, root_id: u64) -> usize {
        use std::collections::{HashMap, HashSet};
        let mut children = HashMap::<u64, Vec<u64>>::new();
        for e in &self.entities {
            if let Some(parent) = e.parent_id {
                children.entry(parent).or_default().push(e.id);
            }
        }
        let mut to_delete = HashSet::new();
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            if to_delete.insert(id)
                && let Some(kids) = children.get(&id)
            {
                stack.extend(kids);
            }
        }
        let before = self.entities.len();
        self.entities.retain(|e| !to_delete.contains(&e.id));
        let removed = before - self.entities.len();
        if removed == 0 {
            return 0;
        }

        // Animators whose roots disappear must not survive the deletion; the
        // remaining actors may still have tracks targeting deleted descendants.
        // Keep their state machines and clip names so the remaining graph is valid.
        let prune = |clip: &mut crate::timeline::Timeline| {
            clip.position_tracks
                .retain(|t| !to_delete.contains(&t.entity_id));
            clip.rotation_tracks
                .retain(|t| !to_delete.contains(&t.entity_id));
            clip.scale_tracks
                .retain(|t| !to_delete.contains(&t.entity_id));
        };
        self.play_animators
            .retain(|animator| !to_delete.contains(&animator.actor));
        for animator in &mut self.play_animators {
            for clip in animator.clips.values_mut() {
                prune(clip);
            }
        }
        if let Some(clip) = &mut self.play_timeline {
            prune(clip);
        }
        removed
    }

    pub fn is_effectively_visible(&self, entity_id: u64) -> bool {
        let mut current = Some(entity_id);
        for _ in 0..64 {
            let Some(cid) = current else {
                return true;
            };
            let Some(ent) = self.entities.iter().find(|e| e.id == cid) else {
                return false;
            };
            if !ent.visible {
                return false;
            }
            current = ent.parent_id;
        }
        true
    }

    pub fn world_matrix(&self, entity_id: u64) -> Mat4 {
        let mut chain = Vec::new();
        let mut current = Some(entity_id);
        for _ in 0..64 {
            let Some(cid) = current else {
                break;
            };
            let Some(ent) = self.entities.iter().find(|e| e.id == cid) else {
                break;
            };
            chain.push(ent.model_matrix());
            current = ent.parent_id;
        }
        let mut world = Mat4::IDENTITY;
        for m in chain.into_iter().rev() {
            world *= m;
        }
        world
    }

    pub fn world_position(&self, entity_id: u64) -> Vec3 {
        self.world_matrix(entity_id).transform_point3(Vec3::ZERO)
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

            let mut ent = Entity::new(
                id,
                format!("Cairn Stone #{id}"),
                Vec3::new(
                    base_x + jitter_x,
                    current_y + height * 0.5,
                    base_z + jitter_z,
                ),
                MeshKind::Cube,
            );
            ent.rotation_deg = Vec3::new(0.0, yaw, 0.0);
            ent.scale = Vec3::new(width, height, width * 0.92);
            ent.color = stone_color;
            self.entities.push(ent);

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
            if !entity.has_mesh_renderer || !self.is_effectively_visible(entity.id) {
                continue;
            }
            let clean_name = entity.name.replace(' ', "_");
            out.push_str(&format!("o {clean_name}\n"));
            let model = self.world_matrix(entity.id);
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
        cairn_base::atomic_write(path, self.to_obj_string().as_bytes())
            .with_context(|| format!("Failed to export OBJ: {}", path.display()))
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
            let opacity = ent.opacity.clamp(0.0, 1.0);
            materials.push(serde_json::json!({
                "name": format!("{}_Mat", ent.name),
                "alphaMode": if opacity < 1.0 { "BLEND" } else { "OPAQUE" },
                "pbrMetallicRoughness": {
                    "baseColorFactor": [ent.color[0], ent.color[1], ent.color[2], opacity],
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
        let bytes = self.to_glb_bytes()?;
        cairn_base::atomic_write(path, &bytes)
            .with_context(|| format!("Failed to export GLB: {}", path.display()))
    }

    /// Computes the world-space axis-aligned bounding box `(min, max)` of all visible entities.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min_v = Vec3::splat(f32::INFINITY);
        let mut max_v = Vec3::splat(f32::NEG_INFINITY);
        let mut any = false;

        for ent in self
            .entities
            .iter()
            .filter(|e| e.has_mesh_renderer && self.is_effectively_visible(e.id))
        {
            any = true;
            let mat = self.world_matrix(ent.id);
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
        use crate::next_38_save_migrations as files;
        Ok(files::load(path, files::ReadPolicy::AllowLegacy)?.scene)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::next_38_save_migrations::save(path, self)
    }

    /// Returns the ID of the closest visible entity intersected by the given world-space ray.
    pub fn pick_entity(&self, ray_origin: Vec3, ray_dir: Vec3) -> Option<u64> {
        self.pick_entity_with_bounds(ray_origin, ray_dir, |_| None)
    }

    /// Picks using caller-provided model-space bounds, with unit bounds as the default.
    pub fn pick_entity_with_bounds(
        &self,
        ray_origin: Vec3,
        ray_dir: Vec3,
        bounds: impl Fn(&Entity) -> Option<(Vec3, Vec3)>,
    ) -> Option<u64> {
        let mut closest: Option<(f32, u64)> = None;
        for entity in &self.entities {
            if !entity.has_mesh_renderer || !self.is_effectively_visible(entity.id) {
                continue;
            }
            let model = self.world_matrix(entity.id);
            let (min, max) = bounds(entity).unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
            if let Some(t) = intersect_ray_obb(ray_origin, ray_dir, model, min, max)
                && closest.is_none_or(|(best_t, _)| t < best_t)
            {
                closest = Some((t, entity.id));
            }
        }
        closest.map(|(_, id)| id)
    }
}

fn intersect_ray_obb(
    ray_origin: Vec3,
    ray_dir: Vec3,
    model: Mat4,
    min: Vec3,
    max: Vec3,
) -> Option<f32> {
    let inv_model = model.inverse();
    if !inv_model.is_finite() {
        return None;
    }
    let local_origin = inv_model.transform_point3(ray_origin);
    let local_dir = inv_model.transform_vector3(ray_dir);

    let mut t_min = f32::NEG_INFINITY;
    let mut t_max = f32::INFINITY;

    for axis in 0..3 {
        let o = local_origin[axis];
        let d = local_dir[axis];
        if d.abs() < 1e-6 {
            if o < min[axis] || o > max[axis] {
                return None;
            }
        } else {
            let inv_d = 1.0 / d;
            let mut t1 = (min[axis] - o) * inv_d;
            let mut t2 = (max[axis] - o) * inv_d;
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
        let world_hit = model.transform_point3(local_origin + local_dir * hit_t);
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
    fn reparent_preserves_pose_and_rejects_cycles() {
        let mut scene = Scene::default_demo();
        let parent = scene.add_cube("Parent", Vec3::new(4.0, 1.0, 0.0));
        let child = scene.add_cube("Child", Vec3::new(2.0, 0.0, 3.0));
        let entity = scene.entities.iter_mut().find(|e| e.id == parent).unwrap();
        entity.rotation_deg.y = 31.0;
        entity.scale = Vec3::splat(2.0);
        let world = scene.world_matrix(child);
        assert!(scene.reparent_keep_world(child, Some(parent)));
        assert!(scene.world_matrix(child).abs_diff_eq(world, 1e-4));
        assert!(!scene.reparent_keep_world(parent, Some(child)));
        assert!(scene.reparent_keep_world(child, None));
        assert!(scene.world_matrix(child).abs_diff_eq(world, 1e-4));
    }

    #[test]
    fn picking_respects_model_space_bounds() {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        let id = scene.add_cube("Model off its origin", Vec3::new(1.0, 0.0, 0.0));
        let origin = Vec3::new(3.0, 1.0, 5.0);
        let bounds = |_: &Entity| Some((Vec3::new(1.5, 0.0, 0.0), Vec3::new(2.5, 2.0, 0.0)));
        assert_eq!(scene.pick_entity(origin, Vec3::NEG_Z), None);
        assert_eq!(
            scene.pick_entity_with_bounds(origin, Vec3::NEG_Z, bounds),
            Some(id)
        );
    }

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
        let mesh_count = scene
            .entities
            .iter()
            .filter(|e| e.has_mesh_renderer)
            .count();
        assert_eq!(v_count, mesh_count * 8);
        assert_eq!(f_count, mesh_count * 12);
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

    #[test]
    fn parent_child_world_matrix_and_recursive_delete() {
        let mut scene = Scene::default_demo();
        let parent = scene.add_empty("Parent", None);
        scene
            .entities
            .iter_mut()
            .find(|e| e.id == parent)
            .unwrap()
            .position = Vec3::new(10.0, 2.0, -3.0);
        let child = scene.add_entity_with_mesh(
            "Child",
            Vec3::new(1.0, 0.5, 0.0),
            MeshKind::Cube,
            Some(parent),
        );
        let wp = scene.world_position(child);
        assert!((wp - Vec3::new(11.0, 2.5, -3.0)).length() < 1e-4);

        // Cycle prevention
        assert!(!scene.set_parent(parent, Some(child)));
        assert!(!scene.set_parent(parent, Some(parent)));

        // Hiding parent hides child
        scene
            .entities
            .iter_mut()
            .find(|e| e.id == parent)
            .unwrap()
            .visible = false;
        assert!(!scene.is_effectively_visible(child));

        // Recursive delete removes both parent and child
        let removed = scene.delete_entity_recursive(parent);
        assert_eq!(removed, 2);
        assert!(
            !scene
                .entities
                .iter()
                .any(|e| e.id == parent || e.id == child)
        );
    }

    #[test]
    fn pbr_and_static_fields_roundtrip_and_default_safely() {
        let mut scene = Scene::default_demo();
        let id = scene.add_cube("Brass", Vec3::new(1.0, 2.0, 3.0));
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == id) {
            ent.is_static = true;
            ent.roughness = 0.25;
            ent.metallic = 0.92;
            ent.ao = 0.85;
            ent.normal_map = true;
            ent.opacity = 0.4;
        }
        let json = serde_json::to_string(&scene).unwrap();
        // Solid entities keep the old file format.
        assert_eq!(json.matches("\"opacity\"").count(), 1);
        let parsed: Scene = serde_json::from_str(&json).unwrap();
        let brass = parsed.entities.iter().find(|e| e.id == id).unwrap();
        assert!(brass.is_static);
        assert!((brass.roughness - 0.25).abs() < 1e-6);
        assert!((brass.metallic - 0.92).abs() < 1e-6);
        assert!((brass.ao - 0.85).abs() < 1e-6);
        assert!(brass.normal_map);
        assert_eq!(brass.opacity, 0.4);
        assert_eq!(parsed.entities[0].opacity, 1.0);
    }
}
