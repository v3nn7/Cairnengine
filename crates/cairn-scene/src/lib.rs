//! Scene graph, entities, ECS, prefabs, timelines, camera, and the play-session loop.

pub mod camera;
pub mod ecs;
pub mod ecs_query;
pub mod forest;
pub use forest::{ForestSettings, Landform};
pub mod hierarchy_ops;
pub mod material_graph;
pub mod multi_scene;
pub mod play_replay;
pub mod play_session;
mod post_volume;
pub mod prefab;
pub mod prefab_instance;
pub mod rotation_track;
pub mod scene;
pub mod scene_graph_eval;
pub mod scene_patch;
mod snow;
pub mod state_snapshot;
pub mod timeline;
pub mod world_streaming;

pub use camera::{CameraInput, FlyCamera};
pub use ecs::{Archetype, ArchetypeStore, EcsEntity};
pub use material_graph::{
    MaterialGraph, MaterialGraphError, MaterialNode, NodeId, PbrMaterialOutput,
};
pub use play_replay::PlayReplay;
pub use play_session::{PlayEvent, PlayInput, PlaySession, resolve_player_collision};
pub use prefab::{Prefab, ScenePatch, ScenePatchOp};
pub use rotation_track::{RotationKeyframe, RotationTrack};
pub use scene::{
    AudioSourceComponent, BoxColliderComponent, CameraComponent, Entity, LightComponent, LightKind,
    MeshKind, RigidbodyComponent, Scene, ScriptComponent,
};
pub use snow::Snow;
pub use timeline::{InterpolationMode, Timeline, Vec3Keyframe, Vec3Track};

pub mod skeleton;
pub use skeleton::{RigNode, Skeleton, SkeletonAsset, SkinJoint, SkinSampler};

pub mod gltf_rig;

pub mod next_38_save_migrations;

pub mod actor_animation;
pub mod next_24_animation_blend;
pub mod next_60_input_actions;
pub use skeleton::{next_25_limb_ik, next_26_animation_layers};
