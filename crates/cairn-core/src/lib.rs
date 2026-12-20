use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub mod acoustics;
pub mod alloc;
pub mod animation;
pub mod asset_transfer;
pub mod audio;
pub mod behavior_tree;
pub mod camera;
pub mod cepak_crypto;
pub mod collab;
pub mod collab_server;
pub mod crash_handler;
pub mod ecs;
pub mod events;
pub mod fiber_scheduler;
pub mod game_ui;
pub mod gamepad;
pub mod ik;
pub mod job;
pub mod landscape;
pub mod lock_free;
pub mod logger;
pub mod material_graph;
pub mod multi_scene;
pub mod navigation;
pub mod octree;
pub mod pak;
pub mod particles_cpu;
pub mod physics;
pub mod physics_2d;
pub mod platform;
pub mod prediction;
pub mod prefab;
pub mod profiler;
pub mod project;
pub mod ragdoll;
pub mod runtime;
pub mod scene;
pub mod play_session;
pub mod play_replay;
pub mod wav;
pub mod scripting;
pub mod spatial_hash;
pub mod state_snapshot;
pub mod time;
pub mod timeline;
pub mod tween;
pub mod ui_screens;
pub mod undo_delta;
pub mod updater;
pub mod uuid;
pub mod vehicle;
pub mod visual_script;
pub mod world_streaming;
pub mod asset_db;
pub mod broadphase;
pub mod buoyancy;
pub mod bvh;
pub mod character_controller;
pub mod cloth;
pub mod config_store;
pub mod crowd_rvo;
pub mod destruction;
pub mod dialogue;
pub mod ecs_query;
pub mod fluid_sph;
pub mod input_actions;
pub mod inventory;
pub mod joint;
pub mod localization;
pub mod nav_mesh_bake;
pub mod network_sync;
pub mod noise;
pub mod path_smooth;
pub mod quest;
pub mod raycast;
pub mod replay;
pub mod rigidbody_island;
pub mod save_system;
pub mod scene_patch;
pub mod spline;
pub mod stat_block;
pub mod steering;
pub mod weather;
pub mod comp_animator;
pub mod comp_audio_reverb;
pub mod comp_breakable;
pub mod comp_canvas;
pub mod comp_character;
pub mod comp_checkpoint;
pub mod comp_decal;
pub mod comp_door;
pub mod comp_floating_text;
pub mod comp_health;
pub mod comp_interaction;
pub mod comp_light_probe;
pub mod comp_lod_group;
pub mod comp_look_at;
pub mod comp_nav_agent;
pub mod comp_nav_obstacle;
pub mod comp_network_id;
pub mod comp_particle_emitter;
pub mod comp_pickup;
pub mod comp_post_process;
pub mod comp_projectile;
pub mod comp_rect_transform;
pub mod comp_reflection_probe;
pub mod comp_spawner;
pub mod comp_spring_bone;
pub mod comp_tag_layer;
pub mod comp_terrain_foliage;
pub mod comp_trigger;
pub mod comp_waypoint_patrol;
pub mod comp_weapon;
pub mod comp_pack_ai;
pub mod comp_pack_audio;
pub mod comp_pack_combat;
pub mod comp_pack_fx;
pub mod comp_pack_movement;
pub mod comp_pack_physics;
pub mod comp_pack_render;
pub mod comp_pack_rpg;
pub mod comp_pack_ui;
pub mod comp_pack_world;
pub mod ability_system;
pub mod accessibility;
pub mod audio_mixer;
pub mod benchmark_runner;
pub mod collab_protocol;
pub mod component_registry;
pub mod crafting_system;
pub mod cutscene_director;
pub mod day_night_scheduler;
pub mod diagnostic_dump;
pub mod faction_system;
pub mod hierarchy_ops;
pub mod mod_loader;
pub mod pak_builder;
pub mod photo_mode;
pub mod physics_runtime;
pub mod prefab_instance;
pub mod procedural_city;
pub mod procedural_dungeon;
pub mod scene_graph_eval;
pub mod script_host;
pub mod spline_mesh;
pub mod ui_asset_browser;
pub mod ui_code_editor;
pub mod ui_console_model;
pub mod ui_graph_model;
pub mod ui_landscape_model;
pub mod ui_material_editor;
pub mod ui_profiler_model;
pub mod ui_quick_open;
pub mod ui_tilemap_model;
pub mod ui_timeline_model;
pub mod undo_history;
pub mod voxel_chunk;
pub mod weather_fx;

pub use alloc::{ArenaAllocator, FrameAllocator, PoolAllocator, PoolHandle};
pub use animation::{AnimatorStateMachine, StateTransition, TransitionCondition};
pub use audio::{AudioListener, AudioVoiceState, AudioWorld, SpatialAcoustics, SpatialSample};
pub use camera::{CameraInput, FlyCamera};
pub use cepak_crypto::{
    CARIN_MAGIC, CEPAK_MAGIC, CarinProjectBundle, CepakArchive, CepakError, KDF_ITERATIONS,
    NONCE_LEN, SALT_LEN, TAG_LEN, aes256_ctr_xor, chacha20_block, chacha20_poly1305_open,
    chacha20_poly1305_seal, derive_key_from_passphrase, derive_miasma_key, hchacha20,
    hmac_sha256, open_container, os_random_bytes, poly1305_tag, seal_container,
    seal_container_with_nonces, sha256, xchacha20_poly1305_open, xchacha20_poly1305_seal,
};
pub use ecs::{Archetype, ArchetypeStore, EcsEntity};
pub use ik::{TwoBoneIkResult, solve_two_bone_ik};
pub use job::JobSystem;
pub use landscape::Landscape;
pub use lock_free::LockFreeQueue;
pub use material_graph::{
    MaterialGraph, MaterialGraphError, MaterialNode, NodeId, PbrMaterialOutput,
};
pub use navigation::{CrowdAgent, GridCell, NavGrid, RvoCrowd};
pub use pak::PakArchive;
pub use physics::PhysicsWorld;
pub use prefab::{Prefab, ScenePatch, ScenePatchOp};
pub use profiler::{Profiler, ScopeSample};
pub use project::{
    PROJECT_MANIFEST_FILENAME, ProjectManifest, ProjectTemplate, init_project_git_repo,
    set_project_git_remote,
};
pub use runtime::{InputActions, Localization, SaveData};
pub use play_session::{PlayEvent, PlayInput, PlaySession, resolve_player_collision};
pub use play_replay::PlayReplay;
pub use scene::{
    AudioSourceComponent, BoxColliderComponent, CameraComponent, Entity, LightComponent, LightKind,
    MeshKind, RigidbodyComponent, Scene, ScriptComponent,
};
pub use wav::{WavClip, decode_wav, resample_mono};
pub use scripting::{
    CAIRN_SCRIPT_ABI_VERSION, ScriptModuleDescriptor, ScriptTickContext, ScriptTransformDelta,
    ScriptVTable,
};
pub use time::Time;
pub use timeline::{InterpolationMode, Timeline, Vec3Keyframe, Vec3Track};
pub use updater::{DEFAULT_UPDATE_MANIFEST_URL, UpdateManifest, UpdateStatus, check_for_updates};
pub use uuid::Uuid;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Atomically writes `contents` to `path` via a unique sibling temp file and rename.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("cairn"),
        std::process::id(),
        seq
    );
    let tmp_path = path.with_file_name(tmp_name);
    if let Err(err) = fs::write(&tmp_path, contents) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err)
            .with_context(|| format!("Failed to write temp file: {}", tmp_path.display()));
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err)
            .with_context(|| format!("Failed to atomically replace file: {}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_creates_overwrites_and_cleans_temp() {
        let dir = std::env::temp_dir().join("cairn_core_atomic_write_test");
        let _ = fs::remove_dir_all(&dir);
        let target = dir.join("nested/state.json");

        atomic_write(&target, b"{\"v\":1}").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"v\":1}");

        atomic_write(&target, b"{\"v\":2}").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"v\":2}");

        let entries: Vec<_> = fs::read_dir(dir.join("nested"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["state.json"]);

        let _ = fs::remove_dir_all(&dir);
    }
}
