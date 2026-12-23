//! Depth-limited single scattering from the four Cairn forward light slots.
//! The host keeps ownership of the atmosphere, HDR target and tone map.
//! See INTEGRATION.md for the pass order and the isolated test harness.

mod pass;
mod plan;

pub use pass::{Mist, VolumePass};
pub use plan::{Budget, Frame, Report, SLOTS, Shape, scene_shapes};

/// Import the actual atmosphere once, without its sky/surface entry points.
pub const VOLUME_WGSL: &str = concat!(
    include_str!("../experimental_atmosphere/atmosphere.wgsl"),
    "\n",
    include_str!("volume.wgsl"),
);

#[cfg(test)]
mod headless;
#[cfg(test)]
mod tests;
