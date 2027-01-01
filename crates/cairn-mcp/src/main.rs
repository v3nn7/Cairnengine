#![recursion_limit = "256"]

use anyhow::{Context, Result, anyhow};
use cairn_components::comp_checkpoint::{CheckpointComponent, SpawnTransform};
use cairn_components::comp_health::HealthComponent;
use cairn_components::comp_spawner::{SpawnEntry, SpawnWave, SpawnerComponent};
use cairn_components::comp_trigger::{TriggerShape, TriggerVolumeComponent};
use cairn_scene::{FlyCamera, Scene};
use cairn_tools::agent_presence::{Pose, Publisher, scene_key};
use cairn_tools::{ProjectManifest, ProjectTemplate};

use cairn_render::{GpuContext, SceneRenderer, ShadingMode, validate_wgsl_file};
use glam::Vec3;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

struct McpEngineState {
    scene: Scene,
    loaded_scene_path: Option<PathBuf>,
    camera: FlyCamera,
    /// Dedicated camera exclusively for the MCP AI agent to fly around and inspect scenes
    /// without disturbing the user's or game's Main Camera.
    agent_camera: FlyCamera,
    presence: Option<(Publisher, String)>,
    agent_aspect: f32,
    sim_time: f64,
    frame_count: u64,
    gpu: Option<GpuContext>,
    renderer: Option<SceneRenderer>,
}

impl Default for McpEngineState {
    fn default() -> Self {
        let agent_camera = FlyCamera {
            position: Vec3::new(4.5, 3.2, 6.0),
            ..Default::default()
        };
        Self {
            scene: Scene::default_demo(),
            loaded_scene_path: None,
            camera: FlyCamera::default(),
            agent_camera,
            presence: None,
            agent_aspect: 16.0 / 9.0,
            sim_time: 0.0,
            frame_count: 0,
            gpu: None,
            renderer: None,
        }
    }
}

impl McpEngineState {
    fn detach_presence(&mut self) {
        if let Some((publisher, key)) = self.presence.take()
            && let Err(e) = publisher.send(key, None)
        {
            log::debug!("Presence disconnect: {e}");
        }
    }

    fn publish_presence(&mut self) {
        let Some((publisher, key)) = &self.presence else {
            return;
        };
        let actual = self
            .loaded_scene_path
            .as_deref()
            .and_then(|path| scene_key(path).ok());
        if actual.as_deref() != Some(key) {
            self.detach_presence();
            return;
        }
        let result = Pose::from_camera(&self.agent_camera, self.agent_aspect)
            .and_then(|pose| publisher.send(key.clone(), Some(pose)));
        if result.is_err() {
            self.presence = None;
        }
    }

    fn ensure_headless_renderer(&mut self, width: u32, height: u32) -> Result<()> {
        if self.gpu.is_none() {
            let gpu = GpuContext::new_headless(width, height)?;
            let renderer = SceneRenderer::new_headless(&gpu.device);
            self.gpu = Some(gpu);
            self.renderer = Some(renderer);
        }
        Ok(())
    }

    fn load_scene(&mut self, path: &Path) -> Result<Value> {
        let (resolved_scene_path, scene) = if path.is_dir()
            || path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == cairn_tools::PROJECT_MANIFEST_FILENAME)
        {
            let manifest = ProjectManifest::load(path)?;
            let root = if path.is_dir() {
                path.to_path_buf()
            } else {
                path.parent().unwrap_or(path).to_path_buf()
            };
            let scene_path = root.join(&manifest.entry_scene);
            (scene_path.clone(), Scene::load(&scene_path)?)
        } else {
            (path.to_path_buf(), Scene::load(path)?)
        };

        let count = scene.entities.len();
        let name = scene.name.clone();
        self.scene = scene;
        self.loaded_scene_path = Some(resolved_scene_path.clone());
        Ok(json!({
            "scene_name": name,
            "entity_count": count,
            "loaded_from": resolved_scene_path.display().to_string(),
        }))
    }

    fn save_scene(&mut self, path: Option<&Path>) -> Result<Value> {
        let target = path
            .map(Path::to_path_buf)
            .or_else(|| self.loaded_scene_path.clone())
            .ok_or_else(|| anyhow!("No scene path provided and no scene previously loaded"))?;
        self.scene.save(&target)?;
        self.loaded_scene_path = Some(target.clone());
        Ok(json!({
            "status": "saved",
            "path": target.display().to_string(),
            "entity_count": self.scene.entities.len(),
        }))
    }

    fn scene_reset(&mut self) -> Value {
        self.scene = Scene::default_demo();
        self.camera = FlyCamera::default();
        self.loaded_scene_path = None;
        self.sim_time = 0.0;
        self.frame_count = 0;
        json!({
            "status": "reset",
            "scene_name": self.scene.name,
            "entity_count": self.scene.entities.len(),
        })
    }

    fn create_project(
        &mut self,
        path: &Path,
        name: &str,
        template: ProjectTemplate,
    ) -> Result<Value> {
        let manifest_path =
            ProjectManifest::create_project_dir_with_template(path, name, template)?;
        let load_info = self.load_scene(path)?;
        Ok(json!({
            "status": "created",
            "manifest_path": manifest_path.display().to_string(),
            "scene": load_info,
        }))
    }

    fn scene_tree(&self) -> Value {
        json!({
            "scene_name": self.scene.name,
            "sim_time": self.sim_time,
            "frame_count": self.frame_count,
            "camera": {
                "position": [self.camera.position.x, self.camera.position.y, self.camera.position.z],
                "yaw_deg": self.camera.yaw.to_degrees(),
                "pitch_deg": self.camera.pitch.to_degrees(),
                "fov_deg": self.camera.fov_y_radians.to_degrees(),
            },
            "entities": self.scene.entities.iter().map(|e| json!({
                "id": e.id,
                "name": e.name,
                "position": [e.position.x, e.position.y, e.position.z],
                "rotation_deg": [e.rotation_deg.x, e.rotation_deg.y, e.rotation_deg.z],
                "scale": [e.scale.x, e.scale.y, e.scale.z],
                "color": e.color,
                "mesh": format!("{:?}", e.mesh),
                "visible": e.visible,
            })).collect::<Vec<_>>()
        })
    }

    fn entity_spawn(&mut self, name: String, position: [f32; 3]) -> Value {
        let id = self
            .scene
            .add_cube(name.clone(), Vec3::from_array(position));
        json!({
            "id": id,
            "name": name,
            "position": position,
        })
    }

    fn batch_spawn(&mut self, items: &[Value]) -> Result<Value> {
        let mut validated = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let parse_vector = |key: &str| -> Result<[f32; 3]> {
                let vector = parse_vec3_arg(item, key)
                    .with_context(|| format!("entities[{index}].{key}"))?;
                anyhow::ensure!(
                    vector.iter().all(|component| component.is_finite()),
                    "entities[{index}].{key} must contain finite f32 values"
                );
                Ok(vector)
            };
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("entities[{index}].name must be a string"))?;
            let position = parse_vector("position")?;
            let scale = item
                .get("scale")
                .map(|_| parse_vector("scale"))
                .transpose()?;
            let color = item
                .get("color")
                .map(|_| parse_vector("color"))
                .transpose()?;
            validated.push((name, position, scale, color));
        }

        let mut spawned = Vec::with_capacity(validated.len());
        for (name, position, scale, color) in validated {
            let id = self.scene.add_cube(name, Vec3::from_array(position));
            let entity = self
                .scene
                .entities
                .last_mut()
                .expect("add_cube appends an entity");
            if let Some(scale) = scale {
                entity.scale = Vec3::from_array(scale);
            }
            if let Some(color) = color {
                entity.color = color.map(|channel| channel.clamp(0.0, 1.0));
            }
            spawned.push(json!({ "id": id, "name": name }));
        }
        Ok(json!({
            "spawned": spawned,
            "entity_count": self.scene.entities.len(),
        }))
    }

    fn entity_set_transform(
        &mut self,
        id: u64,
        position: Option<[f32; 3]>,
        rotation: Option<[f32; 3]>,
        scale: Option<[f32; 3]>,
    ) -> Result<Value> {
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        if let Some(p) = position {
            ent.position = Vec3::from_array(p);
        }
        if let Some(r) = rotation {
            ent.rotation_deg = Vec3::from_array(r);
        }
        if let Some(s) = scale {
            ent.scale = Vec3::from_array(s);
        }
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "position": [ent.position.x, ent.position.y, ent.position.z],
            "rotation_deg": [ent.rotation_deg.x, ent.rotation_deg.y, ent.rotation_deg.z],
            "scale": [ent.scale.x, ent.scale.y, ent.scale.z],
        }))
    }

    fn entity_set_color(
        &mut self,
        id: u64,
        color: Option<[f32; 3]>,
        visible: Option<bool>,
    ) -> Result<Value> {
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        if let Some(c) = color {
            ent.color = [
                c[0].clamp(0.0, 1.0),
                c[1].clamp(0.0, 1.0),
                c[2].clamp(0.0, 1.0),
            ];
        }
        if let Some(v) = visible {
            ent.visible = v;
        }
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "color": ent.color,
            "visible": ent.visible,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn entity_set_material(
        &mut self,
        id: u64,
        color: Option<[f32; 3]>,
        roughness: Option<f32>,
        metallic: Option<f32>,
        ao: Option<f32>,
        normal_map: Option<bool>,
        opacity: Option<f32>,
    ) -> Result<Value> {
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        if let Some(c) = color {
            ent.color = [
                c[0].clamp(0.0, 1.0),
                c[1].clamp(0.0, 1.0),
                c[2].clamp(0.0, 1.0),
            ];
        }
        if let Some(r) = roughness {
            ent.roughness = r.clamp(0.04, 1.0);
        }
        if let Some(m) = metallic {
            ent.metallic = m.clamp(0.0, 1.0);
        }
        if let Some(a) = ao {
            ent.ao = a.clamp(0.0, 1.0);
        }
        if let Some(nm) = normal_map {
            ent.normal_map = nm;
        }
        if let Some(o) = opacity {
            ent.opacity = o.clamp(0.0, 1.0);
        }
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "color": ent.color,
            "roughness": ent.roughness,
            "metallic": ent.metallic,
            "ao": ent.ao,
            "normal_map": ent.normal_map,
            "opacity": ent.opacity,
        }))
    }

    fn entity_delete(&mut self, id: u64) -> Result<Value> {
        let before = self.scene.entities.len();
        self.scene.entities.retain(|e| e.id != id);
        if self.scene.entities.len() == before {
            return Err(anyhow!("Entity with id={id} not found"));
        }
        Ok(json!({
            "deleted_id": id,
            "remaining_entities": self.scene.entities.len(),
        }))
    }

    fn entity_duplicate(&mut self, id: u64, offset: Option<[f32; 3]>) -> Result<Value> {
        let source_pos = self
            .scene
            .entities
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.position)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let new_id = self
            .scene
            .duplicate_entity(id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == new_id)
            .context("Duplicated entity missing")?;
        if let Some(off) = offset {
            ent.position = source_pos + Vec3::from_array(off);
        }
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "position": [ent.position.x, ent.position.y, ent.position.z],
        }))
    }

    fn entity_rename(&mut self, id: u64, name: &str) -> Result<Value> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("Entity name cannot be empty"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        ent.name = trimmed.to_string();
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
        }))
    }

    fn entity_find(&self, query: &str) -> Value {
        let needle = query.trim().to_ascii_lowercase();
        let matches: Vec<Value> = self
            .scene
            .entities
            .iter()
            .filter(|e| needle.is_empty() || e.name.to_ascii_lowercase().contains(&needle))
            .map(|e| {
                json!({
                    "id": e.id,
                    "name": e.name,
                    "position": [e.position.x, e.position.y, e.position.z],
                    "visible": e.visible,
                })
            })
            .collect();
        json!({
            "count": matches.len(),
            "matches": matches,
        })
    }

    fn agent_camera_get(&self) -> Value {
        let fwd = self.agent_camera.forward();
        json!({
            "position": [self.agent_camera.position.x, self.agent_camera.position.y, self.agent_camera.position.z],
            "forward": [fwd.x, fwd.y, fwd.z],
            "yaw_deg": self.agent_camera.yaw.to_degrees(),
            "pitch_deg": self.agent_camera.pitch.to_degrees(),
            "fov_deg": self.agent_camera.fov_y_radians.to_degrees(),
        })
    }

    fn agent_camera_set(&mut self, pos: Vec3, target: Vec3, fov_deg: f32) -> Value {
        self.agent_camera.position = pos;
        let dir = (target - pos).normalize_or_zero();
        if dir.length_squared() > 0.0 {
            self.agent_camera.yaw = dir.z.atan2(dir.x);
            self.agent_camera.pitch = dir.y.clamp(-0.999, 0.999).asin();
        }
        self.agent_camera.fov_y_radians = fov_deg.clamp(15.0, 120.0).to_radians();
        self.agent_camera_get()
    }

    fn agent_camera_move(
        &mut self,
        forward: f32,
        right: f32,
        up: f32,
        yaw_delta_deg: f32,
        pitch_delta_deg: f32,
    ) -> Value {
        self.agent_camera.yaw += yaw_delta_deg.to_radians();
        let max_pitch = 89.0_f32.to_radians();
        self.agent_camera.pitch =
            (self.agent_camera.pitch + pitch_delta_deg.to_radians()).clamp(-max_pitch, max_pitch);
        let fwd = self.agent_camera.forward();
        let rgt = self.agent_camera.right();
        self.agent_camera.position += fwd * forward + rgt * right + Vec3::Y * up;
        self.agent_camera_get()
    }

    fn agent_camera_focus_entity(&mut self, id: u64, distance: f32) -> Result<Value> {
        let ent = self
            .scene
            .entities
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let target = self.scene.world_position(ent.id);
        let extent = ent.scale.abs().max_element().max(1.0);
        let dist = if distance > 0.1 {
            distance
        } else {
            extent * 2.8
        };
        let fwd = self.agent_camera.forward();
        self.agent_camera.position = target - fwd * dist;
        Ok(self.agent_camera_get())
    }

    fn agent_camera_render(
        &mut self,
        width: u32,
        height: u32,
        output_path: &Path,
        shading_mode: ShadingMode,
    ) -> Result<Value> {
        let saved = self.camera.clone();
        let aspect = width as f32 / height.max(1) as f32;
        if (0.25..=4.0).contains(&aspect) {
            self.agent_aspect = aspect;
        }
        self.camera = self.agent_camera.clone();
        let res = self.render_frame(width, height, output_path, shading_mode);
        self.camera = saved;
        res
    }

    fn component_add(&mut self, id: u64, component: &str) -> Result<Value> {
        let comp = component.trim();
        if comp.is_empty() {
            return Err(anyhow!("Component name cannot be empty"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        match comp.to_ascii_lowercase().as_str() {
            "mesh" | "mesh renderer" => ent.has_mesh_renderer = true,
            "rigidbody" => {
                ent.rigidbody
                    .get_or_insert_with(cairn_scene::RigidbodyComponent::default);
            }
            "collider" | "box collider" => {
                ent.box_collider
                    .get_or_insert_with(cairn_scene::BoxColliderComponent::default);
            }
            "light" => {
                ent.light
                    .get_or_insert_with(cairn_scene::LightComponent::default);
            }
            "camera" => {
                ent.camera_component
                    .get_or_insert_with(cairn_scene::CameraComponent::default);
            }
            "script" => {
                ent.script
                    .get_or_insert_with(cairn_scene::ScriptComponent::default);
            }
            "audio" | "audio source" => {
                ent.audio_source
                    .get_or_insert_with(cairn_scene::AudioSourceComponent::default);
            }
            "health" => {
                ent.health.get_or_insert_with(HealthComponent::default);
            }
            "trigger" | "trigger volume" => {
                ent.trigger
                    .get_or_insert_with(TriggerVolumeComponent::default);
            }
            "checkpoint" => {
                let checkpoint_id = ent.id;
                let pos = ent.position;
                ent.checkpoint.get_or_insert_with(|| {
                    CheckpointComponent::new(checkpoint_id, 1, SpawnTransform::from_position(pos))
                        .with_radius(2.0)
                });
            }
            "spawner" => {
                let origin = ent.position;
                ent.spawner.get_or_insert_with(|| {
                    let mut spawner = SpawnerComponent::default().with_origin(origin);
                    spawner.add_wave(SpawnWave::new("Wave", vec![SpawnEntry::new("Cube", 3)]));
                    spawner
                });
            }
            _ => {
                let s = comp.to_string();
                if !ent.extra_components.contains(&s) {
                    ent.extra_components.push(s);
                }
            }
        }
        Ok(json!({
            "id": ent.id,
            "added": comp,
            "extra_components": ent.extra_components,
        }))
    }

    fn component_remove(&mut self, id: u64, component: &str) -> Result<Value> {
        let comp = component.trim();
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        match comp.to_ascii_lowercase().as_str() {
            "mesh" | "mesh renderer" => ent.has_mesh_renderer = false,
            "rigidbody" => ent.rigidbody = None,
            "collider" | "box collider" => ent.box_collider = None,
            "light" => ent.light = None,
            "camera" => ent.camera_component = None,
            "script" => ent.script = None,
            "audio" | "audio source" => ent.audio_source = None,
            "health" => ent.health = None,
            "trigger" | "trigger volume" => ent.trigger = None,
            "checkpoint" => ent.checkpoint = None,
            "spawner" => ent.spawner = None,
            _ => ent
                .extra_components
                .retain(|c| !c.eq_ignore_ascii_case(comp)),
        }
        Ok(json!({
            "id": ent.id,
            "removed": comp,
            "extra_components": ent.extra_components,
        }))
    }

    fn entity_components(&self, id: u64) -> Result<Value> {
        let ent = self
            .scene
            .entities
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let mut list = vec!["Transform".to_string()];
        if ent.has_mesh_renderer {
            list.push("Mesh Renderer".to_string());
        }
        if ent.rigidbody.is_some() {
            list.push("Rigidbody".to_string());
        }
        if ent.box_collider.is_some() {
            list.push("Box Collider".to_string());
        }
        if ent.light.is_some() {
            list.push("Light".to_string());
        }
        if ent.camera_component.is_some() {
            list.push("Camera".to_string());
        }
        if ent.script.is_some() {
            list.push("Script".to_string());
        }
        if ent.audio_source.is_some() {
            list.push("Audio Source".to_string());
        }
        if ent.health.is_some() {
            list.push("Health".to_string());
        }
        if ent.trigger.is_some() {
            list.push("Trigger Volume".to_string());
        }
        if ent.checkpoint.is_some() {
            list.push("Checkpoint".to_string());
        }
        if ent.spawner.is_some() {
            list.push("Spawner".to_string());
        }
        list.extend(ent.extra_components.iter().cloned());
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "count": list.len(),
            "components": list,
        }))
    }

    fn entity_add_health(&mut self, id: u64, max_hp: f32) -> Result<Value> {
        if !max_hp.is_finite() {
            return Err(anyhow!("max_hp must be a finite number"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let health = HealthComponent::new(max_hp);
        let payload = json!({
            "id": ent.id,
            "name": ent.name,
            "max_hp": health.max_hp,
            "hp": health.hp,
            "alive": health.alive,
        });
        ent.health = Some(health);
        Ok(payload)
    }

    fn entity_add_trigger(
        &mut self,
        id: u64,
        half_extent: f32,
        damage_per_second: f32,
    ) -> Result<Value> {
        if !half_extent.is_finite() {
            return Err(anyhow!("half_extent must be a finite number"));
        }
        if !damage_per_second.is_finite() {
            return Err(anyhow!("damage_per_second must be a finite number"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let extent = half_extent.max(0.0);
        let dps = damage_per_second.max(0.0);
        let mut trigger = TriggerVolumeComponent::new(TriggerShape::Box {
            half_extents: Vec3::splat(extent),
        });
        trigger.damage_per_second = dps;
        ent.trigger = Some(trigger);
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "half_extent": [extent, extent, extent],
            "damage_per_second": dps,
        }))
    }

    fn entity_add_checkpoint(&mut self, id: u64, order: u32, radius: f32) -> Result<Value> {
        if !radius.is_finite() {
            return Err(anyhow!("radius must be a finite number"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let radius = radius.max(0.0);
        let checkpoint =
            CheckpointComponent::new(id, order, SpawnTransform::from_position(ent.position))
                .with_radius(radius);
        let payload = json!({
            "id": ent.id,
            "name": ent.name,
            "order": checkpoint.order,
            "radius": checkpoint.activation_radius,
            "position": [
                checkpoint.trigger_position.x,
                checkpoint.trigger_position.y,
                checkpoint.trigger_position.z
            ],
        });
        ent.checkpoint = Some(checkpoint);
        Ok(payload)
    }

    fn entity_add_spawner(
        &mut self,
        id: u64,
        prefab_name: &str,
        count: u32,
        cooldown: f32,
    ) -> Result<Value> {
        let prefab_name = prefab_name.trim();
        if prefab_name.is_empty() {
            return Err(anyhow!("prefab_name cannot be empty"));
        }
        if !cooldown.is_finite() {
            return Err(anyhow!("cooldown must be a finite number"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let cooldown = cooldown.max(0.0);
        let mut spawner = SpawnerComponent::default().with_origin(ent.position);
        spawner.cooldown_seconds = cooldown;
        spawner.max_active = count.max(1);
        spawner.add_wave(SpawnWave::new(
            "Wave",
            vec![SpawnEntry::new(prefab_name, count)],
        ));
        ent.spawner = Some(spawner);
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "prefab_name": prefab_name,
            "count": count,
            "cooldown": cooldown,
        }))
    }

    fn entity_set_mesh_path(&mut self, id: u64, path: &str) -> Result<Value> {
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let stored = {
            let trimmed = path.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        ent.mesh_path = stored.clone();
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "mesh_path": stored,
        }))
    }

    fn entity_set_audio_clip(
        &mut self,
        id: u64,
        clip: &str,
        play_on_awake: bool,
        looping: bool,
        volume: f32,
    ) -> Result<Value> {
        if !volume.is_finite() {
            return Err(anyhow!("volume must be a finite number"));
        }
        let ent = self
            .scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or_else(|| anyhow!("Entity with id={id} not found"))?;
        let volume = volume.max(0.0);
        let clip = clip.to_string();
        ent.audio_source = Some(cairn_scene::AudioSourceComponent {
            clip: clip.clone(),
            volume,
            looping,
            play_on_awake,
        });
        Ok(json!({
            "id": ent.id,
            "name": ent.name,
            "clip": clip,
            "play_on_awake": play_on_awake,
            "looping": looping,
            "volume": volume,
        }))
    }

    fn scene_diagnostics(&self) -> Value {
        let mut nan_transforms = Vec::new();
        let mut orphan_parents = Vec::new();
        let mut zero_scales = Vec::new();
        let ids: std::collections::HashSet<u64> =
            self.scene.entities.iter().map(|e| e.id).collect();
        let mut total_extra_components = 0usize;
        for e in &self.scene.entities {
            if !e.position.is_finite() || !e.rotation_deg.is_finite() || !e.scale.is_finite() {
                nan_transforms.push(e.id);
            }
            if e.scale.abs().min_element() < 1e-4 {
                zero_scales.push(e.id);
            }
            if let Some(pid) = e.parent_id
                && !ids.contains(&pid)
            {
                orphan_parents.push(e.id);
            }
            total_extra_components += e.extra_components.len();
        }
        json!({
            "entity_count": self.scene.entities.len(),
            "total_extra_components": total_extra_components,
            "nan_transforms": nan_transforms,
            "zero_scales": zero_scales,
            "orphan_parents": orphan_parents,
            "healthy": nan_transforms.is_empty() && orphan_parents.is_empty(),
        })
    }

    fn export_glb(&self, path: &Path) -> Result<Value> {
        self.scene.export_glb(path)?;
        Ok(json!({
            "status": "exported",
            "path": path.display().to_string(),
            "entity_count": self.scene.entities.iter().filter(|e| e.visible).count(),
        }))
    }

    fn export_obj(&self, path: &Path) -> Result<Value> {
        self.scene.export_obj(path)?;
        Ok(json!({
            "status": "exported",
            "path": path.display().to_string(),
            "entity_count": self.scene.entities.iter().filter(|e| e.visible).count(),
        }))
    }

    fn set_environment(
        &mut self,
        sun_azimuth_deg: Option<f32>,
        sun_elevation_deg: Option<f32>,
        sky_color: Option<[f32; 3]>,
        sun_color: Option<[f32; 3]>,
    ) -> Value {
        if sun_azimuth_deg.is_some() || sun_elevation_deg.is_some() {
            let az = sun_azimuth_deg.unwrap_or(215.0).to_radians();
            let el = sun_elevation_deg
                .unwrap_or(58.0)
                .clamp(5.0, 89.0)
                .to_radians();
            self.scene.sun_direction =
                Vec3::new(el.cos() * az.cos(), -el.sin(), el.cos() * az.sin()).normalize();
        }
        if let Some(sky) = sky_color {
            self.scene.sky_color = [
                sky[0].clamp(0.0, 1.0),
                sky[1].clamp(0.0, 1.0),
                sky[2].clamp(0.0, 1.0),
            ];
        }
        if let Some(sun) = sun_color {
            self.scene.sun_color = [
                sun[0].clamp(0.0, 1.0),
                sun[1].clamp(0.0, 1.0),
                sun[2].clamp(0.0, 1.0),
            ];
        }
        json!({
            "sun_direction": [
                self.scene.sun_direction.x,
                self.scene.sun_direction.y,
                self.scene.sun_direction.z
            ],
            "sky_color": self.scene.sky_color,
            "sun_color": self.scene.sun_color,
        })
    }

    fn spawn_procedural_cairn(&mut self, x: f32, z: f32, seed: u64) -> Value {
        let capstone_id = self.scene.spawn_procedural_cairn(x, z, seed);
        json!({
            "capstone_id": capstone_id,
            "x": x,
            "z": z,
            "seed": seed,
            "entity_count": self.scene.entities.len(),
        })
    }

    fn raycast(&self, uv_x: f32, uv_y: f32, aspect: f32) -> Value {
        let uv = glam::Vec2::new(uv_x.clamp(0.0, 1.0), uv_y.clamp(0.0, 1.0));
        let (origin, dir) = self.camera.screen_ray(uv, aspect.max(0.01));
        let hit_id = self.scene.pick_entity(origin, dir);
        let hit_entity = hit_id.and_then(|id| self.scene.entities.iter().find(|e| e.id == id));
        json!({
            "hit_id": hit_id,
            "hit_name": hit_entity.map(|e| e.name.as_str()),
            "ray_origin": [origin.x, origin.y, origin.z],
            "ray_dir": [dir.x, dir.y, dir.z],
        })
    }

    fn scene_bounds(&self) -> Value {
        match self.scene.bounds() {
            Some((min_v, max_v)) => {
                let center = (min_v + max_v) * 0.5;
                let extent = (max_v - min_v).max_element();
                json!({
                    "empty": false,
                    "min": [min_v.x, min_v.y, min_v.z],
                    "max": [max_v.x, max_v.y, max_v.z],
                    "center": [center.x, center.y, center.z],
                    "extent": extent,
                })
            }
            None => json!({ "empty": true }),
        }
    }

    fn camera_frame_scene(&mut self, fov_deg: Option<f32>) -> Value {
        if let Some(fov) = fov_deg {
            self.camera.fov_y_radians = fov.clamp(15.0, 120.0).to_radians();
        }
        if let Some((min_v, max_v)) = self.scene.bounds() {
            let center = (min_v + max_v) * 0.5;
            let extent = ((max_v - min_v).length() * 0.35).max(2.0);
            self.camera.focus_on(center, extent);
            json!({
                "framed": true,
                "center": [center.x, center.y, center.z],
                "camera_position": [self.camera.position.x, self.camera.position.y, self.camera.position.z],
                "fov_deg": self.camera.fov_y_radians.to_degrees(),
            })
        } else {
            json!({ "framed": false })
        }
    }

    fn camera_set(&mut self, position: [f32; 3], target: [f32; 3], fov_deg: f32) -> Value {
        let pos = Vec3::from_array(position);
        let tgt = Vec3::from_array(target);
        let dir = (tgt - pos).normalize_or_zero();
        if dir.length_squared() > 0.0 {
            self.camera.yaw = dir.z.atan2(dir.x);
            let max_pitch = 89.0_f32.to_radians();
            self.camera.pitch = dir.y.clamp(-1.0, 1.0).asin().clamp(-max_pitch, max_pitch);
        }
        self.camera.position = pos;
        self.camera.fov_y_radians = fov_deg.clamp(15.0, 120.0).to_radians();
        json!({
            "position": position,
            "target": target,
            "fov_deg": self.camera.fov_y_radians.to_degrees(),
            "yaw_deg": self.camera.yaw.to_degrees(),
            "pitch_deg": self.camera.pitch.to_degrees(),
        })
    }

    fn step_frames(&mut self, n: u64, dt: f64) -> Value {
        let safe_dt = dt.max(0.0);
        for _ in 0..n {
            self.sim_time += safe_dt;
            self.frame_count += 1;
        }
        json!({
            "stepped_frames": n,
            "dt": safe_dt,
            "sim_time": self.sim_time,
            "frame_count": self.frame_count,
        })
    }

    fn render_frame(
        &mut self,
        width: u32,
        height: u32,
        output_path: &Path,
        shading_mode: ShadingMode,
    ) -> Result<Value> {
        let w = width.clamp(16, 4096);
        let h = height.clamp(16, 4096);
        self.ensure_headless_renderer(w, h)?;
        let gpu = self.gpu.as_ref().context("Headless GPU not initialized")?;
        let renderer = self
            .renderer
            .as_mut()
            .context("SceneRenderer not initialized")?;
        renderer.render_to_png(
            &gpu.device,
            &gpu.queue,
            w,
            h,
            &self.camera,
            &self.scene,
            shading_mode,
            output_path,
        )?;
        Ok(json!({
            "width": w,
            "height": h,
            "shading_mode": shading_mode.label(),
            "output_path": output_path.display().to_string(),
        }))
    }
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "load_scene",
            "description": "Load a Cairn Engine scene (.cairn_scene.json) or project directory/manifest (project.cairn).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Path to scene file, project.cairn, or project directory" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "create_project",
            "description": "Scaffold a new Cairn Engine project directory on disk and load its entry scene.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Target project directory path" },
                    "name": { "type": "string", "description": "Project display name" },
                    "template": {
                        "type": "string",
                        "enum": ["demo", "empty"],
                        "description": "Optional starter template (defaults to demo)"
                    }
                },
                "required": ["path", "name"]
            }
        },
        {
            "name": "scene_tree",
            "description": "Return the current scene hierarchy, entity transforms, and camera state as JSON.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "scene_reset",
            "description": "Reset the active scene, camera, and simulation counters to the default demo scene.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "entity_spawn",
            "description": "Spawn a new Cube entity in the active scene at the given world position.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "position": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 3,
                        "maxItems": 3
                    }
                },
                "required": ["name", "position"]
            }
        },
        {
            "name": "batch_spawn",
            "description": "Spawn multiple Cube entities with optional scale and color per entity. The whole batch is validated before creating any entities.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entities": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                                "scale": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                                "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }
                            },
                            "required": ["name", "position"]
                        }
                    }
                },
                "required": ["entities"]
            }
        },
        {
            "name": "entity_set_transform",
            "description": "Update position, Euler rotation (degrees), and/or scale for an entity by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "rotation": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "scale": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }
                },
                "required": ["id"]
            }
        },
        {
            "name": "camera_set",
            "description": "Position the 3D camera, aim it at target, and set vertical FOV in degrees.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "target": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "fov_deg": { "type": "number" }
                },
                "required": ["position", "target", "fov_deg"]
            }
        },
        {
            "name": "step_frames",
            "description": "Advance simulation time by n frames of dt seconds each.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "n": { "type": "integer", "minimum": 0 },
                    "dt": { "type": "number", "minimum": 0 }
                },
                "required": ["n", "dt"]
            }
        },
        {
            "name": "render_frame",
            "description": "Render the current scene in headless wgpu mode (Rgba8UnormSrgb) and save to a PNG file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "width": { "type": "integer", "minimum": 16 },
                    "height": { "type": "integer", "minimum": 16 },
                    "output_path": { "type": "string" },
                    "shading_mode": {
                        "type": "string",
                        "enum": ["shaded", "wireframe", "shaded_wire", "unlit", "normals", "depth", "indirect_diffuse", "sun_visibility", "path_traced"],
                        "description": "Optional shading mode (defaults to shaded)"
                    }
                },
                "required": ["width", "height", "output_path"]
            }
        },
        {
            "name": "save_scene",
            "description": "Save the current scene to disk (defaults to the last loaded scene path if path is omitted).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Optional output scene file path" }
                }
            }
        },
        {
            "name": "entity_set_color",
            "description": "Update RGB albedo color ([0..1]^3) and/or visibility for an entity by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "visible": { "type": "boolean" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "entity_set_material",
            "description": "Update PBR material properties (color, roughness, metallic, ao, normal_map, opacity) for an entity by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "roughness": { "type": "number", "minimum": 0.04, "maximum": 1.0 },
                    "metallic": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "ao": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "normal_map": { "type": "boolean" },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0 }
                },
                "required": ["id"]
            }
        },
        {
            "name": "entity_delete",
            "description": "Delete an entity from the active scene by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "entity_duplicate",
            "description": "Duplicate an entity by id with an optional [x, y, z] position offset.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "offset": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }
                },
                "required": ["id"]
            }
        },
        {
            "name": "entity_rename",
            "description": "Rename an entity in the active scene by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "name": { "type": "string" }
                },
                "required": ["id", "name"]
            }
        },
        {
            "name": "entity_find",
            "description": "Find entities whose names match a case-insensitive substring.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name_contains": { "type": "string" }
                },
                "required": ["name_contains"]
            }
        },
        {
            "name": "export_glb",
            "description": "Export visible entities in the current scene to a glTF 2.0 binary (.glb) file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "export_obj",
            "description": "Export visible entities in the current scene to a Wavefront OBJ (.obj) file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "set_environment",
            "description": "Update sun azimuth/elevation (degrees), sky_color, and/or sun_color in the active scene.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sun_azimuth_deg": { "type": "number" },
                    "sun_elevation_deg": { "type": "number" },
                    "sky_color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "sun_color": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 }
                }
            }
        },
        {
            "name": "spawn_procedural_cairn",
            "description": "Spawn a balanced 5-stone procedural cairn stack at (x, z) with an optional deterministic seed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "z": { "type": "number" },
                    "seed": { "type": "integer" }
                },
                "required": ["x", "z"]
            }
        },
        {
            "name": "raycast",
            "description": "Cast a picking ray from normalized viewport UV coordinates (0..1) and return the hit entity if any.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "uv_x": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "uv_y": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "aspect": { "type": "number", "minimum": 0.1 }
                },
                "required": ["uv_x", "uv_y"]
            }
        },
        {
            "name": "scene_bounds",
            "description": "Compute the world-space AABB (min, max, center, extent) of all visible entities.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "camera_frame_scene",
            "description": "Automatically frame all visible entities in the scene using Scene::bounds(), optionally setting vertical FOV.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fov_deg": { "type": "number" }
                }
            }
        },
        {
            "name": "check_shaders",
            "description": "Validate a WGSL shader file with naga and return a readable location error if invalid.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }
        },
        {
            "name": "agent_presence_connect",
            "description": "Pair this dedicated agent camera with a consenting local editor displaying the same saved scene. Use only a port and token supplied by the editor's View > Agent Presence panel. Token is in-memory and this does not control editor/game camera.",
            "inputSchema": {
                "type":"object", "properties":{
                    "port":{"type":"integer","minimum":1,"maximum":65535},
                    "token":{"type":"string","minLength":32,"maxLength":32},
                    "label":{"type":"string","maxLength":40}
                }, "required":["port","token"]
            }
        },
        {
            "name":"agent_presence_disconnect",
            "description":"Disconnect agent presence and remove its editor camera marker.",
            "inputSchema":{"type":"object","properties":{}}
        },
        {
            "name":"agent_presence_status",
            "description":"Report whether this agent has a paired local editor session. No token is exposed.",
            "inputSchema":{"type":"object","properties":{}}
        },
        {
            "name": "agent_camera_get",
            "description": "Get the dedicated MCP agent camera pose (independent from user/game Main Camera).",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "agent_camera_set",
            "description": "Position and aim the dedicated MCP agent camera without disturbing Main Camera.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "target": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                    "fov_deg": { "type": "number" }
                },
                "required": ["position", "target"]
            }
        },
        {
            "name": "agent_camera_move",
            "description": "Fly the dedicated MCP agent camera relative to its current orientation.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "forward": { "type": "number" },
                    "right": { "type": "number" },
                    "up": { "type": "number" },
                    "yaw_delta_deg": { "type": "number" },
                    "pitch_delta_deg": { "type": "number" }
                }
            }
        },
        {
            "name": "agent_camera_focus_entity",
            "description": "Focus the dedicated MCP agent camera on an entity by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "distance": { "type": "number" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "agent_camera_render",
            "description": "Render an offscreen PNG specifically from the dedicated MCP agent camera.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "output_path": { "type": "string" },
                    "shading_mode": { "type": "string" }
                },
                "required": ["output_path"]
            }
        },
        {
            "name": "component_add",
            "description": "Attach any built-in or extra component to an entity by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "component": { "type": "string" }
                },
                "required": ["id", "component"]
            }
        },
        {
            "name": "component_remove",
            "description": "Remove a built-in or extra component from an entity by id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "component": { "type": "string" }
                },
                "required": ["id", "component"]
            }
        },
        {
            "name": "entity_components",
            "description": "List all built-in and extra components attached to an entity.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" }
                },
                "required": ["id"]
            }
        },
        {
            "name": "scene_diagnostics",
            "description": "Check scene health: NaN transforms, zero scales, orphan parents, and component counts.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "entity_add_health",
            "description": "Attach a HealthComponent to an entity, starting at full max_hp.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "max_hp": { "type": "number", "minimum": 0 }
                },
                "required": ["id", "max_hp"]
            }
        },
        {
            "name": "entity_add_trigger",
            "description": "Attach a box TriggerVolumeComponent. half_extent is applied on X, Y, and Z. damage_per_second of 0 only reports overlap.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "half_extent": { "type": "number", "minimum": 0 },
                    "damage_per_second": { "type": "number", "minimum": 0 }
                },
                "required": ["id", "half_extent", "damage_per_second"]
            }
        },
        {
            "name": "entity_add_checkpoint",
            "description": "Attach a CheckpointComponent centered on the entity, with progression order and activation radius.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "order": { "type": "integer", "minimum": 0 },
                    "radius": { "type": "number", "minimum": 0 }
                },
                "required": ["id", "order", "radius"]
            }
        },
        {
            "name": "entity_add_spawner",
            "description": "Attach a SpawnerComponent that emits count copies of prefab_name with the given cooldown in seconds.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "prefab_name": { "type": "string" },
                    "count": { "type": "integer", "minimum": 0 },
                    "cooldown": { "type": "number", "minimum": 0 }
                },
                "required": ["id", "prefab_name", "count", "cooldown"]
            }
        },
        {
            "name": "entity_set_mesh_path",
            "description": "Store a glTF or glb path string on the entity. Does not parse or load the file. An empty path clears it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" }
                },
                "required": ["id", "path"]
            }
        },
        {
            "name": "entity_set_audio_clip",
            "description": "Set the AudioSourceComponent clip path and playback flags. Stores the clip string without loading audio.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "clip": { "type": "string" },
                    "play_on_awake": { "type": "boolean" },
                    "looping": { "type": "boolean" },
                    "volume": { "type": "number", "minimum": 0 }
                },
                "required": ["id", "clip", "play_on_awake", "looping", "volume"]
            }
        }
    ])
}

fn parse_shading_mode(raw: Option<&str>) -> Result<ShadingMode> {
    match raw.unwrap_or("shaded") {
        "shaded" => Ok(ShadingMode::Shaded),
        "wireframe" => Ok(ShadingMode::Wireframe),
        "shaded_wire" => Ok(ShadingMode::ShadedWire),
        "unlit" => Ok(ShadingMode::Unlit),
        "normals" => Ok(ShadingMode::Normals),
        "depth" => Ok(ShadingMode::ViewDepth),
        "indirect_diffuse" => Ok(ShadingMode::IndirectDiffuse),
        "sun_visibility" => Ok(ShadingMode::SunVisibility),
        "path_traced" => Ok(ShadingMode::PathTraced),
        other => Err(anyhow!(
            "Invalid shading_mode '{other}' (expected shaded, wireframe, shaded_wire, unlit, normals, depth, indirect_diffuse, sun_visibility, or path_traced)"
        )),
    }
}

fn parse_vec3_arg(val: &Value, key: &str) -> Result<[f32; 3]> {
    let arr = val
        .get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("Missing array parameter '{key}'"))?;
    if arr.len() != 3 {
        return Err(anyhow!("Parameter '{key}' must have exactly 3 numbers"));
    }
    Ok([
        arr[0].as_f64().context("Invalid x")? as f32,
        arr[1].as_f64().context("Invalid y")? as f32,
        arr[2].as_f64().context("Invalid z")? as f32,
    ])
}

fn dispatch_tool(state: &mut McpEngineState, name: &str, args: &Value) -> Result<Value> {
    match name {
        "load_scene" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'path'"))?;
            state.load_scene(Path::new(path))
        }
        "create_project" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'path'"))?;
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'name'"))?;
            let tpl = match args
                .get("template")
                .and_then(|v| v.as_str())
                .unwrap_or("demo")
            {
                "empty" => ProjectTemplate::Empty3DWorld,
                _ => ProjectTemplate::Cairn3DDemo,
            };
            state.create_project(Path::new(path), name, tpl)
        }
        "save_scene" => {
            let path = args.get("path").and_then(|v| v.as_str()).map(Path::new);
            state.save_scene(path)
        }
        "entity_set_color" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let color = args
                .get("color")
                .is_some()
                .then(|| parse_vec3_arg(args, "color"))
                .transpose()?;
            let visible = args.get("visible").and_then(|v| v.as_bool());
            state.entity_set_color(id, color, visible)
        }
        "entity_set_material" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let color = args
                .get("color")
                .is_some()
                .then(|| parse_vec3_arg(args, "color"))
                .transpose()?;
            let roughness = args
                .get("roughness")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            let metallic = args
                .get("metallic")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            let ao = args.get("ao").and_then(|v| v.as_f64()).map(|v| v as f32);
            let normal_map = args.get("normal_map").and_then(|v| v.as_bool());
            let opacity = args
                .get("opacity")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            state.entity_set_material(id, color, roughness, metallic, ao, normal_map, opacity)
        }
        "entity_delete" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            state.entity_delete(id)
        }
        "entity_duplicate" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let offset = args
                .get("offset")
                .is_some()
                .then(|| parse_vec3_arg(args, "offset"))
                .transpose()?;
            state.entity_duplicate(id, offset)
        }
        "entity_rename" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'name'"))?;
            state.entity_rename(id, name)
        }
        "entity_find" => {
            let query = args
                .get("name_contains")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'name_contains'"))?;
            Ok(state.entity_find(query))
        }
        "export_glb" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'path'"))?;
            state.export_glb(Path::new(path))
        }
        "export_obj" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'path'"))?;
            state.export_obj(Path::new(path))
        }
        "set_environment" => {
            let az = args
                .get("sun_azimuth_deg")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            let el = args
                .get("sun_elevation_deg")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            let sky = args
                .get("sky_color")
                .is_some()
                .then(|| parse_vec3_arg(args, "sky_color"))
                .transpose()?;
            let sun = args
                .get("sun_color")
                .is_some()
                .then(|| parse_vec3_arg(args, "sun_color"))
                .transpose()?;
            Ok(state.set_environment(az, el, sky, sun))
        }
        "spawn_procedural_cairn" => {
            let x = args
                .get("x")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'x'"))? as f32;
            let z = args
                .get("z")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'z'"))? as f32;
            let seed = args.get("seed").and_then(|v| v.as_u64()).unwrap_or(42);
            Ok(state.spawn_procedural_cairn(x, z, seed))
        }
        "raycast" => {
            let uv_x = args
                .get("uv_x")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'uv_x'"))?
                as f32;
            let uv_y = args
                .get("uv_y")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'uv_y'"))?
                as f32;
            let aspect = args
                .get("aspect")
                .and_then(|v| v.as_f64())
                .unwrap_or(16.0 / 9.0) as f32;
            Ok(state.raycast(uv_x, uv_y, aspect))
        }
        "scene_bounds" => Ok(state.scene_bounds()),
        "camera_frame_scene" => {
            let fov = args
                .get("fov_deg")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);
            Ok(state.camera_frame_scene(fov))
        }
        "scene_tree" => Ok(state.scene_tree()),
        "scene_reset" => Ok(state.scene_reset()),
        "entity_spawn" => {
            let ent_name = args
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'name'"))?
                .to_string();
            let pos = parse_vec3_arg(args, "position")?;
            Ok(state.entity_spawn(ent_name, pos))
        }
        "batch_spawn" => {
            let items = args
                .get("entities")
                .and_then(|v| v.as_array())
                .ok_or_else(|| anyhow!("Missing array parameter 'entities'"))?;
            state.batch_spawn(items)
        }
        "entity_set_transform" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let pos = args
                .get("position")
                .is_some()
                .then(|| parse_vec3_arg(args, "position"))
                .transpose()?;
            let rot = args
                .get("rotation")
                .is_some()
                .then(|| parse_vec3_arg(args, "rotation"))
                .transpose()?;
            let scale = args
                .get("scale")
                .is_some()
                .then(|| parse_vec3_arg(args, "scale"))
                .transpose()?;
            state.entity_set_transform(id, pos, rot, scale)
        }
        "camera_set" => {
            let pos = parse_vec3_arg(args, "position")?;
            let target = parse_vec3_arg(args, "target")?;
            let fov_deg = args
                .get("fov_deg")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'fov_deg'"))?
                as f32;
            Ok(state.camera_set(pos, target, fov_deg))
        }
        "step_frames" => {
            let n = args
                .get("n")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'n'"))?;
            let dt = args
                .get("dt")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'dt'"))?;
            Ok(state.step_frames(n, dt))
        }
        "render_frame" => {
            let width = args
                .get("width")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'width'"))?
                as u32;
            let height = args
                .get("height")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'height'"))?
                as u32;
            let output_path = args
                .get("output_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'output_path'"))?;
            let mode = parse_shading_mode(args.get("shading_mode").and_then(|v| v.as_str()))?;
            state.render_frame(width, height, &PathBuf::from(output_path), mode)
        }
        "check_shaders" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'path'"))?;
            validate_wgsl_file(Path::new(path))?;
            Ok(json!({
                "status": "valid",
                "path": path,
            }))
        }
        "agent_presence_connect" => {
            let port = args
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|n| u16::try_from(n).ok())
                .context("Invalid local port")?;
            let token = args
                .get("token")
                .and_then(Value::as_str)
                .context("Missing pairing token")?;
            let label = args.get("label").and_then(Value::as_str).unwrap_or("Agent");
            let path = state
                .loaded_scene_path
                .as_deref()
                .context("Load the same saved scene as the editor first")?;
            let key = scene_key(path)?;
            let publisher = Publisher::new(port, token, label)?;
            publisher.send(
                key.clone(),
                Some(Pose::from_camera(&state.agent_camera, state.agent_aspect)?),
            )?;
            state.detach_presence();
            state.presence = Some((publisher, key));
            Ok(json!({"paired":true,"message":"Editor acknowledged agent camera"}))
        }
        "agent_presence_disconnect" => {
            state.detach_presence();
            Ok(json!({"paired":false}))
        }
        "agent_presence_status" => Ok(json!({"paired":state.presence.is_some()})),
        "agent_camera_get" => Ok(state.agent_camera_get()),
        "agent_camera_set" => {
            let pos = parse_vec3_arg(args, "position")?;
            let target = parse_vec3_arg(args, "target")?;
            let fov_deg = args.get("fov_deg").and_then(|v| v.as_f64()).unwrap_or(60.0) as f32;
            Ok(state.agent_camera_set(pos.into(), target.into(), fov_deg))
        }
        "agent_camera_move" => {
            let forward = args.get("forward").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let right = args.get("right").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let up = args.get("up").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let yaw_d = args
                .get("yaw_delta_deg")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32;
            let pitch_d = args
                .get("pitch_delta_deg")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as f32;
            Ok(state.agent_camera_move(forward, right, up, yaw_d, pitch_d))
        }
        "agent_camera_focus_entity" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let distance = args.get("distance").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            state.agent_camera_focus_entity(id, distance)
        }
        "agent_camera_render" => {
            let width = args.get("width").and_then(|v| v.as_u64()).unwrap_or(800) as u32;
            let height = args.get("height").and_then(|v| v.as_u64()).unwrap_or(450) as u32;
            let output_path = args
                .get("output_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'output_path'"))?;
            let mode = parse_shading_mode(args.get("shading_mode").and_then(|v| v.as_str()))?;
            state.agent_camera_render(width, height, &PathBuf::from(output_path), mode)
        }
        "component_add" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let component = args
                .get("component")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'component'"))?;
            state.component_add(id, component)
        }
        "component_remove" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let component = args
                .get("component")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'component'"))?;
            state.component_remove(id, component)
        }
        "entity_components" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            state.entity_components(id)
        }
        "scene_diagnostics" => Ok(state.scene_diagnostics()),
        "entity_add_health" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let max_hp = args
                .get("max_hp")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'max_hp'"))?
                as f32;
            state.entity_add_health(id, max_hp)
        }
        "entity_add_trigger" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let half_extent = args
                .get("half_extent")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'half_extent'"))?
                as f32;
            let damage_per_second = args
                .get("damage_per_second")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'damage_per_second'"))?
                as f32;
            state.entity_add_trigger(id, half_extent, damage_per_second)
        }
        "entity_add_checkpoint" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let order = args
                .get("order")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'order'"))?;
            let order = u32::try_from(order)
                .map_err(|_| anyhow!("order exceeds the maximum checkpoint order"))?;
            let radius = args
                .get("radius")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'radius'"))?
                as f32;
            state.entity_add_checkpoint(id, order, radius)
        }
        "entity_add_spawner" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let prefab_name = args
                .get("prefab_name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'prefab_name'"))?;
            let count = args
                .get("count")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'count'"))?;
            let count = u32::try_from(count)
                .map_err(|_| anyhow!("count exceeds the maximum spawn count"))?;
            let cooldown = args
                .get("cooldown")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'cooldown'"))?
                as f32;
            state.entity_add_spawner(id, prefab_name, count, cooldown)
        }
        "entity_set_mesh_path" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'path'"))?;
            state.entity_set_mesh_path(id, path)
        }
        "entity_set_audio_clip" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| anyhow!("Missing integer parameter 'id'"))?;
            let clip = args
                .get("clip")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Missing string parameter 'clip'"))?;
            let play_on_awake = args
                .get("play_on_awake")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| anyhow!("Missing boolean parameter 'play_on_awake'"))?;
            let looping = args
                .get("looping")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| anyhow!("Missing boolean parameter 'looping'"))?;
            let volume = args
                .get("volume")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| anyhow!("Missing number parameter 'volume'"))?
                as f32;
            state.entity_set_audio_clip(id, clip, play_on_awake, looping, volume)
        }
        _ => Err(anyhow!("Unknown tool: {name}")),
    }
}

fn handle_request(state: &mut McpEngineState, req: JsonRpcRequest) -> Option<Value> {
    let id = req.id?;
    let response = match req.method.as_str() {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "cairn-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": tool_definitions()
            }
        }),
        "tools/call" => {
            let tool_name = req
                .params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let args = req.params.get("arguments").cloned().unwrap_or(json!({}));
            let result = dispatch_tool(state, tool_name, &args);
            if result.is_ok() && !tool_name.starts_with("agent_presence_") {
                state.publish_presence();
            }
            match result {
                Ok(payload) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
                        }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": format!("{err:#}")
                        }],
                        "isError": true
                    }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {other}")
            }
        }),
    };
    Some(response)
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .target(env_logger::Target::Stderr)
        .init();

    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    let mut state = McpEngineState::default();

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<JsonRpcRequest>(trimmed) {
            Ok(req) => {
                if let Some(resp) = handle_request(&mut state, req) {
                    writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
                    stdout.flush()?;
                }
            }
            Err(err) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {err}")
                    }
                });
                writeln!(stdout, "{}", serde_json::to_string(&err_resp)?)?;
                stdout.flush()?;
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_tools_list_work() {
        let mut state = McpEngineState::default();
        let init = handle_request(
            &mut state,
            JsonRpcRequest {
                jsonrpc: Some("2.0".to_string()),
                id: Some(json!(1)),
                method: "initialize".to_string(),
                params: json!({}),
            },
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "cairn-mcp");

        let list = handle_request(
            &mut state,
            JsonRpcRequest {
                jsonrpc: Some("2.0".to_string()),
                id: Some(json!(2)),
                method: "tools/list".to_string(),
                params: json!({}),
            },
        )
        .unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 43);
        let names = tools
            .iter()
            .map(|tool| tool["name"].as_str().expect("tool name"))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(names.len(), tools.len(), "tool names must be unique");
        for name in [
            "agent_presence_connect",
            "agent_presence_disconnect",
            "agent_presence_status",
        ] {
            assert!(names.contains(name), "missing presence tool {name}");
        }
    }

    #[test]
    fn mcp_scene_reset_restores_default_demo() {
        let mut state = McpEngineState::default();
        dispatch_tool(
            &mut state,
            "entity_spawn",
            &json!({ "name": "Temp", "position": [0.0, 1.0, 0.0] }),
        )
        .unwrap();
        let res = dispatch_tool(&mut state, "scene_reset", &json!({})).unwrap();
        assert_eq!(res["status"], "reset");
        assert_eq!(res["entity_count"], 7);
    }

    #[test]
    fn mcp_entity_find_matches_case_insensitively() {
        let mut state = McpEngineState::default();
        let res = dispatch_tool(
            &mut state,
            "entity_find",
            &json!({ "name_contains": "cairn" }),
        )
        .unwrap();
        assert_eq!(res["count"], 3);
    }

    #[test]
    fn mcp_entity_rename_updates_and_rejects_blank() {
        let mut state = McpEngineState::default();
        let renamed = dispatch_tool(
            &mut state,
            "entity_rename",
            &json!({ "id": 2, "name": "  Obsidian Base  " }),
        )
        .unwrap();
        assert_eq!(renamed["name"], "Obsidian Base");
        assert!(
            dispatch_tool(
                &mut state,
                "entity_rename",
                &json!({ "id": 2, "name": "  " })
            )
            .is_err()
        );
    }

    #[test]
    fn mcp_create_project_scaffolds_and_loads_scene() {
        let mut state = McpEngineState::default();
        let proj_dir = std::env::temp_dir().join("cairn_mcp_create_proj_test");
        let _ = std::fs::remove_dir_all(&proj_dir);
        let res = dispatch_tool(
            &mut state,
            "create_project",
            &json!({
                "path": proj_dir.display().to_string(),
                "name": "AgentGame",
                "template": "empty"
            }),
        )
        .unwrap();
        assert_eq!(res["status"], "created");
        assert_eq!(res["scene"]["entity_count"], 1);
        let _ = std::fs::remove_dir_all(&proj_dir);
    }

    #[test]
    fn mcp_entity_duplicate_clones_with_offset() {
        let mut state = McpEngineState::default();
        let dup = dispatch_tool(
            &mut state,
            "entity_duplicate",
            &json!({ "id": 2, "offset": [3.0, 0.0, 0.0] }),
        )
        .unwrap();
        assert_eq!(dup["name"], "Cairn Base (Copy)");
        assert!((dup["position"][0].as_f64().unwrap() - 3.0).abs() < 1e-4);
    }

    #[test]
    fn mcp_camera_frame_scene_frames_visible_entities() {
        let mut state = McpEngineState::default();
        let res = dispatch_tool(
            &mut state,
            "camera_frame_scene",
            &json!({ "fov_deg": 45.0 }),
        )
        .unwrap();
        assert_eq!(res["framed"], true);
        assert!((res["fov_deg"].as_f64().unwrap() - 45.0).abs() < 1e-3);
    }

    #[test]
    fn mcp_scene_bounds_returns_center_and_extent() {
        let mut state = McpEngineState::default();
        let bounds = dispatch_tool(&mut state, "scene_bounds", &json!({})).unwrap();
        assert_eq!(bounds["empty"], false);
        assert!(bounds["extent"].as_f64().unwrap() >= 15.0);
    }

    #[test]
    fn mcp_batch_spawn_adds_multiple_entities() {
        let mut state = McpEngineState::default();
        let before = state.scene.entities.len();
        let res = dispatch_tool(
            &mut state,
            "batch_spawn",
            &json!({
                "entities": [
                    { "name": "WallA", "position": [-2.0, 0.5, 0.0], "scale": [1.0, 2.0, 1.0] },
                    { "name": "WallB", "position": [2.0, 0.5, 0.0], "color": [0.9, 0.4, 0.2] }
                ]
            }),
        )
        .unwrap();
        assert_eq!(res["spawned"].as_array().unwrap().len(), 2);
        assert_eq!(res["entity_count"], before + 2);
    }

    #[test]
    fn mcp_export_obj_writes_obj_file() {
        let mut state = McpEngineState::default();
        let temp_obj = std::env::temp_dir().join("cairn_mcp_export_test.obj");
        let _ = std::fs::remove_file(&temp_obj);
        let res = dispatch_tool(
            &mut state,
            "export_obj",
            &json!({ "path": temp_obj.display().to_string() }),
        )
        .unwrap();
        assert_eq!(res["status"], "exported");
        assert!(temp_obj.exists());
        let _ = std::fs::remove_file(&temp_obj);
    }

    #[test]
    fn mcp_raycast_hits_center_cairn() {
        let mut state = McpEngineState::default();
        let hit = dispatch_tool(
            &mut state,
            "raycast",
            &json!({ "uv_x": 0.5, "uv_y": 0.5, "aspect": 16.0 / 9.0 }),
        )
        .unwrap();
        assert!(hit["hit_id"].as_u64().is_some());
    }

    #[test]
    fn mcp_spawn_procedural_cairn_adds_five_stones() {
        let mut state = McpEngineState::default();
        let before = state.scene.entities.len();
        let res = dispatch_tool(
            &mut state,
            "spawn_procedural_cairn",
            &json!({ "x": 3.0, "z": -2.0, "seed": 7 }),
        )
        .unwrap();
        assert_eq!(res["entity_count"], before + 5);
    }

    #[test]
    fn mcp_set_environment_updates_sun_and_sky() {
        let mut state = McpEngineState::default();
        let res = dispatch_tool(
            &mut state,
            "set_environment",
            &json!({
                "sun_azimuth_deg": 45.0,
                "sun_elevation_deg": 20.0,
                "sky_color": [0.2, 0.1, 0.15]
            }),
        )
        .unwrap();
        assert!((res["sky_color"][0].as_f64().unwrap() - 0.2).abs() < 1e-5);
        assert!(res["sun_direction"][1].as_f64().unwrap() < 0.0);
    }

    #[test]
    fn mcp_delete_and_export_glb_work() {
        let mut state = McpEngineState::default();
        let spawned = dispatch_tool(
            &mut state,
            "entity_spawn",
            &json!({ "name": "TempBlock", "position": [0.0, 2.0, 0.0] }),
        )
        .unwrap();
        let id = spawned["id"].as_u64().unwrap();
        let del = dispatch_tool(&mut state, "entity_delete", &json!({ "id": id })).unwrap();
        assert_eq!(del["deleted_id"], id);

        let temp_glb = std::env::temp_dir().join("cairn_mcp_export_test.glb");
        let _ = std::fs::remove_file(&temp_glb);
        let exp = dispatch_tool(
            &mut state,
            "export_glb",
            &json!({ "path": temp_glb.display().to_string() }),
        )
        .unwrap();
        assert_eq!(exp["status"], "exported");
        assert!(temp_glb.exists());
        let _ = std::fs::remove_file(&temp_glb);
    }

    #[test]
    fn mcp_color_and_save_scene_roundtrip() {
        let mut state = McpEngineState::default();
        let spawned = dispatch_tool(
            &mut state,
            "entity_spawn",
            &json!({ "name": "RubyCube", "position": [0.0, 1.0, 0.0] }),
        )
        .unwrap();
        let id = spawned["id"].as_u64().unwrap();

        let colored = dispatch_tool(
            &mut state,
            "entity_set_color",
            &json!({ "id": id, "color": [0.9, 0.2, 0.2], "visible": true }),
        )
        .unwrap();
        assert_eq!(colored["color"][0], 0.9_f64 as f32 as f64);

        let temp_scene = std::env::temp_dir().join("cairn_mcp_save_test.cairn_scene.json");
        let _ = std::fs::remove_file(&temp_scene);
        dispatch_tool(
            &mut state,
            "save_scene",
            &json!({ "path": temp_scene.display().to_string() }),
        )
        .unwrap();
        let loaded = dispatch_tool(
            &mut state,
            "load_scene",
            &json!({ "path": temp_scene.display().to_string() }),
        )
        .unwrap();
        assert_eq!(loaded["entity_count"], 8);
        let _ = std::fs::remove_file(&temp_scene);
    }

    #[test]
    fn mcp_entity_set_material_updates_pbr_fields() {
        let mut state = McpEngineState::default();
        let spawned = dispatch_tool(
            &mut state,
            "entity_spawn",
            &json!({ "name": "GoldBlock", "position": [0.0, 1.5, 0.0] }),
        )
        .unwrap();
        let id = spawned["id"].as_u64().unwrap();
        let res = dispatch_tool(
            &mut state,
            "entity_set_material",
            &json!({
                "id": id,
                "color": [0.95, 0.78, 0.35],
                "roughness": 0.18,
                "metallic": 0.95,
                "ao": 0.9,
                "normal_map": true,
                "opacity": 0.5
            }),
        )
        .unwrap();
        assert_eq!(res["opacity"], 0.5);
        assert!((res["roughness"].as_f64().unwrap() - 0.18).abs() < 1e-4);
        assert!((res["metallic"].as_f64().unwrap() - 0.95).abs() < 1e-4);
        assert_eq!(res["normal_map"], true);
    }

    #[test]
    fn mcp_spawn_transform_camera_and_step_frames() {
        let mut state = McpEngineState::default();
        let spawned = dispatch_tool(
            &mut state,
            "entity_spawn",
            &json!({ "name": "Sentinel", "position": [1.0, 2.0, 3.0] }),
        )
        .unwrap();
        let id = spawned["id"].as_u64().unwrap();

        let updated = dispatch_tool(
            &mut state,
            "entity_set_transform",
            &json!({ "id": id, "rotation": [0.0, 45.0, 0.0], "scale": [2.0, 2.0, 2.0] }),
        )
        .unwrap();
        assert_eq!(updated["rotation_deg"][1], 45.0);

        let cam = dispatch_tool(
            &mut state,
            "camera_set",
            &json!({ "position": [0.0, 4.0, 10.0], "target": [0.0, 0.0, 0.0], "fov_deg": 60.0 }),
        )
        .unwrap();
        assert!((cam["fov_deg"].as_f64().unwrap() - 60.0).abs() < 1e-3);

        let stepped =
            dispatch_tool(&mut state, "step_frames", &json!({ "n": 10, "dt": 0.016 })).unwrap();
        assert_eq!(stepped["frame_count"], 10);
    }

    #[test]
    fn mcp_parse_shading_mode_validates_options() {
        assert_eq!(parse_shading_mode(None).unwrap(), ShadingMode::Shaded);
        assert_eq!(
            parse_shading_mode(Some("wireframe")).unwrap(),
            ShadingMode::Wireframe
        );
        assert_eq!(
            parse_shading_mode(Some("shaded_wire")).unwrap(),
            ShadingMode::ShadedWire
        );
        assert_eq!(
            parse_shading_mode(Some("unlit")).unwrap(),
            ShadingMode::Unlit
        );
        assert_eq!(
            parse_shading_mode(Some("normals")).unwrap(),
            ShadingMode::Normals
        );
        for (id, mode) in [
            ("depth", ShadingMode::ViewDepth),
            ("indirect_diffuse", ShadingMode::IndirectDiffuse),
            ("sun_visibility", ShadingMode::SunVisibility),
        ] {
            assert_eq!(parse_shading_mode(Some(id)).unwrap(), mode);
        }
        assert!(parse_shading_mode(Some("unknown")).is_err());
    }

    #[test]
    fn mcp_gameplay_component_tools_attach_and_roundtrip() {
        let mut state = McpEngineState::default();
        let spawned = dispatch_tool(
            &mut state,
            "entity_spawn",
            &json!({ "name": "Hazard", "position": [4.0, 1.0, -2.0] }),
        )
        .unwrap();
        let id = spawned["id"].as_u64().unwrap();

        let health = dispatch_tool(
            &mut state,
            "entity_add_health",
            &json!({ "id": id, "max_hp": 80.0 }),
        )
        .unwrap();
        assert!((health["max_hp"].as_f64().unwrap() - 80.0).abs() < 1e-4);
        assert_eq!(health["alive"], true);

        let trigger = dispatch_tool(
            &mut state,
            "entity_add_trigger",
            &json!({ "id": id, "half_extent": 1.5, "damage_per_second": 12.0 }),
        )
        .unwrap();
        assert!((trigger["half_extent"][0].as_f64().unwrap() - 1.5).abs() < 1e-4);
        assert!((trigger["damage_per_second"].as_f64().unwrap() - 12.0).abs() < 1e-4);

        let checkpoint = dispatch_tool(
            &mut state,
            "entity_add_checkpoint",
            &json!({ "id": id, "order": 2, "radius": 3.5 }),
        )
        .unwrap();
        assert_eq!(checkpoint["order"], 2);
        assert!((checkpoint["radius"].as_f64().unwrap() - 3.5).abs() < 1e-4);
        assert!((checkpoint["position"][0].as_f64().unwrap() - 4.0).abs() < 1e-4);

        let spawner = dispatch_tool(
            &mut state,
            "entity_add_spawner",
            &json!({
                "id": id,
                "prefab_name": "Goblin",
                "count": 4,
                "cooldown": 0.75
            }),
        )
        .unwrap();
        assert_eq!(spawner["prefab_name"], "Goblin");
        assert_eq!(spawner["count"], 4);
        assert!((spawner["cooldown"].as_f64().unwrap() - 0.75).abs() < 1e-4);

        let mesh = dispatch_tool(
            &mut state,
            "entity_set_mesh_path",
            &json!({ "id": id, "path": "assets/hero.glb" }),
        )
        .unwrap();
        assert_eq!(mesh["mesh_path"], "assets/hero.glb");

        let audio = dispatch_tool(
            &mut state,
            "entity_set_audio_clip",
            &json!({
                "id": id,
                "clip": "assets/hit.wav",
                "play_on_awake": true,
                "looping": false,
                "volume": 0.4
            }),
        )
        .unwrap();
        assert_eq!(audio["clip"], "assets/hit.wav");
        assert_eq!(audio["play_on_awake"], true);
        assert_eq!(audio["looping"], false);
        assert!((audio["volume"].as_f64().unwrap() - 0.4).abs() < 1e-4);

        let listed = dispatch_tool(&mut state, "entity_components", &json!({ "id": id })).unwrap();
        let names: Vec<&str> = listed["components"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        for expected in [
            "Health",
            "Trigger Volume",
            "Checkpoint",
            "Spawner",
            "Audio Source",
        ] {
            assert!(names.contains(&expected), "missing {expected} in {names:?}");
        }

        let ent = state.scene.entities.iter().find(|e| e.id == id).unwrap();
        assert!((ent.health.as_ref().unwrap().max_hp - 80.0).abs() < 1e-4);
        match ent.trigger.as_ref().unwrap().shape {
            cairn_components::comp_trigger::TriggerShape::Box { half_extents } => {
                assert!((half_extents.x - 1.5).abs() < 1e-4);
            }
            other => panic!("expected box trigger, got {other:?}"),
        }
        assert!((ent.trigger.as_ref().unwrap().damage_per_second - 12.0).abs() < 1e-4);
        assert_eq!(ent.checkpoint.as_ref().unwrap().order, 2);
        assert_eq!(
            ent.spawner.as_ref().unwrap().waves[0].entries[0].prefab_id,
            "Goblin"
        );
        assert_eq!(ent.mesh_path.as_deref(), Some("assets/hero.glb"));
        assert_eq!(ent.audio_source.as_ref().unwrap().clip, "assets/hit.wav");

        let temp_scene =
            std::env::temp_dir().join("cairn_mcp_gameplay_components.cairn_scene.json");
        let _ = std::fs::remove_file(&temp_scene);
        dispatch_tool(
            &mut state,
            "save_scene",
            &json!({ "path": temp_scene.display().to_string() }),
        )
        .unwrap();
        dispatch_tool(
            &mut state,
            "load_scene",
            &json!({ "path": temp_scene.display().to_string() }),
        )
        .unwrap();
        let restored = state.scene.entities.iter().find(|e| e.id == id).unwrap();
        assert!((restored.health.as_ref().unwrap().hp - 80.0).abs() < 1e-3);
        assert!((restored.trigger.as_ref().unwrap().damage_per_second - 12.0).abs() < 1e-3);
        assert_eq!(restored.checkpoint.as_ref().unwrap().order, 2);
        assert!((restored.checkpoint.as_ref().unwrap().activation_radius - 3.5).abs() < 1e-3);
        assert_eq!(
            restored.spawner.as_ref().unwrap().waves[0].entries[0].count,
            4
        );
        assert!((restored.spawner.as_ref().unwrap().cooldown_seconds - 0.75).abs() < 1e-3);
        assert_eq!(restored.mesh_path.as_deref(), Some("assets/hero.glb"));
        assert!(restored.audio_source.as_ref().unwrap().play_on_awake);
        assert!(!restored.audio_source.as_ref().unwrap().looping);
        let _ = std::fs::remove_file(&temp_scene);

        assert!(
            dispatch_tool(
                &mut state,
                "entity_add_health",
                &json!({ "id": 99999, "max_hp": 10.0 })
            )
            .is_err()
        );
        assert!(
            dispatch_tool(
                &mut state,
                "entity_add_spawner",
                &json!({ "id": id, "prefab_name": "  ", "count": 1, "cooldown": 0.0 })
            )
            .is_err()
        );

        let cleared = dispatch_tool(
            &mut state,
            "entity_set_mesh_path",
            &json!({ "id": id, "path": "  " }),
        )
        .unwrap();
        assert!(cleared["mesh_path"].is_null());
    }

    #[test]
    fn mcp_legacy_scene_without_gameplay_fields_loads() {
        let scene = Scene::default_demo();
        let mut value = serde_json::to_value(&scene).unwrap();
        for ent in value["entities"].as_array_mut().unwrap() {
            let obj = ent.as_object_mut().unwrap();
            for key in [
                "health",
                "trigger",
                "checkpoint",
                "spawner",
                "mesh_path",
                "audio_source",
            ] {
                obj.remove(key);
            }
        }
        let path = std::env::temp_dir().join("cairn_mcp_legacy_scene.cairn_scene.json");
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();

        let mut state = McpEngineState::default();
        let loaded = dispatch_tool(
            &mut state,
            "load_scene",
            &json!({ "path": path.display().to_string() }),
        )
        .unwrap();
        assert_eq!(loaded["entity_count"], 7);
        for ent in &state.scene.entities {
            assert!(ent.health.is_none());
            assert!(ent.trigger.is_none());
            assert!(ent.checkpoint.is_none());
            assert!(ent.spawner.is_none());
            assert!(ent.mesh_path.is_none());
            assert!(ent.audio_source.is_none());
        }
        let _ = std::fs::remove_file(&path);
    }
}
