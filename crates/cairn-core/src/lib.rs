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

pub use alloc::{ArenaAllocator, FrameAllocator, PoolAllocator, PoolHandle};
pub use animation::{AnimatorStateMachine, StateTransition, TransitionCondition};
pub use audio::{AudioListener, AudioVoiceState, AudioWorld, SpatialAcoustics, SpatialSample};
pub use camera::{CameraInput, FlyCamera};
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
pub use project::{PROJECT_MANIFEST_FILENAME, ProjectManifest, ProjectTemplate};
pub use runtime::{InputActions, Localization, SaveData};
pub use scene::{
    AudioSourceComponent, BoxColliderComponent, CameraComponent, Entity, LightComponent, LightKind,
    MeshKind, RigidbodyComponent, Scene, ScriptComponent,
};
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
