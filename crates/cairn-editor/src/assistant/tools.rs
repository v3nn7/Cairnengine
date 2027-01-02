//! What the assistant can do to a scene, described for the model and carried out on the data.
use super::forge::{Shape, SurfaceKind};
use anyhow::{Context, Result, bail, ensure};
use cairn_scene::{BoxColliderComponent, Entity, LightComponent, LightKind, Scene};
use glam::Vec3;
use serde::Deserialize;
use serde_json::{Value, json};

/// Size of a model in its own space, if it is loaded.
pub type Bounds<'a> = &'a dyn Fn(&str) -> Option<(Vec3, Vec3)>;

pub const INSTRUCTIONS: &str = "You are the assistant built into the Cairn Engine editor. You change the scene that is open in front of the user, who watches every step.

World: meters, +Y up, the ground is at y = 0 unless the scene has terrain. Angles are degrees. An object without a model is a box centered on its position, and its scale is its size. The position of a model made with build_model is the middle of its base.

How to work:
- Call scene_overview first unless you already know the scene. Place things where the user looks, near existing objects but not inside them.
- Make objects with build_model. Work out the real dimensions, then describe the object as parts that touch or slightly overlap. A convincing object usually has 15 to 60 parts: the main volumes, then trims, frames, handles, sills, chimneys, feet, seams. Use bevel on almost everything that is not organic, lumpy for rock, soil and foliage, a fitting surface, and some wear on used things. Use repeat and mirror instead of writing copies.
- Put roofs, windows and doors on the walls rather than inside them. Let them stand out by a few centimeters so that surfaces do not coincide.
- After building, call look with around set to the new object, and fix what looks wrong by calling build_model again with replace.
- Use add_objects for lights, copies and project models, edit_objects to move or recolor.
- Everything you do in one turn is one undo step for the user. Delete only what the user asked you to delete.

Answer in the language of the user, in one to three short sentences. Do not mention tool names or ids.";

pub fn list(meshy: bool) -> Value {
    let vec3 = json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3});
    let color = json!({"type": "string", "description": "sRGB as #rrggbb"});
    let object = |properties: Value, required: &[&str]| json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    let part = object(
        json!({
            "name": {"type": "string"},
            "shape": {"enum": Shape::NAMES, "description": "prism: gable roof with its ridge along Z. wedge: ramp that rises toward +X. cylinder, cone, capsule, lathe stand upright. torus lies flat. extrude: `points` are an outline [x, y] in meters, pushed along Z by size[2]. lathe: `points` are [radius, height] in meters from bottom to top, turned around Y. For these two, position is where the point [0, 0] of the outline goes, so a lathe that stands on the ground has position y 0 and starts at height 0."},
            "position": vec3.clone(),
            "size": vec3.clone(),
            "rotation": vec3.clone(),
            "color": color.clone(),
            "surface": {"enum": SurfaceKind::NAMES},
            "roughness": {"type": "number"}, "metallic": {"type": "number"},
            "glow": {"type": "number", "description": "Light given off: 1 is a faint screen, 5 a lit window, 20 a lamp"},
            "opacity": {"type": "number", "description": "Below 1 makes glass"},
            "bevel": {"type": "number", "description": "Radius of rounded edges in meters"},
            "lumpy": {"type": "number", "description": "0 to 1, uneven organic surface"},
            "wear": {"type": "number", "description": "0 new to 1 very old and dirty"},
            "taper": {"type": "number", "description": "Top radius of a cylinder or cone as a share of the bottom"},
            "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}},
            "repeat": object(json!({"count": {"type": "integer"}, "step": vec3.clone(), "turn": {"type": "number", "description": "Degrees around the vertical axis of the model per copy"}}), &["count"]),
            "mirror": {"enum": ["x", "z"], "description": "Adds a mirrored copy across the middle of the model"},
        }),
        &["shape", "size"],
    );
    let mut tools = vec![
        json!({"name": "scene_overview", "description": "Lists the objects with id, place and size, the light, the view of the user and the models of the project.", "inputSchema": object(json!({}), &[])}),
        json!({"name": "look", "description": "Returns a picture of the scene: from the view of the user, around one object, or from a given place.", "inputSchema": object(json!({
            "around": {"type": "integer", "description": "Id of the object to frame"},
            "from": vec3.clone(), "at": vec3.clone(),
        }), &[])}),
        json!({"name": "build_model", "description": "Builds one model from simple parts, saves it in the project and places it. Part positions are relative to the middle of the base of the model, and each is the center of its part, except for lathe and extrude. The answer lists parts that float in the air.", "inputSchema": object(json!({
            "name": {"type": "string", "description": "Short, like Post_Office"},
            "position": vec3.clone(),
            "rotation_y": {"type": "number"},
            "replace": {"type": "integer", "description": "Id of an earlier model that this one takes the place of"},
            "solid": {"type": "boolean", "description": "Players and objects collide with it. Default true"},
            "parts": {"type": "array", "items": part, "minItems": 1},
        }), &["name", "position", "parts"])}),
        json!({"name": "add_objects", "description": "Adds boxes, lights, empty parents, copies of an object, or models of the project.", "inputSchema": object(json!({
            "objects": {"type": "array", "minItems": 1, "items": object(json!({
                "kind": {"enum": ["box", "light", "empty", "copy", "model"]},
                "name": {"type": "string"},
                "position": vec3.clone(), "rotation": vec3.clone(), "scale": vec3.clone(),
                "color": color.clone(),
                "copy_of": {"type": "integer"},
                "model": {"type": "string", "description": "Path from scene_overview"},
                "parent": {"type": "integer"},
                "light": {"enum": ["point", "spot"]},
                "intensity": {"type": "number", "description": "A candle is 2, a room lamp 20, a street lamp 200"},
                "range": {"type": "number"},
                "solid": {"type": "boolean"},
            }), &["kind", "position"])},
        }), &["objects"])}),
        json!({"name": "edit_objects", "description": "Changes existing objects. Only the given values change.", "inputSchema": object(json!({
            "objects": {"type": "array", "minItems": 1, "items": object(json!({
                "id": {"type": "integer"},
                "name": {"type": "string"},
                "position": vec3.clone(), "rotation": vec3.clone(), "scale": vec3.clone(),
                "color": color, "roughness": {"type": "number"}, "metallic": {"type": "number"},
                "opacity": {"type": "number"}, "visible": {"type": "boolean"},
                "intensity": {"type": "number"}, "range": {"type": "number"},
                "solid": {"type": "boolean"}, "falls": {"type": "boolean", "description": "Moves by physics during Play"},
            }), &["id"])},
        }), &["objects"])}),
        json!({"name": "delete_objects", "description": "Removes objects with their children.", "inputSchema": object(json!({"ids": {"type": "array", "items": {"type": "integer"}, "minItems": 1}}), &["ids"])}),
        json!({"name": "set_environment", "description": "Sets the time of day, single values of the light, or snow.", "inputSchema": object(json!({
            "time": {"enum": ["day", "golden_hour", "overcast", "dusk", "night"]},
            "sun_direction": {"description": "Where the light travels, for example [-0.4, -0.8, -0.3]", "type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
            "sun_strength": {"type": "number", "description": "1 keeps the brightness of the time of day"},
            "snow": {"type": "number", "description": "Built-in snow on everything outdoors: 0 none, 0.4 a dusting, 1 deep winter. Do not model snow as parts"},
            "snow_depth": {"type": "number", "description": "Meters, 0.2 is normal"},
            "snow_wind": {"type": "number", "description": "Where the wind comes from in degrees: 0 is +X, 90 is +Z. Frost grows on that side"},
        }), &[])}),
        json!({"name": "show", "description": "Turns the view of the user to an object.", "inputSchema": object(json!({"id": {"type": "integer"}}), &["id"])}),
    ];
    if meshy {
        tools.push(json!({"name": "generate_module", "description": "Generates one modular kit piece with the Meshy service: a wall, corner, floor, stair, roof or door section that repeats on a grid. It costs credits of the user, who confirms each one, and takes one to three minutes. Use it only if the user asks for Meshy or for generated modules. Place the piece with add_objects copies afterwards. The piece is scaled to fill its size exactly, with the middle of its base at the position.", "inputSchema": object(json!({
            "name": {"type": "string"},
            "prompt": {"type": "string", "description": "What the piece looks like: style, materials, details. English works best."},
            "size": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "Width, height and depth in meters, in steps of 0.25, such as [2, 3, 0.25]"},
            "position": vec3,
        }), &["name", "prompt", "size", "position"])}));
    }
    json!(tools)
}

pub fn overview(scene: &Scene, bounds: Bounds, models: &[String], view: Value) -> Value {
    const MOST: usize = 300;
    let r = |v: Vec3| v.to_array().map(|x| (x * 100.0).round() / 100.0);
    let objects: Vec<Value> = scene
        .entities
        .iter()
        .take(MOST)
        .map(|e| {
            let mut o = json!({"id": e.id, "name": e.name, "kind": kind(e), "position": r(scene.world_position(e.id))});
            if let Some(size) = size(scene, e, bounds) {
                o["size"] = json!(r(size));
            }
            if e.rotation_deg != Vec3::ZERO {
                o["rotation"] = json!(r(e.rotation_deg));
            }
            if let Some(parent) = e.parent_id {
                o["parent"] = json!(parent);
            }
            if let Some(model) = &e.mesh_path {
                o["model"] = json!(model);
            }
            if !e.visible {
                o["hidden"] = json!(true);
            }
            o
        })
        .collect();
    json!({
        "scene": scene.name,
        "objects": objects,
        "objects_left_out": scene.entities.len().saturating_sub(MOST),
        "light": {"sun_direction": r(scene.sun_direction), "sun_color": scene.sun_color, "night": scene.night},
        "snow": scene.snow,
        "terrain": scene.forest.map(|f| json!({"landscape": true, "height_at_view": f.ground(0.0, 0.0)})),
        "user_view": view,
        "project_models": models,
    })
}

fn kind(e: &Entity) -> &'static str {
    if e.camera_component.is_some() {
        "camera"
    } else if e.light.is_some() {
        "light"
    } else if e.mesh_path.is_some() {
        "model"
    } else if e.has_mesh_renderer {
        "box"
    } else {
        "empty"
    }
}

fn size(scene: &Scene, e: &Entity, bounds: Bounds) -> Option<Vec3> {
    if !e.has_mesh_renderer {
        return None;
    }
    let own = match &e.mesh_path {
        Some(path) => bounds(path).map(|(lo, hi)| hi - lo)?,
        None => Vec3::ONE,
    };
    let m = scene.world_matrix(e.id);
    let stretch = Vec3::new(
        m.x_axis.truncate().length(),
        m.y_axis.truncate().length(),
        m.z_axis.truncate().length(),
    );
    Some(own * stretch)
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Change {
    id: Option<u64>,
    kind: String,
    name: Option<String>,
    position: Option<Vec3>,
    rotation: Option<Vec3>,
    scale: Option<Vec3>,
    color: Option<String>,
    copy_of: Option<u64>,
    model: Option<String>,
    parent: Option<u64>,
    light: Option<String>,
    intensity: Option<f32>,
    range: Option<f32>,
    solid: Option<bool>,
    falls: Option<bool>,
    roughness: Option<f32>,
    metallic: Option<f32>,
    opacity: Option<f32>,
    visible: Option<bool>,
}

fn rgb(text: &str) -> Result<[f32; 3]> {
    let digits = text.trim_start_matches('#');
    let value = u32::from_str_radix(digits, 16)
        .ok()
        .filter(|_| digits.len() == 6)
        .context("a color looks like #a05030")?;
    Ok([16, 8, 0].map(|s| (value >> s & 255) as f32 / 255.0))
}

fn entity(scene: &mut Scene, id: u64) -> Result<&mut Entity> {
    let found = scene.entities.iter_mut().find(|e| e.id == id);
    found.with_context(|| format!("there is no object with id {id}"))
}

/// A collider that encloses the object.
pub fn collider(e: &Entity, bounds: Option<(Vec3, Vec3)>) -> BoxColliderComponent {
    let (lo, hi) = bounds
        .filter(|_| e.mesh_path.is_some())
        .unwrap_or((Vec3::splat(-0.5), Vec3::splat(0.5)));
    BoxColliderComponent {
        is_trigger: false,
        center: (lo + hi) * 0.5,
        size: hi - lo,
    }
}

impl Change {
    fn apply(&self, e: &mut Entity, bounds: Bounds) -> Result<()> {
        for v in [self.position, self.rotation, self.scale]
            .into_iter()
            .flatten()
        {
            ensure!(
                v.is_finite() && v.abs().max_element() < 1e5,
                "numbers out of range"
            );
        }
        if let Some(v) = &self.name {
            let v = v.trim();
            ensure!(
                !v.is_empty() && v.len() <= 120,
                "a name needs 1 to 120 characters"
            );
            e.name = v.to_owned();
        }
        if let Some(v) = self.position {
            e.position = v;
        }
        if let Some(v) = self.rotation {
            e.rotation_deg = v;
        }
        if let Some(v) = self.scale {
            ensure!(v.min_element() > 0.0, "a scale must be above 0");
            e.scale = v;
        }
        if let Some(v) = &self.color {
            let c = rgb(v)?;
            e.color = c;
            if let Some(light) = &mut e.light {
                light.color = c;
            }
        }
        for (value, target) in [
            (self.roughness, &mut e.roughness),
            (self.metallic, &mut e.metallic),
            (self.opacity, &mut e.opacity),
        ] {
            if let Some(v) = value {
                *target = v.clamp(0.0, 1.0);
            }
        }
        if let Some(v) = self.visible {
            e.visible = v;
        }
        if let Some(light) = &mut e.light {
            light.intensity = self.intensity.unwrap_or(light.intensity).clamp(0.0, 1e5);
            light.range = self.range.unwrap_or(light.range).clamp(0.1, 1e3);
        }
        if let Some(v) = self.solid {
            let own = collider(e, e.mesh_path.as_deref().and_then(bounds));
            e.box_collider = v.then_some(own);
        }
        if let Some(v) = self.falls {
            e.rigidbody = v.then(Default::default);
            e.is_static = !v;
            if v && e.box_collider.is_none() {
                e.box_collider = Some(collider(e, e.mesh_path.as_deref().and_then(bounds)));
            }
        }
        Ok(())
    }
}

/// Carries out a tool that only needs the scene. Nothing changes if any part of it is wrong.
pub fn change(
    scene: &mut Scene,
    name: &str,
    args: &Value,
    models: &[String],
    bounds: Bounds,
) -> Result<String> {
    let mut next = scene.clone();
    let done = match name {
        "add_objects" => add(&mut next, objects(args)?, models, bounds)?,
        "edit_objects" => {
            let list = objects(args)?;
            for change in &list {
                let id = change.id.context("every edit needs an id")?;
                change.apply(entity(&mut next, id)?, bounds)?;
            }
            format!("Changed {} objects.", list.len())
        }
        "delete_objects" => {
            let ids: Vec<u64> = serde_json::from_value(args["ids"].clone()).context("ids")?;
            let mut gone = 0;
            for id in ids {
                // A child may already be gone together with its parent.
                if scene.entities.iter().any(|e| e.id == id) {
                    gone += next.delete_entity_recursive(id);
                } else {
                    bail!("there is no object with id {id}");
                }
            }
            format!("Removed {gone} objects.")
        }
        "set_environment" => {
            environment(&mut next, args)?;
            "The light has changed.".into()
        }
        other => bail!("unknown tool {other}"),
    };
    *scene = next;
    Ok(done)
}

fn objects(args: &Value) -> Result<Vec<Change>> {
    let list: Vec<Change> = serde_json::from_value(args["objects"].clone()).context("objects")?;
    ensure!((1..=500).contains(&list.len()), "1 to 500 objects at once");
    Ok(list)
}

fn add(scene: &mut Scene, list: Vec<Change>, models: &[String], bounds: Bounds) -> Result<String> {
    let mut ids = Vec::new();
    for change in list {
        let at = change.position.context("every object needs a position")?;
        let named = |fallback: &str| change.name.clone().unwrap_or_else(|| fallback.to_owned());
        let id = match change.kind.as_str() {
            "box" => scene.add_cube(named("Box"), at),
            "empty" => scene.add_empty(named("Group"), None),
            "light" => {
                let id = scene.add_empty(named("Light"), None);
                entity(scene, id)?.light = Some(LightComponent {
                    kind: match change.light.as_deref() {
                        Some("spot") => LightKind::Spot,
                        _ => LightKind::Point,
                    },
                    intensity: 20.0,
                    range: 12.0,
                    ..Default::default()
                });
                id
            }
            "copy" => {
                let source = change.copy_of.context("a copy needs copy_of")?;
                scene
                    .duplicate_entity(source)
                    .with_context(|| format!("there is no object with id {source}"))?
            }
            "model" => {
                let path = change.model.as_deref().context("a model needs its path")?;
                ensure!(
                    models.iter().any(|m| m == path),
                    "{path} is not a model of this project"
                );
                let id = scene.add_cube(named(super::file_stem(path)), at);
                let e = entity(scene, id)?;
                e.mesh_path = Some(path.to_owned());
                e.is_static = true;
                id
            }
            other => bail!("unknown kind {other:?}"),
        };
        change.apply(entity(scene, id)?, bounds)?;
        if let Some(parent) = change.parent {
            entity(scene, parent)?;
            ensure!(
                scene.reparent_keep_world(id, Some(parent)),
                "{parent} cannot be the parent"
            );
        }
        ids.push(id);
    }
    Ok(format!("Added. Ids in order: {ids:?}"))
}

fn environment(scene: &mut Scene, args: &Value) -> Result<()> {
    if let Some(time) = args["time"].as_str() {
        let (direction, sun, ambient, sky, night) = match time {
            "day" => (
                [-0.45, -0.8, -0.4],
                [3.6, 3.4, 3.1],
                [0.14, 0.17, 0.22],
                [0.18, 0.27, 0.42],
                0.0,
            ),
            "golden_hour" => (
                [-0.78, -0.3, -0.5],
                [4.2, 2.5, 1.3],
                [0.12, 0.11, 0.14],
                [0.2, 0.17, 0.2],
                0.0,
            ),
            "overcast" => (
                [-0.25, -0.95, -0.2],
                [0.9, 0.95, 1.0],
                [0.24, 0.27, 0.31],
                [0.34, 0.38, 0.43],
                0.0,
            ),
            "dusk" => (
                [-0.85, -0.14, -0.4],
                [0.5, 0.35, 0.45],
                [0.04, 0.05, 0.09],
                [0.05, 0.06, 0.12],
                0.6,
            ),
            "night" => (
                [-0.3, -0.85, -0.4],
                [0.05, 0.07, 0.12],
                [0.006, 0.008, 0.015],
                [0.006, 0.01, 0.022],
                1.0,
            ),
            other => bail!("unknown time {other:?}"),
        };
        scene.sun_direction = Vec3::from(direction).normalize();
        scene.sun_color = sun;
        scene.ambient_color = ambient;
        scene.sky_color = sky;
        scene.night = night;
    }
    if !args["sun_direction"].is_null() {
        let d: Vec3 =
            serde_json::from_value(args["sun_direction"].clone()).context("sun_direction")?;
        scene.sun_direction = d
            .try_normalize()
            .context("sun_direction must not be zero")?;
    }
    if let Some(k) = args["sun_strength"].as_f64() {
        ensure!((0.0..=20.0).contains(&k), "sun_strength is from 0 to 20");
        scene.sun_color = scene.sun_color.map(|c| c * k as f32);
    }
    let [amount, depth, wind] = ["snow", "snow_depth", "snow_wind"].map(|k| args[k].as_f64());
    if amount.or(depth).or(wind).is_some() {
        let mut snow = scene.snow.unwrap_or_default();
        snow.amount = amount.map_or(snow.amount, |v| v as f32);
        snow.depth = depth.map_or(snow.depth, |v| v as f32);
        snow.wind = wind.map_or(snow.wind, |v| v as f32);
        scene.snow = Some(snow.bounded()).filter(|s| s.amount > 0.0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Scene {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        scene
    }

    #[test]
    fn objects_are_added_changed_and_removed() {
        let mut s = scene();
        let models = ["assets/tree.glb".to_owned()];
        let bounds = |_: &str| Some((Vec3::ZERO, Vec3::new(2.0, 6.0, 2.0)));
        let args = json!({"objects": [
            {"kind": "box", "name": "Floor", "position": [0, 0, 0], "scale": [10, 1, 10], "color": "#ff0000", "solid": true},
            {"kind": "light", "position": [0, 3, 0], "light": "spot", "intensity": 200},
            {"kind": "model", "model": "assets/tree.glb", "position": [1, 0, 1], "solid": true},
        ]});
        change(&mut s, "add_objects", &args, &models, &bounds).unwrap();
        assert_eq!(s.entities[0].color, [1.0, 0.0, 0.0]);
        assert_eq!(s.entities[1].light.as_ref().unwrap().kind, LightKind::Spot);
        let solid = s.entities[2].box_collider.as_ref().unwrap();
        assert_eq!(
            (solid.center, solid.size),
            (Vec3::new(1.0, 3.0, 1.0), Vec3::new(2.0, 6.0, 2.0))
        );
        let seen = overview(&s, &bounds, &models, json!({}));
        assert_eq!(seen["objects"][2]["size"], json!([2.0, 6.0, 2.0]));
        let id = s.entities[2].id;
        let edit = json!({"objects": [{"id": id, "scale": [2, 2, 2], "falls": true}]});
        change(&mut s, "edit_objects", &edit, &models, &bounds).unwrap();
        assert!(s.entities[2].rigidbody.is_some() && !s.entities[2].is_static);
        change(
            &mut s,
            "delete_objects",
            &json!({"ids": [id]}),
            &models,
            &bounds,
        )
        .unwrap();
        assert_eq!(s.entities.len(), 2);
    }

    #[test]
    fn the_weather_can_bring_and_take_snow() {
        let (mut s, none) = (scene(), |_: &str| None);
        let mut set = |args| change(&mut s, "set_environment", &args, &[], &none).map(|_| s.snow);
        let snow = set(json!({"snow": 0.8, "snow_wind": 90})).unwrap().unwrap();
        assert_eq!((snow.amount, snow.wind), (0.8, 90.0));
        assert_eq!(set(json!({"snow_depth": 0.5})).unwrap().unwrap().depth, 0.5);
        assert_eq!(set(json!({"snow": 0})).unwrap(), None);
    }

    #[test]
    fn a_wrong_call_changes_nothing() {
        let mut s = scene();
        let none = |_: &str| None;
        for (tool, args) in [
            (
                "add_objects",
                json!({"objects": [{"kind": "box", "position": [0, 0, 0]}, {"kind": "copy", "position": [0, 0, 0], "copy_of": 99}]}),
            ),
            (
                "add_objects",
                json!({"objects": [{"kind": "model", "model": "../../secret.glb", "position": [0, 0, 0]}]}),
            ),
            (
                "add_objects",
                json!({"objects": [{"kind": "box", "position": [0, 0, 0], "scale": [0, 1, 1]}]}),
            ),
            ("edit_objects", json!({"objects": [{"id": 5, "name": "x"}]})),
            ("delete_objects", json!({"ids": [5]})),
            ("set_environment", json!({"time": "noonish"})),
            ("format_disk", json!({})),
        ] {
            assert!(
                change(&mut s, tool, &args, &[], &none).is_err(),
                "{tool} {args}"
            );
            assert!(s.entities.is_empty());
        }
    }

    #[test]
    fn every_tool_has_a_closed_schema() {
        assert!(!list(false).to_string().contains("generate_module"));
        for tool in list(true).as_array().unwrap() {
            let schema = &tool["inputSchema"];
            assert_eq!(schema["additionalProperties"], false, "{}", tool["name"]);
            for name in schema["required"].as_array().unwrap() {
                assert!(!schema["properties"][name.as_str().unwrap()].is_null());
            }
        }
    }
}
