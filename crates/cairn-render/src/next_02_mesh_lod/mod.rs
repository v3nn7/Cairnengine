//! Static, indexed glTF LODs. Cook once per asset, update once per visible
//! instance per view, then reuse the result across passes. See README.md.

mod chain;
mod cluster;
mod view;
mod welded;

pub use chain::{IndexLods, LodRanges};
pub use view::{LodChoice, LodDraw, LodFrame, LodView};

/// Append to the forward shader. Pass the half-open coverage interval flat.
pub const COVERAGE_WGSL: &str = include_str!("coverage.wgsl");

/// Parallel to InstanceRaw in the forward pass, including single-LOD objects.
pub const COVERAGE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<[u32; 2]>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &[wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32x2,
        offset: 0,
        shader_location: 10,
    }],
};

#[cfg(test)]
mod tests;
