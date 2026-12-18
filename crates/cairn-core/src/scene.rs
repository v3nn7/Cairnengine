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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub entities: Vec<Entity>,
    pub sun_direction: Vec3,
    pub sun_color: [f32; 3],
    pub ambient_color: [f32; 3],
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
}
