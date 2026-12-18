pub mod camera_uniform;
pub mod context;
pub mod depth;
pub mod image_diff;
pub mod mesh;
pub mod render_graph;
pub mod renderer;
pub mod shader_check;
pub mod transient_pool;

pub use camera_uniform::{CameraUniform, ShadingMode};
pub use context::{GpuContext, HeadlessGpu};
pub use depth::DepthTexture;
pub use image_diff::{ImageDiffReport, diff_rgba};
pub use render_graph::{PassId, RenderGraph, RenderPassNode, ResourceId};
pub use renderer::{
    OffscreenTarget, SceneRenderer, readback_texture_rgba, render_headless_frame_to_png,
};
pub use shader_check::{validate_wgsl_file, validate_wgsl_source};
pub use transient_pool::{TransientImageDesc, TransientImagePool};
