use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Target platform supported by [`GameExporter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetPlatform {
    Windows,
    Linux,
    Web,
}

impl TargetPlatform {
    /// Returns all supported export target platforms.
    pub const fn all() -> &'static [TargetPlatform] {
        &[Self::Windows, Self::Linux, Self::Web]
    }

    /// Returns the lowercase identifier used in manifests and paths.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Linux => "linux",
            Self::Web => "web",
        }
    }

    /// Returns a human-readable label for UI display.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Windows => "Windows (x86_64)",
            Self::Linux => "Linux (x86_64)",
            Self::Web => "Web (WASM)",
        }
    }

    /// Returns the primary executable file extension for this platform.
    pub const fn executable_extension(self) -> &'static str {
        match self {
            Self::Windows => ".exe",
            Self::Linux => "",
            Self::Web => ".wasm",
        }
    }

    /// Returns the native dynamic library extension, or `None` for Web/WASM.
    pub const fn dynamic_library_extension(self) -> Option<&'static str> {
        match self {
            Self::Windows => Some(".dll"),
            Self::Linux => Some(".so"),
            Self::Web => None,
        }
    }

    /// Returns the default Rust target triple for this platform.
    pub const fn default_target_triple(self) -> &'static str {
        match self {
            Self::Windows => "x86_64-pc-windows-msvc",
            Self::Linux => "x86_64-unknown-linux-gnu",
            Self::Web => "wasm32-unknown-unknown",
        }
    }
}

impl fmt::Display for TargetPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Configuration describing a single game export operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportConfig {
    pub project_name: String,
    pub version: String,
    pub target: TargetPlatform,
    pub project_root: PathBuf,
    pub output_dir: PathBuf,
    pub release: bool,
    pub include_debug_symbols: bool,
    pub pak_assets: bool,
    pub pak_name: String,
    pub entry_scene: String,
    #[serde(default)]
    pub extra_dlls: Vec<String>,
    #[serde(default)]
    pub extra_assets: Vec<String>,
}

impl ExportConfig {
    /// Creates an [`ExportConfig`] with sensible release export defaults.
    pub fn new(
        project_name: impl Into<String>,
        version: impl Into<String>,
        target: TargetPlatform,
        project_root: impl Into<PathBuf>,
        output_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            project_name: project_name.into(),
            version: version.into(),
            target,
            project_root: project_root.into(),
            output_dir: output_dir.into(),
            release: true,
            include_debug_symbols: false,
            pak_assets: true,
            pak_name: "assets.pak".to_string(),
            entry_scene: "scenes/main.cairn".to_string(),
            extra_dlls: Vec::new(),
            extra_assets: Vec::new(),
        }
    }

    /// Validates all fields required to construct an [`ExportPlan`].
    pub fn validate(&self) -> Result<(), ExportError> {
        if sanitize_artifact_stem(&self.project_name).is_empty() {
            return Err(ExportError::InvalidProjectName(self.project_name.clone()));
        }
        if self.version.trim().is_empty() {
            return Err(ExportError::EmptyVersion);
        }
        if self.entry_scene.trim().is_empty() {
            return Err(ExportError::EmptyEntryScene);
        }
        validate_relative_path("entry_scene", &self.entry_scene)?;
        if self.pak_assets {
            if self.pak_name.trim().is_empty() {
                return Err(ExportError::EmptyPakName);
            }
            validate_relative_path("pak_name", &self.pak_name)?;
        }
        for dll in &self.extra_dlls {
            validate_relative_path("extra_dlls", dll)?;
        }
        for asset in &self.extra_assets {
            validate_relative_path("extra_assets", asset)?;
        }
        Ok(())
    }
}

/// Classification of an entry in an [`ExportPlan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestEntryKind {
    Binary,
    DynamicLibrary,
    PakArchive,
    Manifest,
    WebAsset,
    DebugSymbols,
}

/// A single artifact scheduled to be staged or bundled in an export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportManifestEntry {
    pub kind: ManifestEntryKind,
    pub source_hint: String,
    pub dest_relative_path: PathBuf,
    pub required: bool,
    pub description: String,
}

/// Validated, side-effect-free export plan detailing binaries, shared libraries, and pak entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPlan {
    pub project_name: String,
    pub version: String,
    pub target: TargetPlatform,
    pub target_triple: String,
    pub release: bool,
    pub output_dir: PathBuf,
    pub entries: Vec<ExportManifestEntry>,
}

impl ExportPlan {
    /// Returns all executable/WASM binary entries.
    pub fn binaries(&self) -> Vec<&ExportManifestEntry> {
        self.entries
            .iter()
            .filter(|e| e.kind == ManifestEntryKind::Binary)
            .collect()
    }

    /// Returns all dynamic library / shared object entries.
    pub fn dynamic_libraries(&self) -> Vec<&ExportManifestEntry> {
        self.entries
            .iter()
            .filter(|e| e.kind == ManifestEntryKind::DynamicLibrary)
            .collect()
    }

    /// Returns all pak archive and asset manifest entries.
    pub fn pak_entries(&self) -> Vec<&ExportManifestEntry> {
        self.entries
            .iter()
            .filter(|e| e.kind == ManifestEntryKind::PakArchive)
            .collect()
    }

    /// Returns all web host / JS glue entries.
    pub fn web_assets(&self) -> Vec<&ExportManifestEntry> {
        self.entries
            .iter()
            .filter(|e| e.kind == ManifestEntryKind::WebAsset)
            .collect()
    }

    /// Returns all entries marked as required for a runnable build.
    pub fn required_entries(&self) -> Vec<&ExportManifestEntry> {
        self.entries.iter().filter(|e| e.required).collect()
    }

    /// Returns the total number of entries in this plan.
    pub fn total_entries(&self) -> usize {
        self.entries.len()
    }

    /// Serializes the export plan to pretty-printed JSON.
    pub fn to_manifest_json(&self) -> Result<String, ExportError> {
        serde_json::to_string_pretty(self).map_err(|e| ExportError::Serialization(e.to_string()))
    }
}

/// Errors produced when validating an [`ExportConfig`] or building an [`ExportPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    InvalidProjectName(String),
    EmptyVersion,
    EmptyEntryScene,
    EmptyPakName,
    InvalidRelativePath { field: &'static str, path: String },
    DuplicateDestination(PathBuf),
    Serialization(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidProjectName(name) => {
                write!(
                    f,
                    "project name '{name}' does not contain any valid filename characters"
                )
            }
            Self::EmptyVersion => write!(f, "export version must not be empty"),
            Self::EmptyEntryScene => write!(f, "entry scene path must not be empty"),
            Self::EmptyPakName => write!(f, "pak archive name must not be empty"),
            Self::InvalidRelativePath { field, path } => {
                write!(
                    f,
                    "field '{field}' must be a safe relative path, got '{path}'"
                )
            }
            Self::DuplicateDestination(path) => {
                write!(f, "duplicate export destination path '{}'", path.display())
            }
            Self::Serialization(msg) => write!(f, "failed to serialize export manifest: {msg}"),
        }
    }
}

impl Error for ExportError {}

/// Plans standalone game exports for Windows, Linux, and Web targets.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GameExporter {
    engine_bin_dir: Option<PathBuf>,
}

impl GameExporter {
    /// Creates a new [`GameExporter`] without a custom engine binary directory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configures the directory containing prebuilt Cairn runtime binaries/libraries.
    pub fn with_engine_bin_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.engine_bin_dir = Some(dir.into());
        self
    }

    /// Returns the configured engine binary directory, if any.
    pub fn engine_bin_dir(&self) -> Option<&Path> {
        self.engine_bin_dir.as_deref()
    }

    /// Validates `config` and builds a platform-specific [`ExportPlan`].
    pub fn build_export_plan(&self, config: &ExportConfig) -> Result<ExportPlan, ExportError> {
        config.validate()?;

        let stem = sanitize_artifact_stem(&config.project_name);
        let profile_dir = if config.release { "release" } else { "debug" };
        let target_triple = config.target.default_target_triple();
        let mut entries = Vec::new();

        match config.target {
            TargetPlatform::Windows => {
                let exe_name = format!("{stem}{}", config.target.executable_extension());
                entries.push(ExportManifestEntry {
                    kind: ManifestEntryKind::Binary,
                    source_hint: self.source_hint(profile_dir, target_triple, &exe_name),
                    dest_relative_path: PathBuf::from(&exe_name),
                    required: true,
                    description: "Standalone Windows game executable".to_string(),
                });

                if config.include_debug_symbols {
                    let pdb_name = format!("{stem}.pdb");
                    entries.push(ExportManifestEntry {
                        kind: ManifestEntryKind::DebugSymbols,
                        source_hint: self.source_hint(profile_dir, target_triple, &pdb_name),
                        dest_relative_path: PathBuf::from(&pdb_name),
                        required: false,
                        description: "Windows PDB debug symbols".to_string(),
                    });
                }

                for (dll, required, desc) in [
                    (
                        "dxcompiler.dll",
                        false,
                        "Optional DirectX shader compiler runtime (wgpu DX12)",
                    ),
                    (
                        "dxil.dll",
                        false,
                        "Optional DirectX IL validator runtime (wgpu DX12)",
                    ),
                    (
                        "vcruntime140.dll",
                        true,
                        "MSVC C runtime library required on clean Windows installs",
                    ),
                ] {
                    entries.push(ExportManifestEntry {
                        kind: ManifestEntryKind::DynamicLibrary,
                        source_hint: dll.to_string(),
                        dest_relative_path: PathBuf::from(dll),
                        required,
                        description: desc.to_string(),
                    });
                }
            }
            TargetPlatform::Linux => {
                entries.push(ExportManifestEntry {
                    kind: ManifestEntryKind::Binary,
                    source_hint: self.source_hint(profile_dir, target_triple, &stem),
                    dest_relative_path: PathBuf::from(&stem),
                    required: true,
                    description: "Standalone Linux game executable".to_string(),
                });

                if config.include_debug_symbols {
                    let dbg_name = format!("{stem}.debug");
                    entries.push(ExportManifestEntry {
                        kind: ManifestEntryKind::DebugSymbols,
                        source_hint: self.source_hint(profile_dir, target_triple, &dbg_name),
                        dest_relative_path: PathBuf::from(&dbg_name),
                        required: false,
                        description: "Linux split debug symbols".to_string(),
                    });
                }

                entries.push(ExportManifestEntry {
                    kind: ManifestEntryKind::DynamicLibrary,
                    source_hint: "libvulkan.so.1".to_string(),
                    dest_relative_path: PathBuf::from("lib").join("libvulkan.so.1"),
                    required: false,
                    description: "Optional bundled Vulkan loader (falls back to system library)"
                        .to_string(),
                });
            }
            TargetPlatform::Web => {
                let wasm_name = format!("{stem}_bg.wasm");
                let js_name = format!("{stem}.js");
                entries.push(ExportManifestEntry {
                    kind: ManifestEntryKind::Binary,
                    source_hint: self.source_hint(profile_dir, target_triple, &wasm_name),
                    dest_relative_path: PathBuf::from("pkg").join(&wasm_name),
                    required: true,
                    description: "Compiled WebAssembly game module".to_string(),
                });
                entries.push(ExportManifestEntry {
                    kind: ManifestEntryKind::WebAsset,
                    source_hint: format!("pkg/{js_name}"),
                    dest_relative_path: PathBuf::from("pkg").join(&js_name),
                    required: true,
                    description: "wasm-bindgen JavaScript loader module".to_string(),
                });
                entries.push(ExportManifestEntry {
                    kind: ManifestEntryKind::WebAsset,
                    source_hint: "templates/index.html".to_string(),
                    dest_relative_path: PathBuf::from("index.html"),
                    required: true,
                    description: "Web host HTML page with canvas mount".to_string(),
                });

                if config.include_debug_symbols {
                    let map_name = format!("{wasm_name}.map");
                    entries.push(ExportManifestEntry {
                        kind: ManifestEntryKind::DebugSymbols,
                        source_hint: self.source_hint(profile_dir, target_triple, &map_name),
                        dest_relative_path: PathBuf::from("pkg").join(&map_name),
                        required: false,
                        description: "WebAssembly source map".to_string(),
                    });
                }
            }
        }

        // User-supplied native libraries (e.g. plugin DLLs/SOs). Ignored only if Web has none,
        // or staged verbatim if explicitly specified.
        for dll in &config.extra_dlls {
            let rel = normalize_relative_path(dll);
            entries.push(ExportManifestEntry {
                kind: ManifestEntryKind::DynamicLibrary,
                source_hint: dll.clone(),
                dest_relative_path: rel,
                required: true,
                description: "Additional project dynamic library".to_string(),
            });
        }

        // Pak archive & manifest entries.
        if config.pak_assets {
            let pak_rel = normalize_relative_path(&config.pak_name);
            entries.push(ExportManifestEntry {
                kind: ManifestEntryKind::PakArchive,
                source_hint: config.entry_scene.clone(),
                dest_relative_path: pak_rel,
                required: true,
                description: format!(
                    "Packed asset archive starting from '{}'",
                    config.entry_scene
                ),
            });
            entries.push(ExportManifestEntry {
                kind: ManifestEntryKind::Manifest,
                source_hint: "pak_manifest.json".to_string(),
                dest_relative_path: PathBuf::from("pak_manifest.json"),
                required: true,
                description: "Index and checksum manifest for packed game assets".to_string(),
            });
        } else {
            let scene_rel = normalize_relative_path(&config.entry_scene);
            entries.push(ExportManifestEntry {
                kind: ManifestEntryKind::PakArchive,
                source_hint: config.entry_scene.clone(),
                dest_relative_path: scene_rel,
                required: true,
                description: "Unpacked entry scene asset".to_string(),
            });
        }

        for asset in &config.extra_assets {
            let rel = normalize_relative_path(asset);
            entries.push(ExportManifestEntry {
                kind: ManifestEntryKind::PakArchive,
                source_hint: asset.clone(),
                dest_relative_path: rel,
                required: true,
                description: "Additional project asset entry".to_string(),
            });
        }

        // Export descriptor manifest.
        entries.push(ExportManifestEntry {
            kind: ManifestEntryKind::Manifest,
            source_hint: "generated".to_string(),
            dest_relative_path: PathBuf::from("export_manifest.json"),
            required: true,
            description: "Export build metadata and artifact manifest".to_string(),
        });

        ensure_unique_destinations(&entries)?;

        Ok(ExportPlan {
            project_name: config.project_name.clone(),
            version: config.version.clone(),
            target: config.target,
            target_triple: target_triple.to_string(),
            release: config.release,
            output_dir: config.output_dir.clone(),
            entries,
        })
    }

    fn source_hint(&self, profile_dir: &str, target_triple: &str, artifact: &str) -> String {
        if let Some(ref bin_dir) = self.engine_bin_dir {
            bin_dir.join(artifact).to_string_lossy().into_owned()
        } else {
            format!("target/{target_triple}/{profile_dir}/{artifact}")
        }
    }
}

fn sanitize_artifact_stem(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_was_sep = false;

    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_was_sep = false;
        } else if (ch == '-' || ch == '_' || ch.is_whitespace()) && !last_was_sep && !out.is_empty()
        {
            out.push('-');
            last_was_sep = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }

    out
}

fn validate_relative_path(field: &'static str, raw: &str) -> Result<(), ExportError> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(ExportError::InvalidRelativePath {
            field,
            path: raw.to_string(),
        });
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(ExportError::InvalidRelativePath {
            field,
            path: raw.to_string(),
        });
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(ExportError::InvalidRelativePath {
            field,
            path: raw.to_string(),
        });
    }

    let mut has_normal = false;
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(ExportError::InvalidRelativePath {
                field,
                path: raw.to_string(),
            });
        }
        let mut comps = Path::new(segment).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(_)), None) => has_normal = true,
            _ => {
                return Err(ExportError::InvalidRelativePath {
                    field,
                    path: raw.to_string(),
                });
            }
        }
    }

    if !has_normal {
        return Err(ExportError::InvalidRelativePath {
            field,
            path: raw.to_string(),
        });
    }

    Ok(())
}

fn normalize_relative_path(raw: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        path.push(segment);
    }
    path
}

fn ensure_unique_destinations(entries: &[ExportManifestEntry]) -> Result<(), ExportError> {
    let mut seen = HashSet::with_capacity(entries.len());
    for entry in entries {
        if !seen.insert(entry.dest_relative_path.clone()) {
            return Err(ExportError::DuplicateDestination(
                entry.dest_relative_path.clone(),
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config(target: TargetPlatform) -> ExportConfig {
        ExportConfig::new(
            "My Awesome Game",
            "0.3.0",
            target,
            "/workspace/my_game",
            "/workspace/dist",
        )
    }

    #[test]
    fn windows_export_plan_includes_exe_dlls_and_pak_manifest() {
        let exporter = GameExporter::new();
        let mut config = sample_config(TargetPlatform::Windows);
        config.extra_dlls.push("plugins/audio_mod.dll".to_string());
        config.include_debug_symbols = true;

        let plan = exporter.build_export_plan(&config).unwrap();

        assert_eq!(plan.target, TargetPlatform::Windows);
        assert_eq!(plan.target_triple, "x86_64-pc-windows-msvc");

        let binaries = plan.binaries();
        assert_eq!(binaries.len(), 1);
        assert_eq!(
            binaries[0].dest_relative_path,
            PathBuf::from("my-awesome-game.exe")
        );
        assert!(binaries[0].required);

        let dll_paths: Vec<_> = plan
            .dynamic_libraries()
            .into_iter()
            .map(|e| e.dest_relative_path.clone())
            .collect();
        assert!(dll_paths.contains(&PathBuf::from("vcruntime140.dll")));
        assert!(dll_paths.contains(&PathBuf::from("dxcompiler.dll")));
        assert!(dll_paths.contains(&PathBuf::from("plugins").join("audio_mod.dll")));

        assert!(
            plan.entries
                .iter()
                .any(|e| e.kind == ManifestEntryKind::DebugSymbols
                    && e.dest_relative_path == PathBuf::from("my-awesome-game.pdb"))
        );

        assert!(
            plan.pak_entries()
                .iter()
                .any(|e| e.dest_relative_path == PathBuf::from("assets.pak"))
        );
        assert!(
            plan.entries
                .iter()
                .any(|e| e.kind == ManifestEntryKind::Manifest
                    && e.dest_relative_path == PathBuf::from("pak_manifest.json"))
        );
        assert!(
            plan.entries
                .iter()
                .any(|e| e.kind == ManifestEntryKind::Manifest
                    && e.dest_relative_path == PathBuf::from("export_manifest.json"))
        );
    }

    #[test]
    fn linux_export_plan_includes_binary_shared_lib_and_pak() {
        let exporter = GameExporter::new().with_engine_bin_dir("/opt/cairn/bin");
        let mut config = sample_config(TargetPlatform::Linux);
        config.extra_assets.push("textures/ui.png".to_string());

        let plan = exporter.build_export_plan(&config).unwrap();

        assert_eq!(plan.target, TargetPlatform::Linux);
        assert_eq!(plan.target_triple, "x86_64-unknown-linux-gnu");

        let binaries = plan.binaries();
        assert_eq!(binaries.len(), 1);
        assert_eq!(
            binaries[0].dest_relative_path,
            PathBuf::from("my-awesome-game")
        );
        assert!(binaries[0].source_hint.contains("my-awesome-game"));
        assert!(binaries[0].source_hint.contains("cairn"));

        assert_eq!(plan.dynamic_libraries().len(), 1);
        assert_eq!(
            plan.dynamic_libraries()[0].dest_relative_path,
            PathBuf::from("lib").join("libvulkan.so.1")
        );

        let pak_paths: Vec<_> = plan
            .pak_entries()
            .into_iter()
            .map(|e| e.dest_relative_path.clone())
            .collect();
        assert!(pak_paths.contains(&PathBuf::from("assets.pak")));
        assert!(pak_paths.contains(&PathBuf::from("textures").join("ui.png")));
    }

    #[test]
    fn web_export_plan_includes_wasm_js_glue_and_index_html() {
        let exporter = GameExporter::new();
        let mut config = sample_config(TargetPlatform::Web);
        config.pak_assets = false;
        config.include_debug_symbols = true;

        let plan = exporter.build_export_plan(&config).unwrap();

        assert_eq!(plan.target, TargetPlatform::Web);
        assert_eq!(plan.target_triple, "wasm32-unknown-unknown");
        assert_eq!(TargetPlatform::Web.dynamic_library_extension(), None);

        let binaries = plan.binaries();
        assert_eq!(binaries.len(), 1);
        assert_eq!(
            binaries[0].dest_relative_path,
            PathBuf::from("pkg").join("my-awesome-game_bg.wasm")
        );

        let web_paths: Vec<_> = plan
            .web_assets()
            .into_iter()
            .map(|e| e.dest_relative_path.clone())
            .collect();
        assert!(web_paths.contains(&PathBuf::from("pkg").join("my-awesome-game.js")));
        assert!(web_paths.contains(&PathBuf::from("index.html")));

        assert!(
            plan.pak_entries()
                .iter()
                .any(|e| e.dest_relative_path == PathBuf::from("scenes").join("main.cairn"))
        );
        assert!(
            plan.entries
                .iter()
                .any(|e| e.kind == ManifestEntryKind::DebugSymbols
                    && e.dest_relative_path
                        == PathBuf::from("pkg").join("my-awesome-game_bg.wasm.map"))
        );
    }

    #[test]
    fn rejects_invalid_config_and_duplicate_destinations() {
        let exporter = GameExporter::new();

        let mut bad_name = sample_config(TargetPlatform::Linux);
        bad_name.project_name = "!!!".to_string();
        assert!(matches!(
            exporter.build_export_plan(&bad_name),
            Err(ExportError::InvalidProjectName(_))
        ));

        let mut empty_ver = sample_config(TargetPlatform::Linux);
        empty_ver.version = "   ".to_string();
        assert_eq!(
            exporter.build_export_plan(&empty_ver),
            Err(ExportError::EmptyVersion)
        );

        let mut bad_path = sample_config(TargetPlatform::Windows);
        bad_path.entry_scene = "../escape.cairn".to_string();
        assert!(matches!(
            exporter.build_export_plan(&bad_path),
            Err(ExportError::InvalidRelativePath {
                field: "entry_scene",
                ..
            })
        ));

        let mut dup = sample_config(TargetPlatform::Windows);
        dup.extra_assets.push("assets.pak".to_string());
        assert_eq!(
            exporter.build_export_plan(&dup),
            Err(ExportError::DuplicateDestination(PathBuf::from(
                "assets.pak"
            )))
        );
    }

    #[test]
    fn manifest_json_roundtrip() {
        let exporter = GameExporter::new();
        let plan = exporter
            .build_export_plan(&sample_config(TargetPlatform::Windows))
            .unwrap();

        let json = plan.to_manifest_json().unwrap();
        let decoded: ExportPlan = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, plan);
        assert!(decoded.total_entries() >= decoded.required_entries().len());
    }

    #[test]
    fn target_platform_helpers_are_consistent() {
        assert_eq!(TargetPlatform::all().len(), 3);
        assert_eq!(TargetPlatform::Windows.as_str(), "windows");
        assert_eq!(TargetPlatform::Linux.as_str(), "linux");
        assert_eq!(TargetPlatform::Web.as_str(), "web");
        assert_eq!(TargetPlatform::Windows.executable_extension(), ".exe");
        assert_eq!(TargetPlatform::Linux.executable_extension(), "");
        assert_eq!(TargetPlatform::Web.executable_extension(), ".wasm");
        assert_eq!(
            TargetPlatform::Windows.dynamic_library_extension(),
            Some(".dll")
        );
        assert_eq!(
            TargetPlatform::Linux.dynamic_library_extension(),
            Some(".so")
        );
        assert_eq!(TargetPlatform::Web.dynamic_library_extension(), None);
        assert_eq!(TargetPlatform::Windows.to_string(), "windows");
    }
}
