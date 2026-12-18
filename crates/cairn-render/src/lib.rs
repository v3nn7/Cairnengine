pub mod camera_uniform;
pub mod context;
pub mod depth;
pub mod environment;
pub mod gpu_culling;
pub mod hud_renderer;
pub mod image_diff;
pub mod light_grid;
pub mod mesh;
pub mod mesh_cooker;
pub mod mesh_lod;
pub mod meshlets;
pub mod particles;
pub mod probes;
pub mod render_graph;
pub mod render_thread;
pub mod renderer;
pub mod restir;
pub mod sdf_gi;
pub mod shader_check;
pub mod sprites;
pub mod texture_cooker;
pub mod transient_pool;
pub mod vsm;

pub use camera_uniform::{CameraUniform, ShadingMode};
pub use context::{GpuContext, HeadlessGpu};
pub use depth::DepthTexture;
pub use environment::{EnvironmentCache, EnvironmentKey, EnvironmentMap};
pub use image_diff::{ImageDiffReport, diff_rgba};
pub use mesh_lod::{MeshLod, MeshLodReport};
pub use render_graph::{PassId, RenderGraph, RenderPassNode, ResourceId};
pub use renderer::{
    OffscreenTarget, SceneRenderer, readback_texture_rgba, render_headless_frame_to_png,
};
pub use shader_check::{validate_wgsl_file, validate_wgsl_source};
pub use transient_pool::{TransientImageDesc, TransientImagePool};
