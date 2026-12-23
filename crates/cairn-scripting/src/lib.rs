//! Dynamic Rust `cdylib` scripting registry, manifest metadata, and templates for Cairn Engine.

mod compiler;

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Bumped whenever the C-ABI contract between Cairn Engine and compiled script plugins changes.
pub const SCRIPT_ABI_VERSION: u32 = 1;

/// Metadata describing a registered native Rust script module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptManifest {
    pub name: String,
    pub source_path: PathBuf,
    pub library_path: PathBuf,
    pub abi_version: u32,
    pub enabled: bool,
}

impl ScriptManifest {
    /// Creates an enabled script manifest targeting the current [`SCRIPT_ABI_VERSION`].
    pub fn new(
        name: impl Into<String>,
        source_path: impl Into<PathBuf>,
        library_path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            name: name.into(),
            source_path: source_path.into(),
            library_path: library_path.into(),
            abi_version: SCRIPT_ABI_VERSION,
            enabled: true,
        }
    }

    /// Returns `true` when this manifest matches the engine's current [`SCRIPT_ABI_VERSION`].
    pub fn is_compatible(&self) -> bool {
        self.abi_version == SCRIPT_ABI_VERSION
    }

    /// Compiles the script with the supplied `cairn-sdk` rlib using native `rustc`.
    ///
    /// Relative paths are resolved from the caller's working directory. A failed
    /// compile returns the compiler diagnostics and preserves the existing library.
    /// Invalid input, compiler launch errors and filesystem errors return `Err`.
    pub fn compile(&self, sdk_rlib: impl AsRef<Path>) -> io::Result<ScriptCompileResult> {
        compiler::compile(self, sdk_rlib.as_ref())
    }
}

/// Output captured from compiling a script crate into a native dynamic library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptCompileResult {
    pub success: bool,
    pub output_dll: Option<PathBuf>,
    pub stdout: String,
    pub stderr: String,
}

/// Serializable collection of registered script manifests.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRegistry {
    scripts: Vec<ScriptManifest>,
}

impl ScriptRegistry {
    /// Creates an empty script registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a script manifest, replacing any existing entry with the same `name`.
    pub fn register(&mut self, manifest: ScriptManifest) {
        if let Some(existing) = self.scripts.iter_mut().find(|s| s.name == manifest.name) {
            *existing = manifest;
        } else {
            self.scripts.push(manifest);
        }
    }

    /// Unregisters a script by `name`, returning the removed manifest if present.
    pub fn unregister(&mut self, name: &str) -> Option<ScriptManifest> {
        let index = self.scripts.iter().position(|s| s.name == name)?;
        Some(self.scripts.remove(index))
    }

    /// Returns a slice of all registered scripts.
    pub fn list(&self) -> &[ScriptManifest] {
        &self.scripts
    }

    /// Finds a registered script by `name`.
    pub fn find(&self, name: &str) -> Option<&ScriptManifest> {
        self.scripts.iter().find(|s| s.name == name)
    }

    /// Finds a registered script mutably by `name`.
    pub fn find_mut(&mut self, name: &str) -> Option<&mut ScriptManifest> {
        self.scripts.iter_mut().find(|s| s.name == name)
    }

    /// Serializes the registry to a pretty-printed JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a registry from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Saves the registry as JSON to `path`, creating parent directories when needed.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let json = self
            .to_json()
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        fs::write(path, json)
    }

    /// Loads a registry from a JSON file at `path`.
    pub fn load_from_file(path: impl AsRef<Path>) -> io::Result<Self> {
        let json = fs::read_to_string(path)?;
        Self::from_json(&json).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
    }
}

/// Generates a Rust 2024 `cdylib` starter script for the editor's native Play Mode.
///
/// Build it in the editor's Code tab or with [`ScriptManifest::compile`].
pub fn default_script_template(name: &str) -> String {
    let sanitized_name = name.replace(['\r', '\n'], " ");
    format!(
        r#"//! Cairn Engine native script: {sanitized_name}
//! Compile as a Rust 2024 `cdylib` targeting ABI version {SCRIPT_ABI_VERSION}.

use cairn_sdk::prelude::*;

/// Returns the ABI version this script was authored against.
#[unsafe(no_mangle)]
pub extern "C" fn cairn_script_abi_version() -> u32 {{
    CAIRN_SCRIPT_ABI_VERSION
}}

/// Called once when the script attaches to an entity.
#[unsafe(no_mangle)]
pub extern "C" fn cairn_on_start(entity_id: u64) {{
    let _ = entity_id;
}}

/// Rotates the attached entity 45 degrees per second while Play Mode runs.
#[unsafe(no_mangle)]
pub extern "C" fn cairn_on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {{
    let mut delta = ScriptTransformDelta::default();
    let rotation_step = ctx.dt * 45.0;
    if ctx.is_compatible()
        && ctx.dt >= 0.0
        && (ctx.rotation_deg[1] + rotation_step).is_finite()
    {{
        delta.rotate_deg(Vec3::new(0.0, rotation_step, 0.0));
    }}
    delta
}}
"#
    )
}

/// Returns the platform dynamic library file extension without a leading dot.
pub fn dylib_extension() -> &'static str {
    if cfg!(target_os = "windows") {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    }
}

/// C-ABI entry point exposing the scripting library's ABI version.
#[unsafe(no_mangle)]
pub extern "C" fn cairn_scripting_abi_version() -> u32 {
    SCRIPT_ABI_VERSION
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn sample_manifest(name: &str) -> ScriptManifest {
        let ext = dylib_extension();
        ScriptManifest::new(
            name,
            format!("scripts/{name}/src/lib.rs"),
            format!("scripts/{name}/target/release/{name}.{ext}"),
        )
    }

    #[test]
    fn registry_crud_operations() {
        let mut registry = ScriptRegistry::new();
        assert!(registry.list().is_empty());
        assert!(registry.find("player").is_none());

        registry.register(sample_manifest("player"));
        registry.register(sample_manifest("enemy"));
        assert_eq!(registry.list().len(), 2);

        let player = registry.find("player").expect("player should exist");
        assert!(player.enabled);
        assert!(player.is_compatible());

        // Re-registering the same name updates in place rather than duplicating.
        let mut updated = sample_manifest("player");
        updated.enabled = false;
        registry.register(updated.clone());
        assert_eq!(registry.list().len(), 2);
        assert_eq!(registry.find("player"), Some(&updated));

        // Mutable lookup allows toggling enabled flag.
        if let Some(enemy) = registry.find_mut("enemy") {
            enemy.enabled = false;
        }
        assert!(!registry.find("enemy").unwrap().enabled);

        let removed = registry.unregister("player");
        assert_eq!(removed, Some(updated));
        assert!(registry.find("player").is_none());
        assert_eq!(registry.list().len(), 1);
        assert!(registry.unregister("missing").is_none());
    }

    #[test]
    fn template_contains_rust_2024_cdylib_exports() {
        let template = default_script_template("spinner");
        assert!(template.contains("spinner"));
        assert!(template.contains("cdylib"));
        assert!(template.contains("Rust 2024"));
        assert!(template.contains("#[unsafe(no_mangle)]"));
        assert!(template.contains("pub extern \"C\" fn cairn_on_start(entity_id: u64)"));
        assert!(template.contains(
            "pub extern \"C\" fn cairn_on_update(ctx: ScriptTickContext) -> ScriptTransformDelta"
        ));
        assert!(template.contains(&SCRIPT_ABI_VERSION.to_string()));
    }

    #[test]
    fn serde_json_and_file_round_trip() {
        let mut registry = ScriptRegistry::new();
        registry.register(sample_manifest("camera_rig"));
        registry.register(sample_manifest("door_logic"));

        let json = registry.to_json().expect("serialize registry");
        let parsed = ScriptRegistry::from_json(&json).expect("deserialize registry");
        assert_eq!(parsed, registry);

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let temp_path = std::env::temp_dir()
            .join(format!("cairn_scripting_test_{nonce}"))
            .join("registry.json");

        registry
            .save_to_file(&temp_path)
            .expect("save registry to temp file");
        let loaded = ScriptRegistry::load_from_file(&temp_path).expect("load registry from file");
        assert_eq!(loaded, registry);

        let _ = fs::remove_file(&temp_path);
        if let Some(dir) = temp_path.parent() {
            let _ = fs::remove_dir(dir);
        }

        let result = ScriptCompileResult {
            success: true,
            output_dll: Some(PathBuf::from(format!("out.{}", dylib_extension()))),
            stdout: "compiled ok".to_string(),
            stderr: String::new(),
        };
        let result_json = serde_json::to_string(&result).expect("serialize compile result");
        let result_parsed: ScriptCompileResult =
            serde_json::from_str(&result_json).expect("deserialize compile result");
        assert_eq!(result_parsed, result);
    }

    #[test]
    fn platform_extension_and_abi_export() {
        let expected = if cfg!(target_os = "windows") {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        };
        assert_eq!(dylib_extension(), expected);
        assert_eq!(cairn_scripting_abi_version(), SCRIPT_ABI_VERSION);
    }
}
