//! Complete landscapes and single effects for the GameObject menu.
//!
//! The presets are the example scenes themselves, so both stay in step.
use anyhow::{Context, Result};
use cairn_components::comp_falling_leaves::{FallingLeavesComponent, LeafShape};
use cairn_scene::{ForestSettings, LightComponent, LightKind, Scene};
use glam::Vec3;
use std::collections::HashMap;
use std::path::Path;

macro_rules! rainy {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../../examples/rainy-night/assets/", $name)).as_slice(),
        )
    };
}

const RAINY_NIGHT: &str = include_str!("../../../examples/rainy-night/night.cairn");
const MEADOW: &str = include_str!("../../../examples/highland-meadow/meadow.cairn");
const MODELS: [(&str, &[u8]); 4] = [
    rainy!("offroader.glb"),
    rainy!("street_lamp.glb"),
    rainy!("light_ring.glb"),
    rainy!("wet_road.glb"),
];
const MODEL_DIR: &str = "assets/rainy-night";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    RainyNight,
    HighlandMeadow,
    FallingLeaves,
    StreetLamp,
    WetGround,
}

impl Preset {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::RainyNight, "Scene -> Rainy night with a car"),
        (Self::HighlandMeadow, "Scene -> Highland meadow"),
        (Self::FallingLeaves, "Effect -> Falling leaves"),
        (Self::StreetLamp, "Effect -> Street lamp"),
        (Self::WetGround, "Effect -> Wet ground with puddles"),
    ];

    /// Landscapes replace the forest and the light of the whole scene.
    fn source(self) -> Option<&'static str> {
        match self {
            Self::RainyNight => Some(RAINY_NIGHT),
            Self::HighlandMeadow => Some(MEADOW),
            _ => None,
        }
    }
}

/// Writes a bundled model into the project. An edited file of the same name is kept.
fn install(project: &Path, name: &str) -> Result<String> {
    let relative = format!("{MODEL_DIR}/{name}");
    let target = project.join(&relative);
    if !target.exists() {
        let (_, bytes) = MODELS
            .iter()
            .find(|(n, _)| *n == name)
            .with_context(|| format!("no bundled model '{name}'"))?;
        let dir = target.parent().context("model folder")?;
        std::fs::create_dir_all(dir)?;
        std::fs::write(&target, bytes)
            .with_context(|| format!("could not write {}", target.display()))?;
    }
    Ok(relative)
}

/// Adds a preset and returns the entity to select. `focus` places single effects.
pub fn add(scene: &mut Scene, preset: Preset, project: &Path, focus: Vec3) -> Result<Option<u64>> {
    if let Some(source) = preset.source() {
        return add_landscape(scene, source, project);
    }
    // Stand on the forest floor where there is one.
    let ground = scene.forest.map_or(0.0, |f| f.ground(focus.x, focus.z));
    let place = Vec3::new(focus.x, ground, focus.z);
    let id = match preset {
        Preset::FallingLeaves => {
            let id = scene.add_empty("Falling leaves", None);
            let e = entity(scene, id);
            e.position = place;
            e.scale = Vec3::new(16.0, 7.0, 16.0);
            e.falling_leaves = Some(FallingLeavesComponent::default());
            id
        }
        Preset::WetGround => {
            let id = scene.add_empty("Wet ground", None);
            let e = entity(scene, id);
            e.position = place + Vec3::Y * 0.002;
            e.scale = Vec3::new(10.0, 1.0, 10.0);
            e.tag = "PlanarMirror".into();
            e.extra_components.push("Wet Surface".into());
            id
        }
        _ => {
            let path = install(project, "street_lamp.glb")?;
            let id = scene.add_cube("Street lamp", place);
            let e = entity(scene, id);
            (e.mesh_path, e.is_static) = (Some(path), true);
            let light = scene.add_empty("Lamp light", Some(id));
            let e = entity(scene, light);
            e.position = Vec3::new(0.0, 5.2, 1.84);
            e.rotation_deg.x = -90.0;
            e.light = Some(LightComponent {
                kind: LightKind::Spot,
                color: [1.0, 0.84, 0.64],
                intensity: 160.0,
                range: 16.0,
            });
            if !scene
                .entities
                .iter()
                .any(|e| e.tag.eq_ignore_ascii_case("VolumetricLights"))
            {
                let haze = scene.add_empty("Lamp haze", None);
                entity(scene, haze).tag = "VolumetricLights".into();
            }
            id
        }
    };
    Ok(Some(id))
}

fn entity(scene: &mut Scene, id: u64) -> &mut cairn_scene::Entity {
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == id)
        .expect("entity was just added")
}

fn add_landscape(scene: &mut Scene, source: &str, project: &Path) -> Result<Option<u64>> {
    let preset: Scene = serde_json::from_str(source).context("bundled scene")?;
    // Install every file first, so a full disk leaves the scene unchanged.
    let mut paths = HashMap::new();
    for path in preset.entities.iter().filter_map(|e| e.mesh_path.as_ref()) {
        let name = path.rsplit('/').next().unwrap_or(path);
        paths.insert(path.clone(), install(project, name)?);
    }
    let has_camera = scene
        .entities
        .iter()
        .any(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
    let mut ids = HashMap::new();
    for e in &preset.entities {
        ids.insert(e.id, scene.add_empty(e.name.clone(), None));
    }
    let mut selected = None;
    for mut e in preset.entities {
        e.id = ids[&e.id];
        e.parent_id = e.parent_id.and_then(|p| ids.get(&p).copied());
        e.mesh_path = e.mesh_path.map(|p| paths[&p].clone());
        if let Some(camera) = &mut e.camera_component {
            // Never take over from a camera the author already uses.
            camera.is_main &= !has_camera;
            selected = Some(e.id);
        }
        let slot = entity(scene, e.id);
        *slot = e;
    }
    scene.forest = preset.forest;
    scene.night = preset.night;
    scene.sun_direction = preset.sun_direction;
    scene.sun_color = preset.sun_color;
    scene.ambient_color = preset.ambient_color;
    scene.sky_color = preset.sky_color;
    Ok(selected)
}

/// Inspector of a [`FallingLeavesComponent`]. Returns the new state after an edit.
pub fn inspect_leaves(
    ctx: &mut rimgui::Context,
    leaves: &FallingLeavesComponent,
) -> Option<Option<FallingLeavesComponent>> {
    use cairn_rimgui::color as color_edit3;
    use cairn_rimgui::{slider as slider_float, toggle as checkbox};
    use rimgui::{collapsing_header_closable, text_disabled};
    let mut l = *leaves;
    let mut keep = true;
    rimgui::separator(ctx);
    if collapsing_header_closable(ctx, "Falling leaves##leaves", &mut keep, true) {
        checkbox(ctx, "Enabled##leaves", &mut l.enabled);
        let mut petals = l.shape == LeafShape::Petal;
        if checkbox(ctx, "Petals instead of leaves##leaves", &mut petals) {
            l.shape = if petals {
                LeafShape::Petal
            } else {
                LeafShape::Leaf
            };
        }
        let mut count = l.count as f32;
        if slider_float(ctx, "Count##leaves", &mut count, 0., 12000.) {
            l.count = count.round() as u32;
        }
        slider_float(ctx, "Size (m)##leaves", &mut l.size, 0.02, 0.3);
        slider_float(ctx, "Fall speed##leaves", &mut l.fall_speed, 0.2, 4.);
        slider_float(ctx, "Share on the ground##leaves", &mut l.litter, 0., 0.98);
        slider_float(ctx, "Wind##leaves", &mut l.wind, 0., 2.);
        color_edit3(ctx, "Color A##leaves", &mut l.colors[0]);
        color_edit3(ctx, "Color B##leaves", &mut l.colors[1]);
        text_disabled(ctx, "Scale sets the box: width, fall height and depth.");
    }
    if !keep {
        return Some(None);
    }
    (l != *leaves).then(|| Some(l.sanitized()))
}

/// Landform, night and clearing controls of the lighting panel.
pub fn forest_controls(ctx: &mut rimgui::Context, f: &mut ForestSettings) {
    use cairn_scene::{Landform, forest::Clearing};
    let highland = f.landform == Landform::Highland;
    if rimgui::small_button(
        ctx,
        if highland {
            "Switch to woodland"
        } else {
            "Switch to highland meadow"
        },
    ) {
        f.landform = if highland {
            Landform::Woodland
        } else {
            Landform::Highland
        };
    }
    let mut cleared = f.clearing.is_some();
    if cairn_rimgui::toggle(ctx, "Level clearing", &mut cleared) {
        f.clearing = cleared.then_some(Clearing {
            center: [0.; 2],
            half_size: [6.; 2],
        });
    }
    if let Some(c) = &mut f.clearing {
        let [x, z] = &mut c.center;
        let [width, depth] = &mut c.half_size;
        for (label, value, min, max) in [
            ("Center X", x, -200., 200.),
            ("Center Z", z, -200., 200.),
            ("Half width", width, 1., 40.),
            ("Half depth", depth, 1., 40.),
        ] {
            cairn_rimgui::drag(ctx, &format!("{label}##clearing"), value, 0.25, min, max);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Project(std::path::PathBuf);
    impl Project {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("cairn-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Project {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn rainy_night_installs_its_models_and_keeps_the_existing_scene() {
        let project = Project::new("rainy-night");
        let mut scene = Scene::default_demo();
        let before: Vec<_> = scene.entities.iter().map(|e| e.id).collect();
        let had_main = scene
            .entities
            .iter()
            .any(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
        add(&mut scene, Preset::RainyNight, &project.0, Vec3::ZERO).unwrap();
        assert!(
            before
                .iter()
                .all(|id| scene.entities.iter().any(|e| e.id == *id))
        );
        let ids: std::collections::HashSet<_> = scene.entities.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), scene.entities.len());
        for path in scene.entities.iter().filter_map(|e| e.mesh_path.as_ref()) {
            assert!(path.starts_with(MODEL_DIR), "{path}");
            assert!(project.0.join(path).is_file(), "{path}");
        }
        assert!(scene.night == 1.0 && scene.forest.unwrap().rain > 0.0);
        let mains = scene
            .entities
            .iter()
            .filter(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main))
            .count();
        assert!(had_main || mains == 1);
        // A second copy reuses the files, also after the author replaced one.
        let lamp = project.0.join(MODEL_DIR).join("street_lamp.glb");
        std::fs::write(&lamp, b"edited").unwrap();
        add(&mut scene, Preset::StreetLamp, &project.0, Vec3::ZERO).unwrap();
        assert_eq!(std::fs::read(&lamp).unwrap(), b"edited");
    }

    #[test]
    fn every_preset_selects_an_entity_and_survives_saving() {
        let project = Project::new("presets");
        for (preset, _) in Preset::ALL {
            let mut scene = Scene::default_demo();
            let id = add(&mut scene, preset, &project.0, Vec3::new(3., 0., -4.)).unwrap();
            assert!(
                scene.entities.iter().any(|e| Some(e.id) == id),
                "{preset:?}"
            );
            let text = serde_json::to_string(&scene).unwrap();
            let back: Scene = serde_json::from_str(&text).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), text);
        }
    }
}
