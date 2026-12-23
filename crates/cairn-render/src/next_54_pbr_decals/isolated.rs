//! Small rustc test root. Compile with the crate's existing dependencies
//! and filter to next_54_pbr_decals. Never register this file in lib.rs.
#![allow(dead_code)]

#[path = "../decal_system.rs"]
mod decal_system;
#[path = "../forward_source.rs"]
mod forward_source;
#[path = "../shader_check.rs"]
mod shader_check;
use shader_check::validate_wgsl_source;
#[path = "mod.rs"]
mod next_54_pbr_decals;
