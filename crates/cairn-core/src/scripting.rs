//! Native Rust `cdylib` hot-reload scripting C-ABI contract and metadata registry.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Bumped whenever the C-ABI layout between engine and script `cdylib` plugins changes.
pub const CAIRN_SCRIPT_ABI_VERSION: u32 = 1;

/// C-ABI snapshot passed to native script modules on each update tick.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptTickContext {
    pub abi_version: u32,
    pub entity_id: u64,
    pub dt: f32,
    pub elapsed: f32,
    pub position: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: [f32; 3],
}

/// C-ABI output returned by native script modules to mutate entity transform cleanly.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptTransformDelta {
    pub position_offset: [f32; 3],
    pub rotation_offset_deg: [f32; 3],
    pub scale_mul: [f32; 3],
}

impl Default for ScriptTransformDelta {
    fn default() -> Self {
        Self {
            position_offset: [0.0; 3],
            rotation_offset_deg: [0.0; 3],
            scale_mul: [1.0; 3],
        }
    }
}

/// Function pointer table exported by a compiled Rust `cdylib` script module.
#[repr(C)]
pub struct ScriptVTable {
    pub abi_version: u32,
    pub on_start: Option<extern "C" fn(entity_id: u64)>,
    pub on_update: Option<extern "C" fn(ctx: ScriptTickContext) -> ScriptTransformDelta>,
    pub on_destroy: Option<extern "C" fn(entity_id: u64)>,
}

impl ScriptVTable {
    /// Checks ABI compatibility before invoking any plugin callback.
    pub fn is_compatible(&self) -> bool {
        self.abi_version == CAIRN_SCRIPT_ABI_VERSION
    }
}

/// Serializable metadata describing a hot-reloadable native Rust script module.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptModuleDescriptor {
    pub name: String,
    pub library_path: PathBuf,
    pub entry_symbol: String,
    pub abi_version: u32,
}

impl ScriptModuleDescriptor {
    pub fn new(name: impl Into<String>, library_path: impl Into<PathBuf>) -> Self {
        Self {
            name: name.into(),
            library_path: library_path.into(),
            entry_symbol: "cairn_script_vtable".to_string(),
            abi_version: CAIRN_SCRIPT_ABI_VERSION,
        }
    }

    pub fn is_compatible(&self) -> bool {
        self.abi_version == CAIRN_SCRIPT_ABI_VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn dummy_update(ctx: ScriptTickContext) -> ScriptTransformDelta {
        ScriptTransformDelta {
            position_offset: [0.0, ctx.dt * 2.0, 0.0],
            rotation_offset_deg: [0.0, ctx.dt * 90.0, 0.0],
            scale_mul: [1.0; 3],
        }
    }

    #[test]
    fn script_vtable_validates_abi_and_returns_transform_delta() {
        let vtable = ScriptVTable {
            abi_version: CAIRN_SCRIPT_ABI_VERSION,
            on_start: None,
            on_update: Some(dummy_update),
            on_destroy: None,
        };
        assert!(vtable.is_compatible());

        let ctx = ScriptTickContext {
            abi_version: CAIRN_SCRIPT_ABI_VERSION,
            entity_id: 7,
            dt: 0.5,
            elapsed: 1.0,
            position: [0.0; 3],
            rotation_deg: [0.0; 3],
            scale: [1.0; 3],
        };
        let delta = (vtable.on_update.unwrap())(ctx);
        assert!((delta.position_offset[1] - 1.0).abs() < 1e-6);
        assert!((delta.rotation_offset_deg[1] - 45.0).abs() < 1e-6);

        let incompatible = ScriptModuleDescriptor {
            name: "OldPlugin".to_string(),
            library_path: PathBuf::from("old.dll"),
            entry_symbol: "cairn_script_vtable".to_string(),
            abi_version: CAIRN_SCRIPT_ABI_VERSION + 1,
        };
        assert!(!incompatible.is_compatible());
    }
}
