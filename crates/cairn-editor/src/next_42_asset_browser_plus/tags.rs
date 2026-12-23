//! Project-local annotations. Never modify source assets or project.cairn.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use super::valid_path;

const SIDECAR: &str = ".cairn-asset-tags.json";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
pub(super) const EDIT_BYTES: usize = 2048;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileTags {
    version: u32,
    assets: BTreeMap<String, Vec<String>>,
}

fn normalize(tags: &[&str]) -> Result<Vec<String>> {
    let mut clean = Vec::new();
    for tag in tags {
        let tag = tag.trim().trim_start_matches('#').trim().to_lowercase();
        if tag.is_empty() {
            continue;
        }
        ensure!(
            tag.chars().count() <= 64
                && !tag.contains([',', '"', '\\'])
                && !tag.chars().any(char::is_control),
            "Use up to 64 characters per tag, without quotes, commas or backslashes."
        );
        clean.push(tag);
    }
    clean.sort_unstable();
    clean.dedup();
    ensure!(
        clean.len() <= 32 && clean.join(", ").len() < EDIT_BYTES,
        "Too many tags."
    );
    Ok(clean)
}

fn read(path: &Path) -> Result<FileTags> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            return Ok(FileTags {
                version: 1,
                assets: BTreeMap::new(),
            });
        }
        Err(e) => return Err(e.into()),
        Ok(meta) => {
            ensure!(meta.is_file(), "Tag file must be a regular file.");
            ensure!(meta.len() <= MAX_BYTES, "Tag file exceeds 4 MiB.");
        }
    }
    let mut data = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= MAX_BYTES, "Tag file exceeds 4 MiB.");
    let mut file: FileTags = serde_json::from_slice(&data).context("Malformed tag file")?;
    ensure!(file.version == 1, "Unsupported tag file version.");
    for (name, tags) in &mut file.assets {
        ensure!(valid_path(name), "Invalid asset path in tag file.");
        *tags = normalize(&tags.iter().map(String::as_str).collect::<Vec<_>>())?;
    }
    Ok(file)
}

pub(super) struct Store {
    path: PathBuf,
    data: FileTags,
}

impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join(SIDECAR);
        let data = read(&path)?;
        Ok(Self { path, data })
    }

    pub fn get(&self, path: &str) -> &[String] {
        self.data.assets.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn replace(&mut self, path: &str, draft: &str) -> Result<()> {
        ensure!(valid_path(path), "Expected a project-relative asset path.");
        let tags = normalize(&draft.split(',').collect::<Vec<_>>())?;

        // Preserve unrelated edits made since this project was opened. On a conflict,
        // leave both the draft and the on-disk file intact until an explicit reload.
        let mut updated = read(&self.path)?;
        ensure!(
            updated.assets.get(path) == self.data.assets.get(path),
            "Tags changed on disk. Reload before editing this asset."
        );
        if tags.is_empty() {
            updated.assets.remove(path);
        } else {
            updated.assets.insert(path.to_owned(), tags);
        }
        let json = serde_json::to_vec_pretty(&updated)?;
        ensure!(json.len() as u64 <= MAX_BYTES, "Tag file exceeds 4 MiB.");
        cairn_base::atomic_write(&self.path, &json)?;
        self.data = updated;
        Ok(())
    }
}
