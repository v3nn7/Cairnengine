//! Standalone rustc test root. This file is never imported by the render crate.
#![allow(dead_code)]

#[path = "../camera_uniform.rs"]
mod camera_uniform;
pub use camera_uniform::CameraUniform;
#[path = "../depth.rs"]
pub mod depth;
#[path = "../experimental_postfx/mod.rs"]
pub mod experimental_postfx;
#[path = "mod.rs"]
pub mod next_53_volumetric_lights;
