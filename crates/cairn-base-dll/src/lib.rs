//! Emits the standalone `cairn_base.dll` artifact.
//!
//! `cairn-base` is rlib-only; this shim exists because rustc rejects units
//! that dynamically link 2+ sibling engine dylibs sharing statically-embedded
//! upstream crates, and every engine crate depends on base. See
//! `.cargo/config.toml` for the full rationale.

pub use cairn_base::*;
