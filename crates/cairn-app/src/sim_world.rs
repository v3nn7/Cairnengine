//! Headless world tick adapter. One terrain frame drives collision and nav.
mod timeline;
use anyhow::{Context, Result, anyhow, ensure};
use cairn_dynamics::{
    PhysicsWorld,
    next_17_chunk_collision::{ChunkCollision, ChunkInfo, CollisionBudget},
    next_27_character_controller::{CharacterSettings, SceneCharacter},
    next_31_dynamic_nav::{DynamicNav, Limits, Request},
};
use cairn_procedural::{
    next_20_world_journal::WorldJournal,
    next_21_poi_placement::PoiRule,
    voxel_chunk::CHUNK_SIZE,
    voxel_runtime::ChunkPayload,
    world_simulation::{WaterRegion, WorldBudget, WorldSimulation, WorldView},
};
use cairn_scene::{BoxColliderComponent, Prefab, RigidbodyComponent, Scene};
use glam::Vec3;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    seed: u64,
    #[serde(default)]
    journal: Option<std::path::PathBuf>,
    #[serde(default)]
    poi_rules: Vec<PoiConfig>,
    #[serde(default)]
    edits: Vec<EditConfig>,
    #[serde(default)]
    structures: Vec<timeline::PieceEvent>,
    #[serde(default)]
    focus: Option<[i32; 3]>,
    #[serde(default)]
    water: Option<WaterConfig>,
    #[serde(default)]
    bodies: Vec<BodyConfig>,
    #[serde(default)]
    nav: Option<NavConfig>,
    #[serde(default)]
    character: Option<CharacterConfig>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoiConfig {
    prefab_id: u64,
    prefab_path: std::path::PathBuf,
    weight: u16,
    ground: u16,
    min_y: i32,
    max_y: i32,
    radius: u8,
    max_drop: u8,
    clearance: u8,
    spacing: u8,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditConfig {
    #[serde(default)]
    frame: u32,
    position: [i32; 3],
    value: u16,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaterConfig {
    origin: [i32; 2],
    size: [u8; 2],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BodyConfig {
    xz: [i32; 2],
    spawn_above_ground: f32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CharacterConfig {
    xz: [i32; 2],
    velocity: [f32; 3],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NavConfig {
    start_xz: [i32; 2],
    goal_xz: [i32; 2],
}

pub fn run(path: &Path, frames: u32, report_bodies: bool, screenshot: Option<&Path>) -> Result<()> {
    ensure!(
        frames > 0,
        "world simulation requires positive --simulate N"
    );
    let cfg: Config = serde_json::from_slice(
        &std::fs::read(path).with_context(|| format!("reading {}", path.display()))?,
    )?;
    ensure!(cfg.bodies.len() <= 128, "too many bodies");
    let mut prefabs = BTreeMap::new();
    let rules = cfg
        .poi_rules
        .into_iter()
        .map(|r| -> Result<PoiRule> {
            let asset = Prefab::load(
                &path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(&r.prefab_path),
            )?;
            let ids: BTreeSet<_> = asset.entities.iter().map(|e| e.id).collect();
            ensure!(
                ids.len() == asset.entities.len() && ids.contains(&asset.root_id),
                "invalid prefab entity IDs"
            );
            // Every non-root must reach the root; reject orphaned/cyclic assets.
            for e in &asset.entities {
                let mut next = e.id;
                let mut seen = BTreeSet::new();
                while next != asset.root_id {
                    ensure!(seen.insert(next), "cyclic prefab");
                    next = asset
                        .entities
                        .iter()
                        .find(|e| e.id == next)
                        .and_then(|e| e.parent_id)
                        .context("orphaned prefab entity")?;
                }
            }
            ensure!(
                prefabs.insert(r.prefab_id, asset).is_none(),
                "duplicate prefab mapping"
            );
            Ok(PoiRule {
                prefab_id: r.prefab_id,
                weight: r.weight,
                ground: r.ground,
                min_y: r.min_y,
                max_y: r.max_y,
                radius: r.radius,
                max_drop: r.max_drop,
                clearance: r.clearance,
                spacing: r.spacing,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut timeline = timeline::Timeline::new(cfg.edits, cfg.structures, frames)?;
    let mut world = if let Some(j) = &cfg.journal {
        let journal = WorldJournal::open(path.parent().unwrap_or_else(|| Path::new(".")).join(j))?;
        let world =
            WorldSimulation::from_journal(journal, rules).map_err(|e| anyhow!(e.to_string()))?;
        ensure!(
            world.runtime().world().seed() == cfg.seed,
            "journal seed differs from config"
        );
        world
    } else {
        WorldSimulation::new(cfg.seed, rules).map_err(|e| anyhow!(e.to_string()))?
    };
    timeline.apply(&mut world, 0)?;
    if let Some(w) = cfg.water {
        world
            .request_water(WaterRegion {
                origin: w.origin,
                size: w.size,
            })
            .map_err(|e| anyhow!(e.to_string()))?;
        world.prime_water().map_err(|e| anyhow!(e.to_string()))?;
    }
    let position = |w: &WorldSimulation, xz: [i32; 2]| [xz[0], w.top_face_y(xz), xz[1]];
    let focus = cfg.focus.unwrap_or_else(|| {
        position(&world, cfg.bodies.first().map_or([0, 0], |b| b.xz))
            .map(|v| v.div_euclid(CHUNK_SIZE as i32))
    });
    let [Some(ax), Some(ay), Some(az)] = focus.map(|v| v.checked_mul(CHUNK_SIZE as i32)) else {
        anyhow::bail!("focus outside representable world");
    };
    let anchor = [ax, ay, az];
    let to_local = |p: [i32; 3]| {
        Vec3::from_array([0, 1, 2].map(|i| (i64::from(p[i]) - i64::from(anchor[i])) as f32))
    };
    let to_world = |p: Vec3| [0, 1, 2].map(|i| f64::from(anchor[i]) + f64::from(p[i]));
    let view = || WorldView {
        focus,
        horizontal: 1,
        vertical: 1,
        distant: 2,
        anchor,
    };
    let mut collision = ChunkCollision::new(
        CHUNK_SIZE as u8,
        |p: &ChunkPayload| ChunkInfo {
            coord: p.coord,
            origin: p.origin,
            version: p.version,
            boxes: p.colliders.len(),
        },
        |p, i| (p.colliders[i].min, p.colliders[i].max),
    );
    let mut nav = DynamicNav::new(128, 16);
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    let mut physics = PhysicsWorld::new();
    physics.ground_y = f32::NEG_INFINITY; // no implicit plane; only solid voxel boxes support bodies
    let mut starts = Vec::new();
    for body in &cfg.bodies {
        ensure!(
            body.spawn_above_ground.is_finite() && (0.5..=10.0).contains(&body.spawn_above_ground),
            "invalid body altitude"
        );
        let start =
            to_local(position(&world, body.xz)) + Vec3::new(0.5, body.spawn_above_ground, 0.5);
        let id = scene.add_cube("world test body", start);
        let entity = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        entity.rigidbody = Some(RigidbodyComponent::default());
        entity.box_collider = Some(BoxColliderComponent {
            size: Vec3::splat(0.5),
            ..Default::default()
        });
        starts.push((id, start));
    }
    let mut character = if let Some(ch) = &cfg.character {
        let id = scene.add_cube(
            "world character",
            to_local(position(&world, ch.xz)) + Vec3::new(0.5, 1.7, 0.5),
        );
        let e = scene.entities.iter_mut().find(|e| e.id == id).unwrap();
        e.has_mesh_renderer = false;
        let motor = SceneCharacter::new(CharacterSettings {
            ground_y: None,
            ..Default::default()
        })?;
        Some((id, motor, Vec3::from_array(ch.velocity)))
    } else {
        None
    };
    let mut character_grounded = false;
    let mut routes = None;
    let mut published = 0usize;
    let mut nav_submitted = false;
    let mut attached = BTreeMap::<[i32; 3], (u64, u64)>::new();
    let mut poi_count = 0i64;
    let mut nav_invalidations = 0u32;
    for tick in 0..frames {
        if tick > 0 {
            timeline.apply(&mut world, tick)?;
        }
        let frame = world
            .tick(view(), WorldBudget::default(), 1.0 / 60.0)
            .map_err(|e| anyhow!(e.to_string()))?;
        poi_count += frame.poi_added.len() as i64 - frame.poi_removed.len() as i64;
        for p in &frame.poi_removed {
            if let Some((id, _)) = attached.remove(&p.support) {
                scene.delete_entity_recursive(id);
            }
        }
        for p in &frame.poi_added {
            let asset = prefabs
                .get(&p.prefab_id)
                .context("missing configured POI prefab")?;
            let root = scene.add_empty("POI anchor", None);
            let anchor = scene.entities.last_mut().unwrap();
            anchor.position = to_local(p.support) + Vec3::new(0.5, 1., 0.5);
            anchor.rotation_deg.y = p.yaw_quarters as f32 * 90.0;
            asset
                .instantiate(&mut scene, Some(root), Vec3::ZERO)
                .context("missing prefab root")?;
            attached.insert(p.support, (root, p.prefab_id));
        }
        let mut nav_changed = false;
        for &coord in &frame.terrain.removed {
            nav_changed |= nav.remove(coord);
        }
        for p in &frame.terrain.replaced {
            let chunk = world
                .runtime()
                .world()
                .chunk(p.coord)
                .context("resident terrain payload disappeared")?;
            nav_changed |= nav.stage(p.coord, p.version, chunk.as_slice())?;
        }
        let delta = collision.update(
            &frame.terrain.removed,
            &frame.terrain.replaced,
            CollisionBudget {
                chunks: 64,
                boxes: 16384,
                retire: 16384,
            },
            |_| true,
        );
        ensure!(
            delta.rejected.is_empty(),
            "invalid terrain collision payload"
        );
        published += delta.replaced.len();
        nav.rebuild(64);
        if matches!(&routes, Some(Ok(path)) if !nav.is_current(path))
            || (nav_changed && matches!(&routes, Some(Err(_))))
        {
            nav_invalidations += 1;
            routes = None;
            nav_submitted = false;
        }
        if !nav_submitted
            && frame.terrain.stream_remaining == 0
            && frame.terrain.cook_remaining == 0
            && nav.pending_chunks() == 0
        {
            if let Some(req) = &cfg.nav {
                nav.submit(Request {
                    id: 1,
                    start: position(&world, req.start_xz),
                    goal: position(&world, req.goal_xz),
                    limits: Limits::default(),
                })?;
                nav_submitted = true;
            }
        }
        for completed in nav.advance(1024) {
            routes = Some(completed.outcome);
        }
        // Do not advance rigid bodies before their initial terrain colliders arrive.
        if frame.terrain.stream_remaining == 0
            && frame.terrain.cook_remaining == 0
            && delta.pending_chunks == 0
        {
            if let Some((id, motor, velocity)) = character.as_mut() {
                let result = collision.step_character(
                    &mut scene,
                    anchor,
                    motor,
                    *id,
                    *velocity,
                    false,
                    1.0 / 60.0,
                )?;
                character_grounded = result.movement.ground_state
                    == cairn_dynamics::character_controller::GroundState::Grounded;
            }
            collision.step(&mut physics, &mut scene, anchor, 1.0 / 60.0);
        }
    }
    let route = match routes {
        Some(Ok(path)) => {
            json!({"cells":path.cells,"cost":path.cost,"current":nav.is_current(&path)})
        }
        Some(Err(failed)) => json!({"failure":format!("{failed:?}")}),
        None => serde_json::Value::Null,
    };
    let mut report = json!({"seed":cfg.seed,"anchor":anchor,"frames":frames,"revision":world.revision(),"published_chunks":published,"collision_boxes":collision.active_boxes(),"nav_chunks":nav.resident_chunks(),"nav_pending":nav.pending_paths(),"nav_invalidations":nav_invalidations,"nav_route":route,"poi_count":poi_count,"poi_instances":attached.values().map(|(root,prefab)|json!({"root":root,"prefab_id":prefab})).collect::<Vec<_>>(),"far_chunks":world.far_resident().len(),"water":world.water().map(|w|json!({"volume_m3":w.volume_m3(),"dimensions":w.dimensions()}))});
    if let Some(changes) = timeline.report() {
        report["construction"] = changes;
    }
    if let Some((id, _, _)) = character {
        report["character"] =
            json!({"position":to_world(scene.world_position(id)),"grounded":character_grounded});
    }
    if report_bodies {
        report["bodies"]=starts.into_iter().map(|(id,start)|json!({"id":id,"start":to_world(start),"position":to_world(scene.world_position(id)),"velocity":physics.velocity(id).to_array()})).collect::<Vec<_>>().into();
    }
    if let Some(shot) = screenshot {
        crate::sim_world_snapshot::capture(
            &world,
            &scene,
            focus,
            path.parent().unwrap_or_else(|| Path::new(".")),
            shot,
        )?;
    }
    println!("{report}");
    Ok(())
}
