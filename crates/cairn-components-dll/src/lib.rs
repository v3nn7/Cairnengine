//! Emits the standalone `cairn_components.dll` artifact.
//!
//! `cairn-components` is rlib-only; this shim exists because rustc rejects
//! units that dynamically link 2+ sibling engine dylibs sharing
//! statically-embedded upstream crates, and every engine crate depends on
//! components. See `.cargo/config.toml` for the full rationale.

pub use cairn_components::*;
