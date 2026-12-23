//! Material texture streaming. See README.md for the render-thread handoff.

mod budget;
mod feedback;
mod gpu;

pub use budget::*;
pub use feedback::*;
pub use gpu::GpuTail;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[test]
fn validate_feedback_shader() {
    crate::shader_check::validate_wgsl_source(FEEDBACK_WGSL, "mip_feedback.wgsl").unwrap();
}
