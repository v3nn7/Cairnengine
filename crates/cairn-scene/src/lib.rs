//! Scene graph, entities, ECS, prefabs, timelines, camera, and the play-session loop.

pub mod camera;
pub mod ecs;
pub mod ecs_query;
pub mod hierarchy_ops;
pub mod material_graph;
pub mod multi_scene;
pub mod play_replay;
pub mod play_session;
pub mod prefab;
pub mod prefab_instance;
pub mod scene;
pub mod scene_graph_eval;
pub mod scene_patch;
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
pub use scene::{
    AudioSourceComponent, BoxColliderComponent, CameraComponent, Entity, LightComponent, LightKind,
    MeshKind, RigidbodyComponent, Scene, ScriptComponent,
};
pub use timeline::{InterpolationMode, Timeline, Vec3Keyframe, Vec3Track};
