//! Project-relative paths and dependency discovery for saved Cairn documents.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use cairn_scene::next_38_save_migrations::{self as scene_format, ReadPolicy, Source};
use serde::Deserialize;
use serde_json::Value;

use crate::pak_builder::{AssetKind, normalize_asset_path};
use crate::project::{PROJECT_MANIFEST_FILENAME, ProjectManifest};

/// The generic pak normalizer accepts leading slashes. Here paths are also
/// filesystem names on the target machine, including Windows players.
pub(super) fn relative(raw: &str) -> Result<String> {
    ensure!(
        raw == raw.trim()
            && !raw.starts_with(['/', '\\'])
            && !raw.contains([':', '<', '>', '"', '|', '?', '*'])
            && !raw.chars().any(char::is_control),
        "invalid project path {raw:?}"
    );
    let path = normalize_asset_path(raw)?;
    for segment in path.split('/') {
        let stem = segment
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let device = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        ensure!(
            !device && !segment.ends_with(['.', ' ']),
            "invalid project path {raw:?}"
        );
    }
    Ok(path)
}

pub(super) fn read(root: &Path, path: &str) -> Result<Vec<u8>> {
    let file = root
        .join(path)
        .canonicalize()
        .with_context(|| format!("resolve {path:?}"))?;
    ensure!(
        file.starts_with(root) && file.is_file(),
        "expected a regular file within the project: {path:?}"
    );
    fs::read(file).with_context(|| format!("read {path:?}"))
}

/// Preserve unknown fields, and even the original bytes when no paths change.
pub(super) fn project(bytes: &[u8]) -> Result<(ProjectManifest, Option<Vec<u8>>)> {
    let mut project: ProjectManifest = serde_json::from_slice(bytes)?;
    let entry = relative(&project.entry_scene)?;
    ensure!(
        !entry.eq_ignore_ascii_case(PROJECT_MANIFEST_FILENAME),
        "project cannot be its own entry scene"
    );
    let mut normalized = None;
    if entry != project.entry_scene {
        let mut doc: Value = serde_json::from_slice(bytes)?;
        doc["entry_scene"] = Value::String(entry.clone());
        normalized = Some(serde_json::to_vec(&doc)?);
        project.entry_scene = entry;
    }
    Ok((project, normalized))
}

pub(super) struct Asset {
    pub kind: AssetKind,
    pub dependencies: BTreeSet<String>,
    pub normalized: Option<Vec<u8>>,
}

pub(super) fn inspect(path: &str, entry: &str, bytes: &[u8]) -> Result<Asset> {
    let mut asset = Asset {
        kind: AssetKind::from_path(path),
        dependencies: BTreeSet::new(),
        normalized: None,
    };
    if path == crate::project_settings::FILENAME {
        crate::project_settings::ProjectSettings::from_bytes(bytes)?;
        asset.kind = AssetKind::Config;
        return Ok(asset);
    }
    let lower = path.to_ascii_lowercase();
    if path == entry || lower.ends_with(".cairn") || lower.ends_with(".cairn_scene.json") {
        asset.kind = AssetKind::Scene;
        scene_dependencies(bytes, &mut asset)?;
    } else if lower.ends_with(".rs") || lower.ends_with(".cs.dll") {
        asset.kind = AssetKind::Script;
    } else if lower.ends_with(".gltf") {
        gltf_dependencies(path, bytes, &mut asset.dependencies)?;
    } else if lower.ends_with(".glb") {
        let report = crate::glb::check(bytes);
        ensure!(
            report.errors.is_empty(),
            "GLB preflight: {}",
            report.errors.join(", ")
        );
    }
    Ok(asset)
}

fn scene_dependencies(bytes: &[u8], asset: &mut Asset) -> Result<()> {
    // Match Scene::load on this one snapshot. Only parse an editable document
    // when a reference actually needs rewriting for the target filesystem.
    let loaded = scene_format::decode(bytes, ReadPolicy::AllowLegacy)
        .context("verify and migrate source scene")?;
    let mut edits = Vec::new();
    for (index, entity) in loaded.scene.entities.iter().enumerate() {
        if let Some(name) = entity
            .script
            .as_ref()
            .filter(|s| s.enabled)
            .and_then(|s| s.name.strip_prefix("cs:"))
        {
            ensure!(
                !name.is_empty()
                    && name.len() <= 96
                    && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "invalid C# component name {name:?}"
            );
            asset
                .dependencies
                .insert(format!("scripts/out/{name}.cs.dll"));
        }
        let clip = entity
            .audio_source
            .as_ref()
            .map(|source| source.clip.as_str());
        for (field, value) in [
            ("/mesh_path", entity.mesh_path.as_deref()),
            ("/audio_source/clip", clip),
        ] {
            let Some(raw) = value.filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let canonical = relative(raw).with_context(|| format!("entity {index}{field}"))?;
            if canonical != raw {
                edits.push((index, field, canonical.clone()));
            }
            asset.dependencies.insert(canonical);
        }
    }
    if !edits.is_empty() {
        let mut doc: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))?;
        for (index, field, canonical) in edits {
            let slot = doc["entities"][index]
                .pointer_mut(field)
                .context("missing scene reference")?;
            *slot = Value::String(canonical);
        }
        let normalized = match loaded.source {
            Source::VerifiedV1 => scene_format::reencode_verified_document(doc)?,
            Source::Legacy { .. } => serde_json::to_vec(&doc)?,
        };
        scene_format::decode(&normalized, ReadPolicy::AllowLegacy)?;
        asset.normalized = Some(normalized);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Resources {
    #[serde(default)]
    buffers: Vec<Resource>,
    #[serde(default)]
    images: Vec<Resource>,
}

#[derive(Deserialize)]
struct Resource {
    uri: Option<String>,
}

fn gltf_dependencies(path: &str, bytes: &[u8], deps: &mut BTreeSet<String>) -> Result<()> {
    let gltf: Resources = serde_json::from_slice(bytes)?;
    let folder = path.rsplit_once('/').map_or(".", |(dir, _)| dir);
    for resource in gltf.buffers.into_iter().chain(gltf.images) {
        let Some(uri) = resource.uri else { continue };
        if uri.starts_with("data:") {
            continue;
        }
        ensure!(!uri.contains(['?', '#']), "expected a local glTF URI");
        let decoded = decode_uri(&uri)?;
        ensure!(
            !decoded.is_empty() && !decoded.starts_with('/') && !decoded.contains('\\'),
            "expected a relative glTF URI: {uri:?}"
        );
        // Resolve against the document, not the root. Both literal and encoded
        // '..' may select a sibling folder but must stay in the project.
        deps.insert(relative(&format!("{folder}/{decoded}"))?);
    }
    Ok(())
}

fn decode_uri(uri: &str) -> Result<String> {
    let mut decoded = Vec::with_capacity(uri.len());
    let mut bytes = uri.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut digit = || {
                bytes
                    .next()
                    .and_then(|b| char::from(b).to_digit(16))
                    .context("invalid percent escape in glTF URI")
            };
            decoded.push((digit()? * 16 + digit()?) as u8);
        } else {
            decoded.push(byte);
        }
    }
    Ok(String::from_utf8(decoded)?)
}
