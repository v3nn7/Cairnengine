//! Standalone rustc test root. This file is intentionally outside the module tree.
//! The production scheduler and the engine's real size calculations are shared.

#[path = "../texture_compress.rs"]
pub mod texture_compress;
#[path = "../texture_cooker.rs"]
pub mod texture_cooker;

mod budget;
mod feedback;
pub use budget::*;
pub use feedback::*;

#[cfg(test)]
mod tests;
