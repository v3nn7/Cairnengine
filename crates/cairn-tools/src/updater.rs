use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::process::Command;

/// Stable URL used by installed Hubs. Pages mirrors the verified R2 file verbatim.
pub const DEFAULT_UPDATE_MANIFEST_URL: &str = "https://v3nn7.github.io/Cairnengine/latest.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub latest_version: String,
    pub release_notes: String,
    pub published_at: String,
    pub linux_x86_64_url: String,
    pub windows_x86_64_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate {
        current: String,
    },
    UpdateAvailable {
        current: String,
        latest: String,
        notes: String,
        download_url: String,
    },
}

fn parse_semver_tuple(v: &str) -> (u64, u64, u64) {
    let trimmed = v.trim().trim_start_matches('v');
    let mut parts = trimmed.split('.');
    let major = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|s| s.split('-').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (major, minor, patch)
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    parse_semver_tuple(latest) > parse_semver_tuple(current)
}

pub fn platform_download_url(manifest: &UpdateManifest) -> &str {
    if cfg!(windows) {
        &manifest.windows_x86_64_url
    } else {
        &manifest.linux_x86_64_url
    }
}

pub fn evaluate_manifest_json(current_version: &str, json: &str) -> Result<UpdateStatus> {
    let manifest: UpdateManifest =
        serde_json::from_str(json).context("Failed to parse update manifest JSON")?;
    let version = manifest
        .latest_version
        .strip_prefix('v')
        .unwrap_or(&manifest.latest_version);
    let (major, minor, patch) = parse_semver_tuple(version);
    anyhow::ensure!(
        version == format!("{major}.{minor}.{patch}"),
        "Expected a stable release version in the update manifest"
    );
    if is_newer_version(current_version, &manifest.latest_version) {
        Ok(UpdateStatus::UpdateAvailable {
            current: current_version.to_string(),
            latest: manifest.latest_version.clone(),
            notes: manifest.release_notes.clone(),
            download_url: platform_download_url(&manifest).to_string(),
        })
    } else {
        Ok(UpdateStatus::UpToDate {
            current: current_version.to_string(),
        })
    }
}

/// Fetches the update manifest JSON using the OS `curl` binary and compares against `current_version`.
pub fn check_for_updates(current_version: &str, manifest_url: &str) -> Result<UpdateStatus> {
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "6", manifest_url])
        .output()
        .context("Failed to invoke curl for update check")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("Update check HTTP error: {}", stderr.trim());
    }

    let body = String::from_utf8(output.stdout).context("Invalid UTF-8 in update manifest")?;
    evaluate_manifest_json(current_version, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_detects_newer_versions() {
        assert!(is_newer_version("0.1.0", "0.2.0"));
        assert!(is_newer_version("0.1.0", "v0.1.1"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
        assert!(!is_newer_version("0.1.0", "0.1.0"));
    }

    #[test]
    fn legacy_manifest_remains_readable() {
        let json = include_str!("../../../docs/latest.json");
        assert!(matches!(
            evaluate_manifest_json("0.1.0", json).unwrap(),
            UpdateStatus::UpToDate { .. }
        ));
    }

    #[test]
    fn stable_manifest_selects_platform_and_rejects_nightly() {
        let json = r#"{
            "latest_version": "2.3.4", "release_notes": "Stable",
            "published_at": "2025-01-01",
            "windows_x86_64_url": "https://cdn.example/v2.3.4/cairn-windows-x86_64.zip",
            "linux_x86_64_url": "https://cdn.example/v2.3.4/cairn-linux-x86_64.tar.gz",
            "windows_installer_url": "https://cdn.example/v2.3.4/CairnEngine-Setup-2.3.4.exe"
        }"#;
        let UpdateStatus::UpdateAvailable { download_url, .. } =
            evaluate_manifest_json("2.3.3", json).unwrap()
        else {
            panic!("expected an available update")
        };
        let expected = if cfg!(windows) {
            "cairn-windows-x86_64.zip"
        } else {
            "cairn-linux-x86_64.tar.gz"
        };
        assert_eq!(
            download_url,
            format!("https://cdn.example/v2.3.4/{expected}")
        );
        for invalid in ["nightly", "2.3.4-rc.1", "2.3", "2.3.4.5"] {
            assert!(evaluate_manifest_json("2.3.3", &json.replace("2.3.4", invalid)).is_err());
        }
    }

    #[test]
    fn evaluate_manifest_reports_update_when_newer() {
        let json = r#"{
            "latest_version": "0.2.0",
            "release_notes": "Added 3D gizmos and lighting presets.",
            "published_at": "2026-12-18",
            "linux_x86_64_url": "https://example.com/cairn-linux.tar.gz",
            "windows_x86_64_url": "https://example.com/cairn-win.zip"
        }"#;
        let status = evaluate_manifest_json("0.1.0", json).unwrap();
        match status {
            UpdateStatus::UpdateAvailable { latest, notes, .. } => {
                assert_eq!(latest, "0.2.0");
                assert!(notes.contains("gizmos"));
            }
            other => panic!("Expected UpdateAvailable, got {other:?}"),
        }
    }
}
