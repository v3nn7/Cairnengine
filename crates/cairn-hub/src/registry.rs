use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Metadata for a single locally installed Cairn editor build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledEditor {
    pub version: String,
    pub path: PathBuf,
    #[serde(default)]
    pub installed_at: Option<String>,
    #[serde(default)]
    pub channel: Option<String>,
}

impl InstalledEditor {
    pub fn new(version: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            version: version.into(),
            path: path.into(),
            installed_at: None,
            channel: None,
        }
    }
}

/// Persisted registry of installed Cairn editor versions with a default selection.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorRegistry {
    pub default_version: Option<String>,
    pub installs: Vec<InstalledEditor>,
}

impl EditorRegistry {
    /// Returns the default on-disk location for the hub editor registry JSON.
    pub fn default_path() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg)
                .join("cairn-engine")
                .join("editor_registry.json");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home)
                .join(".config")
                .join("cairn-engine")
                .join("editor_registry.json");
        }
        PathBuf::from(".cairn_editor_registry.json")
    }

    /// Loads an [`EditorRegistry`] from `path`.
    ///
    /// Returns an empty default registry when the file does not exist yet.
    /// Returns an error if the file exists but cannot be read or contains invalid JSON.
    pub fn load(path: &Path) -> Result<Self> {
        let raw = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("Failed to read editor registry: {}", path.display())
                });
            }
        };
        serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse editor registry JSON: {}", path.display()))
    }

    /// Atomically persists the registry to `path` using [`cairn_base::atomic_write`].
    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)
            .context("Failed to serialize editor registry to JSON")?;
        cairn_base::atomic_write(path, json.as_bytes())
    }

    /// Registers or replaces an installed editor entry.
    ///
    /// If no default version is currently set, the newly registered version becomes the default.
    pub fn register(&mut self, entry: InstalledEditor) -> Result<()> {
        validate_version(&entry.version)?;
        if let Some(existing) = self
            .installs
            .iter_mut()
            .find(|e| e.version == entry.version)
        {
            *existing = entry;
        } else {
            let version = entry.version.clone();
            self.installs.push(entry);
            if self.default_version.is_none() {
                self.default_version = Some(version);
            }
        }
        Ok(())
    }

    /// Removes the installed editor matching `version`.
    ///
    /// If the removed version was the default, the default falls back to the first remaining
    /// install, or `None` if the registry is now empty.
    pub fn unregister(&mut self, version: &str) -> bool {
        let before = self.installs.len();
        self.installs.retain(|e| e.version != version);
        let removed = self.installs.len() < before;
        if removed && self.default_version.as_deref() == Some(version) {
            self.default_version = self.installs.first().map(|e| e.version.clone());
        }
        removed
    }

    /// Selects an already-registered editor version as the default.
    pub fn set_default(&mut self, version: &str) -> Result<()> {
        if !self.installs.iter().any(|e| e.version == version) {
            bail!("Editor version '{version}' is not registered");
        }
        self.default_version = Some(version.to_string());
        Ok(())
    }

    /// Returns the currently selected default editor, if any.
    pub fn default_editor(&self) -> Option<&InstalledEditor> {
        let version = self.default_version.as_deref()?;
        self.get(version)
    }

    /// Looks up an installed editor by exact version string.
    pub fn get(&self, version: &str) -> Option<&InstalledEditor> {
        self.installs.iter().find(|e| e.version == version)
    }

    /// Returns all registered editor installs.
    pub fn list(&self) -> &[InstalledEditor] {
        &self.installs
    }

    pub fn len(&self) -> usize {
        self.installs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.installs.is_empty()
    }
}

/// Release metadata verified before downloading or registering an editor build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub version: String,
    pub published_at: String,
    pub download_url: String,
    pub sha256: String,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub release_notes: String,
}

/// Placeholder trait for verifying cryptographic signatures on a [`ReleaseManifest`].
pub trait SignatureVerifier {
    fn verify(&self, manifest: &ReleaseManifest) -> Result<()>;
}

/// No-op placeholder verifier that accepts any manifest without signature validation.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlaceholderSignatureVerifier;

impl SignatureVerifier for PlaceholderSignatureVerifier {
    fn verify(&self, _manifest: &ReleaseManifest) -> Result<()> {
        Ok(())
    }
}

/// Placeholder verifier that requires a non-empty `signature` field without validating crypto.
#[derive(Debug, Default, Clone, Copy)]
pub struct RequireSignaturePresenceVerifier;

impl SignatureVerifier for RequireSignaturePresenceVerifier {
    fn verify(&self, manifest: &ReleaseManifest) -> Result<()> {
        match manifest.signature.as_deref().map(str::trim) {
            Some(sig) if !sig.is_empty() => Ok(()),
            _ => bail!("Release manifest is missing a signature"),
        }
    }
}

/// Validates a semantic version string (`[v]MAJOR.MINOR.PATCH[-prerelease][+build]`).
pub fn validate_version(version: &str) -> Result<()> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        bail!("Version must not be empty");
    }
    let without_v = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let (core_and_pre, build) = match without_v.split_once('+') {
        Some((left, right)) => (left, Some(right)),
        None => (without_v, None),
    };
    let (core, pre) = match core_and_pre.split_once('-') {
        Some((left, right)) => (left, Some(right)),
        None => (core_and_pre, None),
    };

    let mut parts = core.split('.');
    let major = parts.next();
    let minor = parts.next();
    let patch = parts.next();
    if parts.next().is_some() {
        bail!("Invalid version '{version}': expected MAJOR.MINOR.PATCH");
    }

    for (label, part) in [("major", major), ("minor", minor), ("patch", patch)] {
        let Some(p) = part else {
            bail!("Invalid version '{version}': missing {label} component");
        };
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            bail!("Invalid version '{version}': {label} component '{p}' is not numeric");
        }
    }

    if let Some(pre_str) = pre
        && !is_valid_semver_suffix(pre_str)
    {
        bail!("Invalid version '{version}': invalid prerelease '{pre_str}'");
    }
    if let Some(build_str) = build
        && !is_valid_semver_suffix(build_str)
    {
        bail!("Invalid version '{version}': invalid build metadata '{build_str}'");
    }

    Ok(())
}

fn is_valid_semver_suffix(suffix: &str) -> bool {
    if suffix.is_empty() {
        return false;
    }
    suffix.split('.').all(|ident| {
        !ident.is_empty()
            && ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Returns `true` if `version` matches `[v]MAJOR.MINOR.PATCH[-prerelease][+build]`.
pub fn is_valid_version(version: &str) -> bool {
    validate_version(version).is_ok()
}

/// Validates that `digest` is a 64-character ASCII hexadecimal SHA-256 string.
pub fn validate_sha256_hex(digest: &str) -> Result<()> {
    let trimmed = digest.trim();
    if trimmed.len() != 64 {
        bail!(
            "Invalid SHA-256 digest length: expected 64 hex characters, got {}",
            trimmed.len()
        );
    }
    if !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("Invalid SHA-256 digest: contains non-hexadecimal characters");
    }
    Ok(())
}

/// Returns `true` if `digest` is a valid 64-character ASCII hexadecimal SHA-256 string.
pub fn is_valid_sha256_hex(digest: &str) -> bool {
    validate_sha256_hex(digest).is_ok()
}

/// Verifies required fields, version format, SHA-256 digest, and signature of a [`ReleaseManifest`].
pub fn verify_release_manifest(
    manifest: &ReleaseManifest,
    verifier: &dyn SignatureVerifier,
) -> Result<()> {
    validate_version(&manifest.version)?;

    if manifest.published_at.trim().is_empty() {
        bail!("Release manifest field 'published_at' must not be empty");
    }

    let url = manifest.download_url.trim();
    if url.is_empty() {
        bail!("Release manifest field 'download_url' must not be empty");
    }
    if !url.starts_with("https://") && !url.starts_with("http://") {
        bail!("Release manifest field 'download_url' must use http:// or https://");
    }

    validate_sha256_hex(&manifest.sha256)?;
    verifier.verify(manifest)?;

    Ok(())
}

/// Parses and verifies a [`ReleaseManifest`] from raw JSON text.
pub fn verify_release_manifest_json(
    json: &str,
    verifier: &dyn SignatureVerifier,
) -> Result<ReleaseManifest> {
    let manifest: ReleaseManifest =
        serde_json::from_str(json).context("Failed to parse release manifest JSON")?;
    verify_release_manifest(&manifest, verifier)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_test_dir(name: &str) -> PathBuf {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "cairn_hub_registry_test_{}_{}_{}",
            name,
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn valid_sha256() -> String {
        "a".repeat(64)
    }

    fn sample_manifest() -> ReleaseManifest {
        ReleaseManifest {
            version: "0.2.0".to_string(),
            published_at: "2026-12-18".to_string(),
            download_url: "https://example.com/cairn-0.2.0.tar.gz".to_string(),
            sha256: valid_sha256(),
            signature: Some("deadbeef".to_string()),
            release_notes: "Hub registry release.".to_string(),
        }
    }

    #[test]
    fn registry_save_load_roundtrip_and_no_temp_leftover() {
        let dir = temp_test_dir("roundtrip");
        let path = dir.join("nested").join("editor_registry.json");

        let mut reg = EditorRegistry::default();
        reg.register(InstalledEditor {
            version: "0.1.0".to_string(),
            path: PathBuf::from("/opt/cairn/0.1.0"),
            installed_at: Some("2026-12-01".to_string()),
            channel: Some("stable".to_string()),
        })
        .unwrap();
        reg.register(InstalledEditor::new("0.2.0", "/opt/cairn/0.2.0"))
            .unwrap();
        reg.set_default("0.2.0").unwrap();

        reg.save(&path).unwrap();

        let loaded = EditorRegistry::load(&path).unwrap();
        assert_eq!(loaded, reg);
        assert_eq!(loaded.default_version.as_deref(), Some("0.2.0"));
        assert_eq!(
            loaded.default_editor().map(|e| e.version.as_str()),
            Some("0.2.0")
        );

        // Overwrite atomically and verify no temp files remain.
        let mut updated = loaded;
        updated.set_default("0.1.0").unwrap();
        updated.save(&path).unwrap();

        let entries: Vec<_> = fs::read_dir(dir.join("nested"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["editor_registry.json"]);

        let reloaded = EditorRegistry::load(&path).unwrap();
        assert_eq!(reloaded.default_version.as_deref(), Some("0.1.0"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn registry_load_missing_file_returns_default() {
        let dir = temp_test_dir("missing");
        let path = dir.join("does_not_exist.json");
        let reg = EditorRegistry::load(&path).unwrap();
        assert!(reg.is_empty());
        assert_eq!(reg.default_version, None);
    }

    #[test]
    fn registry_load_corrupt_json_returns_error() {
        let dir = temp_test_dir("corrupt");
        let path = dir.join("editor_registry.json");
        cairn_base::atomic_write(&path, b"{ not valid json").unwrap();

        let err = EditorRegistry::load(&path).unwrap_err();
        assert!(err.to_string().contains("parse editor registry JSON"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn registry_register_replace_default_and_unregister() {
        let mut reg = EditorRegistry::default();
        assert!(reg.is_empty());

        reg.register(InstalledEditor::new("0.1.0", "/bin/v1"))
            .unwrap();
        assert_eq!(reg.default_version.as_deref(), Some("0.1.0"));
        assert_eq!(reg.len(), 1);

        // Registering a second version keeps the existing default.
        reg.register(InstalledEditor::new("0.2.0", "/bin/v2"))
            .unwrap();
        assert_eq!(reg.default_version.as_deref(), Some("0.1.0"));
        assert_eq!(reg.len(), 2);

        // Re-registering the same version updates it in place.
        reg.register(InstalledEditor::new("0.2.0", "/bin/v2-patched"))
            .unwrap();
        assert_eq!(reg.len(), 2);
        assert_eq!(
            reg.get("0.2.0").unwrap().path,
            PathBuf::from("/bin/v2-patched")
        );

        // Rejects invalid version.
        assert!(
            reg.register(InstalledEditor::new("bad", "/bin/bad"))
                .is_err()
        );

        // Cannot set default to unregistered version.
        assert!(reg.set_default("9.9.9").is_err());

        // Unregistering default falls back to remaining install.
        assert!(reg.unregister("0.1.0"));
        assert_eq!(reg.default_version.as_deref(), Some("0.2.0"));
        assert!(!reg.unregister("0.1.0"));

        // Unregistering last install clears default.
        assert!(reg.unregister("0.2.0"));
        assert!(reg.is_empty());
        assert_eq!(reg.default_version, None);
        assert_eq!(reg.default_editor(), None);
    }

    #[test]
    fn version_validation_cases() {
        for valid in [
            "0.1.0",
            "v1.2.3",
            "10.20.30-alpha.1",
            "1.0.0+build.42",
            "v2.0.0-rc.1+sha.abcdef",
        ] {
            assert!(is_valid_version(valid), "expected valid: {valid}");
        }

        for invalid in [
            "",
            "   ",
            "0.1",
            "1.2.3.4",
            "a.b.c",
            "1..3",
            "1.2.",
            "-1.0.0",
            "1.0.0-",
            "1.0.0+",
            "1.0.0-alpha..1",
            "1.0.0-bad_char",
        ] {
            assert!(!is_valid_version(invalid), "expected invalid: {invalid}");
        }
    }

    #[test]
    fn sha256_validation_cases() {
        assert!(is_valid_sha256_hex(&"0123456789abcdef".repeat(4)));
        assert!(is_valid_sha256_hex(&"0123456789ABCDEF".repeat(4)));
        assert!(!is_valid_sha256_hex(""));
        assert!(!is_valid_sha256_hex(&"a".repeat(63)));
        assert!(!is_valid_sha256_hex(&"a".repeat(65)));
        assert!(!is_valid_sha256_hex(&format!("{}g", "a".repeat(63))));
    }

    #[test]
    fn verify_release_manifest_accepts_valid_manifest() {
        let manifest = sample_manifest();
        verify_release_manifest(&manifest, &PlaceholderSignatureVerifier).unwrap();
        verify_release_manifest(&manifest, &RequireSignaturePresenceVerifier).unwrap();
    }

    #[test]
    fn verify_release_manifest_rejects_bad_fields() {
        let verifier = PlaceholderSignatureVerifier;

        let mut bad_version = sample_manifest();
        bad_version.version = "not-a-version".to_string();
        assert!(verify_release_manifest(&bad_version, &verifier).is_err());

        let mut empty_date = sample_manifest();
        empty_date.published_at = "   ".to_string();
        assert!(verify_release_manifest(&empty_date, &verifier).is_err());

        let mut empty_url = sample_manifest();
        empty_url.download_url = "".to_string();
        assert!(verify_release_manifest(&empty_url, &verifier).is_err());

        let mut bad_scheme = sample_manifest();
        bad_scheme.download_url = "ftp://example.com/cairn.tar.gz".to_string();
        assert!(verify_release_manifest(&bad_scheme, &verifier).is_err());

        let mut bad_sha = sample_manifest();
        bad_sha.sha256 = "1234".to_string();
        assert!(verify_release_manifest(&bad_sha, &verifier).is_err());
    }

    #[test]
    fn signature_verifier_trait_is_enforced() {
        struct RejectAllVerifier;
        impl SignatureVerifier for RejectAllVerifier {
            fn verify(&self, _manifest: &ReleaseManifest) -> Result<()> {
                bail!("signature rejected")
            }
        }

        let mut manifest = sample_manifest();
        manifest.signature = None;

        // Placeholder accepts missing signature; presence verifier rejects it.
        verify_release_manifest(&manifest, &PlaceholderSignatureVerifier).unwrap();
        assert!(verify_release_manifest(&manifest, &RequireSignaturePresenceVerifier).is_err());

        manifest.signature = Some("sig-bytes".to_string());
        verify_release_manifest(&manifest, &RequireSignaturePresenceVerifier).unwrap();

        let err = verify_release_manifest(&manifest, &RejectAllVerifier).unwrap_err();
        assert!(err.to_string().contains("signature rejected"));
    }

    #[test]
    fn verify_release_manifest_json_roundtrip() {
        let json = serde_json::to_string(&sample_manifest()).unwrap();
        let parsed =
            verify_release_manifest_json(&json, &RequireSignaturePresenceVerifier).unwrap();
        assert_eq!(parsed.version, "0.2.0");

        let invalid = r#"{"version":"0.2.0","published_at":"2026-12-18","download_url":"https://example.com/a.zip","sha256":"short"}"#;
        assert!(verify_release_manifest_json(invalid, &PlaceholderSignatureVerifier).is_err());
    }
}
