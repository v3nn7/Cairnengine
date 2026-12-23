//! Bounded GPU emitters, independent of the gameplay crate. See README.md for scheduling.

mod emitter;
mod pass;

pub use emitter::{Emitter, Gradient, Restart};
pub use pass::GpuParticles;

pub const SIMULATION_WGSL: &str = include_str!("simulation.wgsl");
pub const BILLBOARD_WGSL: &str = include_str!("billboard.wgsl");

/// Fixed upper bound on the serial prefix scan in the allocation pass.
pub const MAX_EMITTERS: usize = 256;
pub const MAX_PARTICLES: u32 = 1 << 20;
pub const MAX_STOPS: usize = 8;

/// Shared pool size and a separate limit on the work spent creating particles per step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub capacity: u32,
    pub max_spawns_per_step: u32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            capacity: 65_536,
            max_spawns_per_step: 8192,
        }
    }
}

/// First 32 bytes of the GPU counters. The first four words are DrawIndirectArgs.
/// The remaining buffer holds pairs of live count / inclusive spawn prefix per slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Counters {
    pub vertex_count: u32,
    pub instance_count: u32,
    pub first_vertex: u32,
    pub first_instance: u32,
    pub survived: u32,
    pub spawned: u32,
    pub dropped_requests: u32,
    pub reserved: u32,
}

#[cfg(test)]
mod tests;
