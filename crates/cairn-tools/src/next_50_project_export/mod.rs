//! Reproducible export of saved Cairn projects for the Hub's packed-asset plan.
//! No target-specific build, network access, or modification of source files.
pub mod build_profiles;
mod source;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use cairn_scene::scene::Scene;
use serde::{Deserialize, Serialize};

use crate::asset_db::AssetDatabase;
use crate::pak_builder::{AssetKind, DependencyGraph, PakBuilder, PakReader, PakTocEntry};
use crate::project::PROJECT_MANIFEST_FILENAME as PROJECT;

pub const PAK_FILENAME: &str = "assets.pak";
pub const MANIFEST_FILENAME: &str = "pak_manifest.json";
pub const MANIFEST_VERSION: u32 = 1;

/// Paths are relative to the directory containing project.cairn. Dynamic assets
/// that cannot be inferred from scene data can be supplied as additional roots.
#[derive(Default)]
pub struct ExportOptions<'a> {
    pub extra_roots: &'a [&'a str],
    pub database: Option<&'a AssetDatabase>,
}

/// Every asset, including the project descriptor, carries its direct edges.
/// The list is in pak order. The descriptor links to the entry and extra roots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyManifest {
    pub schema_version: u32,
    pub project_name: String,
    pub project_version: String,
    pub engine_version: String,
    pub entry_scene: String,
    pub pak_version: u32,
    pub archive_sha256: String,
    pub assets: Vec<PakTocEntry>,
}

/// Build a deterministic CAIRNPAK using the indexed pak_builder format.
/// Only files reachable from the saved project or extra roots are opened.
pub fn build_pak(project: &Path, options: ExportOptions<'_>) -> Result<Vec<u8>> {
    let root = if project.is_dir() {
        project
    } else {
        ensure!(
            project.file_name().is_some_and(|name| name == PROJECT),
            "expected {PROJECT} or its directory"
        );
        project
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    };
    let root = root.canonicalize().context("resolve project root")?;
    let descriptor = source::read(&root, PROJECT)?;
    let (project, normalized) = source::project(&descriptor).context(PROJECT)?;
    let entry = project.entry_scene;
    let mut roots = BTreeSet::from([entry.clone()]);
    let settings = crate::project_settings::FILENAME;
    if root.join(settings).try_exists()? {
        roots.insert(settings.to_owned());
    }
    for raw in options.extra_roots {
        roots.insert(source::relative(raw)?);
    }
    let mut export = Collector {
        database: options.database,
        ..Default::default()
    };
    export.stage(
        PROJECT,
        descriptor,
        source::Asset {
            kind: AssetKind::Config,
            dependencies: roots,
            normalized,
        },
    )?;
    while let Some((path, parent)) = export.pending.pop_first() {
        let bytes = source::read(&root, &path).with_context(|| format!("{parent} needs {path}"))?;
        let asset =
            source::inspect(&path, &entry, &bytes).with_context(|| format!("inspect {path}"))?;
        export.stage(&path, bytes, asset)?;
    }
    check_names(export.staged.iter().map(String::as_str))?;
    Ok(export.builder.build_bytes()?)
}

#[derive(Default)]
struct Collector<'a> {
    database: Option<&'a AssetDatabase>,
    builder: PakBuilder,
    staged: BTreeSet<String>,
    /// Discovered path -> first referring asset, for I/O diagnostics.
    pending: BTreeMap<String, String>,
}

impl Collector<'_> {
    fn stage(&mut self, path: &str, bytes: Vec<u8>, mut asset: source::Asset) -> Result<()> {
        if let Some(db) = self.database
            && let Some(record) = db.get_by_path(path)
        {
            for &guid in &record.dependencies {
                let target = db
                    .path_for_guid(guid)
                    .with_context(|| format!("{path} references missing asset {guid}"))?;
                asset.dependencies.insert(source::relative(target)?);
            }
        }
        self.staged.insert(path.to_owned());
        for dep in &asset.dependencies {
            if !self.staged.contains(dep) {
                self.pending
                    .entry(dep.clone())
                    .or_insert_with(|| path.to_owned());
            }
        }
        self.builder.add_asset(
            path,
            asset.kind,
            asset.normalized.unwrap_or(bytes),
            asset.dependencies.into_iter().collect(),
        )?;
        Ok(())
    }
}

/// Create a fresh export directory. Resolve dependencies before writing any
/// output and write the manifest last, so partial output cannot be opened.
pub fn export_project(
    project: &Path,
    output: &Path,
    options: ExportOptions<'_>,
) -> Result<ProjectPackage> {
    let bytes = build_pak(project, options)?;
    create_directory(output)?;
    fs::File::create_new(output.join(PAK_FILENAME))?.write_all(&bytes)?;
    let package = ProjectPackage::from_pak(bytes)?;
    fs::File::create_new(output.join(MANIFEST_FILENAME))?
        .write_all(&serde_json::to_vec_pretty(&package.manifest)?)?;
    Ok(package)
}

fn create_directory(path: &Path) -> Result<()> {
    fs::create_dir(path).with_context(|| format!("create a new directory at {}", path.display()))
}

fn check_names<'a>(paths: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut folded = BTreeSet::new();
    for path in paths {
        ensure!(
            source::relative(path)? == path,
            "noncanonical archive path {path:?}"
        );
        ensure!(
            folded.insert(path.to_lowercase()),
            "case collision at {path:?}"
        );
    }
    for path in &folded {
        for (slash, _) in path.match_indices('/') {
            ensure!(
                !folded.contains(&path[..slash]),
                "file used as a directory at {path:?}"
            );
        }
    }
    Ok(())
}

/// A checked in-memory archive. The sidecar is derived from the actual TOC,
/// never used to decide what paths to open or extract.
#[derive(Debug)]
pub struct ProjectPackage {
    manifest: DependencyManifest,
    archive: PakReader,
}

impl ProjectPackage {
    /// Check the sidecar against the complete archive, including its header.
    pub fn open(directory: &Path) -> Result<Self> {
        let directory = directory.canonicalize()?;
        let manifest: DependencyManifest =
            serde_json::from_slice(&source::read(&directory, MANIFEST_FILENAME)?)
                .context(MANIFEST_FILENAME)?;
        let package = Self::from_pak(source::read(&directory, PAK_FILENAME)?)?;
        ensure!(
            manifest == package.manifest,
            "{MANIFEST_FILENAME} does not match {PAK_FILENAME}"
        );
        Ok(package)
    }

    /// Inspect an indexed pak in memory. A checksum detects accidental changes,
    /// it does not authenticate the author of a package.
    pub fn from_pak(bytes: Vec<u8>) -> Result<Self> {
        let mut digest = String::with_capacity(64);
        for byte in crate::sha256(&bytes) {
            write!(digest, "{byte:02x}")?;
        }
        let archive = PakReader::from_bytes(bytes)?;
        let entries = &archive.toc().entries;
        check_names(entries.iter().map(|item| item.path.as_str()))?;
        let (project, normalized) = source::project(archive.read_entry_verified(PROJECT)?)?;
        ensure!(normalized.is_none(), "noncanonical entry scene");

        let mut graph = DependencyGraph::new();
        for item in entries {
            let path = &item.path;
            let bytes = archive.read_entry_verified(path)?;
            let (kind, required) = if path == PROJECT {
                (
                    AssetKind::Config,
                    BTreeSet::from([project.entry_scene.clone()]),
                )
            } else {
                let asset = source::inspect(path, &project.entry_scene, bytes)
                    .with_context(|| format!("inspect {path}"))?;
                ensure!(
                    asset.normalized.is_none(),
                    "noncanonical reference in {path}"
                );
                (asset.kind, asset.dependencies)
            };
            ensure!(kind == item.kind, "unexpected kind for {path}");
            let deps: Vec<_> = item.dependencies.iter().map(String::as_str).collect();
            graph.register_path(path, &deps)?;
            ensure!(
                graph
                    .get(path)
                    .is_some_and(|node| node.dependencies == item.dependencies),
                "noncanonical dependency list for {path}"
            );
            for dep in required {
                ensure!(
                    item.dependencies.binary_search(&dep).is_ok(),
                    "{path} lacks dependency {dep}"
                );
            }
        }
        ensure!(
            graph.strict_closure(&[PROJECT])?.len() == entries.len(),
            "unreachable assets in archive"
        );
        let manifest = DependencyManifest {
            schema_version: MANIFEST_VERSION,
            project_name: project.name,
            project_version: project.version,
            engine_version: project.engine_version,
            entry_scene: project.entry_scene,
            pak_version: archive.header().version,
            archive_sha256: digest,
            assets: entries.clone(),
        };
        Ok(Self { manifest, archive })
    }

    pub fn manifest(&self) -> &DependencyManifest {
        &self.manifest
    }

    pub fn archive(&self) -> &PakReader {
        &self.archive
    }

    pub fn entry_scene(&self) -> Result<Scene> {
        use cairn_scene::next_38_save_migrations::{self as f, ReadPolicy};
        Ok(f::decode(
            self.archive
                .read_entry_verified(&self.manifest.entry_scene)?,
            ReadPolicy::AllowLegacy,
        )?
        .scene)
    }

    /// Bridge for the existing filesystem renderer and cairn-app --project.
    /// The destination must be a new directory in a caller-controlled location.
    pub fn materialize_new(&self, directory: &Path) -> Result<PathBuf> {
        create_directory(directory)?;
        self.archive.extract_to_dir(directory, true)?;
        Ok(directory.join(PROJECT))
    }
}
