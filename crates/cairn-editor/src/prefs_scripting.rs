//! Unity-style Scripting & Build/Export preferences for the Cairn editor.
//!
//! Covers Rust `cdylib` script compilation flags, file-watcher hot-reload
//! cadence, and `.cepak` / `.carin` encrypted bundle export settings.

use serde::{Deserialize, Serialize};

/// Minimum allowed hot-reload polling interval in milliseconds (prevents busy-spinning).
pub const MIN_HOT_RELOAD_POLL_MS: u32 = 50;
/// Maximum allowed hot-reload polling interval in milliseconds.
pub const MAX_HOT_RELOAD_POLL_MS: u32 = 60_000;
/// Default Rust edition passed to `rustc --edition=...`.
pub const DEFAULT_RUST_EDITION: &str = "2024";
/// Supported Rust language editions for script compilation.
pub const VALID_RUST_EDITIONS: &[&str] = &["2015", "2018", "2021", "2024"];
/// Default relative output directory for exported game bundles.
pub const DEFAULT_EXPORT_DIR: &str = "export";
/// Default cipher suite label matching `cairn-crypto` cascaded AEAD containers.
pub const DEFAULT_CIPHER_SUITE_LABEL: &str = "XChaCha20-Poly1305 + Miasma1024";

/// Optimization profile passed to `rustc` when compiling dynamic Rust scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScriptOptLevel {
    #[default]
    Debug,
    Release,
}

impl ScriptOptLevel {
    /// Returns the `rustc` CLI optimization flag corresponding to this profile.
    pub fn rustc_opt_flag(&self) -> &'static str {
        match self {
            Self::Debug => "-Copt-level=0",
            Self::Release => "-O",
        }
    }

    /// Returns a human-readable display label for UI selectors.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Debug => "Debug",
            Self::Release => "Release",
        }
    }
}

/// Serializable Scripting & Build/Export preferences.
///
/// Annotated with `#[serde(default)]` so partial or legacy preference files
/// fall back to [`Default`] for any missing fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ScriptingPrefs {
    /// Rust edition passed to `rustc` (for example `"2024"`).
    pub rust_edition: String,
    /// Optimization profile used when building `cdylib` scripts.
    pub opt_level: ScriptOptLevel,
    /// Automatically recompile active scripts when saved in the editor.
    pub auto_build_on_save: bool,
    /// Watch compiled script outputs and hot-reload updated libraries.
    pub hot_reload_enabled: bool,
    /// Polling interval in milliseconds for script hot-reload checks.
    pub hot_reload_poll_ms: u32,
    /// Run script compilation asynchronously on the background job system.
    pub async_compile: bool,
    /// Default project-relative directory for exported `.cepak`/`.carin` builds.
    pub default_export_dir: String,
    /// Encrypt exported archives using the configured cipher suite.
    pub encrypt_exports: bool,
    /// Emit the `.cepak` asset archive during game export.
    pub generate_cepak: bool,
    /// Emit the `.carin` project/script bundle during game export.
    pub generate_carin: bool,
    /// Display label describing the active archive encryption cipher suite.
    pub cipher_suite_label: String,
}

impl Default for ScriptingPrefs {
    fn default() -> Self {
        Self {
            rust_edition: DEFAULT_RUST_EDITION.to_owned(),
            opt_level: ScriptOptLevel::Debug,
            auto_build_on_save: true,
            hot_reload_enabled: true,
            hot_reload_poll_ms: 250,
            async_compile: true,
            default_export_dir: DEFAULT_EXPORT_DIR.to_owned(),
            encrypt_exports: true,
            generate_cepak: true,
            generate_carin: true,
            cipher_suite_label: DEFAULT_CIPHER_SUITE_LABEL.to_owned(),
        }
    }
}

impl ScriptingPrefs {
    /// Returns the `rustc` optimization flag for the configured [`ScriptOptLevel`].
    pub fn rustc_opt_flag(&self) -> &'static str {
        self.opt_level.rustc_opt_flag()
    }

    /// Clamps numeric fields into safe bounds and repairs invalid or empty strings.
    pub fn validate(&mut self) {
        let edition = self.rust_edition.trim();
        if VALID_RUST_EDITIONS.contains(&edition) {
            if edition.len() != self.rust_edition.len() {
                self.rust_edition = edition.to_owned();
            }
        } else {
            self.rust_edition = DEFAULT_RUST_EDITION.to_owned();
        }

        self.hot_reload_poll_ms = self
            .hot_reload_poll_ms
            .clamp(MIN_HOT_RELOAD_POLL_MS, MAX_HOT_RELOAD_POLL_MS);

        let export_dir = self.default_export_dir.trim();
        if export_dir.is_empty() {
            self.default_export_dir = DEFAULT_EXPORT_DIR.to_owned();
        } else if export_dir.len() != self.default_export_dir.len() {
            self.default_export_dir = export_dir.to_owned();
        }

        let cipher = self.cipher_suite_label.trim();
        if cipher.is_empty() {
            self.cipher_suite_label = DEFAULT_CIPHER_SUITE_LABEL.to_owned();
        } else if cipher.len() != self.cipher_suite_label.len() {
            self.cipher_suite_label = cipher.to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_match_cairn_conventions() {
        let prefs = ScriptingPrefs::default();
        assert_eq!(prefs.rust_edition, "2024");
        assert_eq!(prefs.opt_level, ScriptOptLevel::Debug);
        assert!(prefs.auto_build_on_save);
        assert!(prefs.hot_reload_enabled);
        assert_eq!(prefs.hot_reload_poll_ms, 250);
        assert!(prefs.async_compile);
        assert_eq!(prefs.default_export_dir, "export");
        assert!(prefs.encrypt_exports);
        assert!(prefs.generate_cepak);
        assert!(prefs.generate_carin);
        assert_eq!(prefs.cipher_suite_label, DEFAULT_CIPHER_SUITE_LABEL);
    }

    #[test]
    fn rustc_opt_flag_maps_both_variants() {
        let mut prefs = ScriptingPrefs::default();
        assert_eq!(prefs.rustc_opt_flag(), "-Copt-level=0");

        prefs.opt_level = ScriptOptLevel::Release;
        assert_eq!(prefs.rustc_opt_flag(), "-O");
    }

    #[test]
    fn validate_repairs_invalid_fields_and_clamps_poll_interval() {
        let mut prefs = ScriptingPrefs {
            rust_edition: "2099".to_owned(),
            hot_reload_poll_ms: 0,
            default_export_dir: "   ".to_owned(),
            cipher_suite_label: "".to_owned(),
            ..Default::default()
        };

        prefs.validate();

        assert_eq!(prefs.rust_edition, DEFAULT_RUST_EDITION);
        assert_eq!(prefs.hot_reload_poll_ms, MIN_HOT_RELOAD_POLL_MS);
        assert_eq!(prefs.default_export_dir, DEFAULT_EXPORT_DIR);
        assert_eq!(prefs.cipher_suite_label, DEFAULT_CIPHER_SUITE_LABEL);

        prefs.rust_edition = " 2021 ".to_owned();
        prefs.hot_reload_poll_ms = 999_999;
        prefs.default_export_dir = " build/out ".to_owned();
        prefs.cipher_suite_label = " Custom-AEAD ".to_owned();
        prefs.validate();

        assert_eq!(prefs.rust_edition, "2021");
        assert_eq!(prefs.hot_reload_poll_ms, MAX_HOT_RELOAD_POLL_MS);
        assert_eq!(prefs.default_export_dir, "build/out");
        assert_eq!(prefs.cipher_suite_label, "Custom-AEAD");
    }

    #[test]
    fn serde_default_populates_missing_fields() {
        let deserialized: ScriptingPrefs =
            serde_json::from_str("{}").expect("empty JSON object should use defaults");
        assert_eq!(deserialized, ScriptingPrefs::default());

        let partial: ScriptingPrefs = serde_json::from_str(
            r#"{"opt_level":"Release","hot_reload_poll_ms":500,"encrypt_exports":false}"#,
        )
        .expect("partial JSON should preserve provided fields and default others");
        assert_eq!(partial.opt_level, ScriptOptLevel::Release);
        assert_eq!(partial.hot_reload_poll_ms, 500);
        assert!(!partial.encrypt_exports);
        assert_eq!(partial.rust_edition, "2024");
        assert!(partial.generate_cepak);
    }

    #[test]
    fn serde_round_trip_preserves_all_fields() {
        let original = ScriptingPrefs {
            rust_edition: "2021".to_owned(),
            opt_level: ScriptOptLevel::Release,
            auto_build_on_save: false,
            hot_reload_enabled: false,
            hot_reload_poll_ms: 1_000,
            async_compile: false,
            default_export_dir: "dist".to_owned(),
            encrypt_exports: false,
            generate_cepak: true,
            generate_carin: false,
            cipher_suite_label: "Custom".to_owned(),
        };

        let json = serde_json::to_string(&original).expect("serialize ScriptingPrefs");
        let restored: ScriptingPrefs =
            serde_json::from_str(&json).expect("deserialize ScriptingPrefs");
        assert_eq!(restored, original);
    }
}
