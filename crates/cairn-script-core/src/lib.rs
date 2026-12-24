//! Scripting contracts: C-ABI vtable types, script host, and visual scripting.

pub mod managed;
pub mod next_57_script_reload;
pub mod next_58_script_debugger;
pub mod script_host;
pub mod scripting;
pub mod visual_script;

pub use scripting::{
    CAIRN_SCRIPT_ABI_VERSION, ScriptModuleDescriptor, ScriptTickContext, ScriptTransformDelta,
    ScriptVTable,
};
