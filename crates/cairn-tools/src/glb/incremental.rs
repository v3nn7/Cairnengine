//! Incremental, content-addressed cooking for Cairn's portable glTF/GLB importer.
//! Only index.json is live; stale objects are retained for existing readers.
//! Source directories are read-only. The cache must be a dedicated sibling
//! (or separate) directory, not an ancestor or descendant of the source tree.
use super::{digest, pack::pack_observed};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};

const FORMAT: u32 = 1;
/// Bump whenever packing, material validation or output semantics change.
const IMPORTER: u32 = 1;
const LIMIT: u64 = 512 * 1024 * 1024;
const INDEX: &str = "index.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// Source and external inputs, relative to the source root, their exact bytes hashed.
    inputs: BTreeMap<String, String>,
    /// objects/<sha256>.glb is a self-contained, validated GLB.
    sha256: String,
    warnings: Vec<String>,
}
#[derive(Serialize, Deserialize)]
struct Index {
    format: u32,
    importer: u32,
    assets: BTreeMap<String, Entry>,
}
impl Default for Index {
    fn default() -> Self {
        Self {
            format: FORMAT,
            importer: IMPORTER,
            assets: BTreeMap::new(),
        }
    }
}
#[derive(Default, Serialize)]
pub struct SyncReport {
    pub committed: bool,
    pub imported: Vec<String>,
    pub unchanged: Vec<String>,
    /// Present in the old index, absent in the proposed generation. Never deletes sources.
    pub removed: Vec<String>,
    pub errors: BTreeMap<String, String>,
    pub warnings: BTreeMap<String, Vec<String>>,
}
fn clean(p: &Path) -> bool {
    !p.as_os_str().is_empty()
        && p.components().all(|c| matches!(c, Component::Normal(_)))
        && p.to_str()
            .is_some_and(|s| !s.contains([':', '\0']) && !s.contains('\\'))
}
fn key(root: &Path, path: &Path) -> Result<String> {
    let path = path.strip_prefix(root)?;
    let names: Vec<_> = path
        .components()
        .map(|c| match c {
            Component::Normal(n) => n.to_str().context("non-UTF8 input path"),
            _ => bail!("invalid input path"),
        })
        .collect::<Result<_>>()?;
    let name = names.join("/");
    ensure!(clean(Path::new(&name)), "invalid input path {name:?}");
    Ok(name)
}
fn fingerprint(path: &Path) -> Result<String> {
    let file = fs::File::open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= LIMIT,
        "expected a regular file <= 512 MiB"
    );
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "input exceeded 512 MiB");
    Ok(digest(&bytes))
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn obj(cache: &Path, hash: &str) -> PathBuf {
    cache.join("objects").join(format!("{hash}.glb"))
}
fn cached(old: &Entry, root: &Path, src: &Path, cache: &Path) -> bool {
    let Some(parent) = src.parent() else {
        return false;
    };
    old.inputs.iter().all(|(rel, hash)| {
        let path = root.join(rel).canonicalize();
        path.is_ok_and(|p| p.starts_with(parent) && fingerprint(&p).is_ok_and(|h| h == *hash))
    }) && object_valid(cache, &old.sha256)
}
fn object_valid(cache: &Path, hash: &str) -> bool {
    let p = obj(cache, hash);
    fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file())
        && fingerprint(&p).is_ok_and(|h| h == hash)
}
fn scan(root: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut found = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in fs::read_dir(&dir).with_context(|| format!("scan {}", dir.display()))? {
            let e = e?;
            let p = e.path();
            let t = e.file_type()?;
            if t.is_dir() {
                // Junctions/symlinked directories can escape the root or form cycles.
                if p.canonicalize()? == p {
                    dirs.push(p);
                }
            } else if t.is_file()
                && p.extension().is_some_and(|s| {
                    s.eq_ignore_ascii_case("glb") || s.eq_ignore_ascii_case("gltf")
                })
            {
                found.insert(key(root, &p)?, p);
            }
        }
    }
    Ok(found)
}
fn ordinary_dir(path: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(path)?.file_type().is_dir() && path.canonicalize()? == path,
        "expected ordinary directory {}",
        path.display()
    );
    Ok(())
}
fn sync_one(root: &Path, path: &Path, cache: &Path) -> Result<Entry> {
    let mut inputs = BTreeMap::new();
    let (report, bytes) = pack_observed(path, &mut |p, bytes| {
        let key = key(root, p)?;
        let hash = digest(bytes);
        if let Some(old) = inputs.insert(key.clone(), hash.clone()) {
            ensure!(old == hash, "input changed during import: {key}");
        }
        Ok(())
    })?;
    ensure!(report.errors.is_empty(), "{}", report.errors.join("; "));
    let bytes = bytes.context("no validated model")?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "packed model exceeds 512 MiB cache budget"
    );
    let result = Entry {
        inputs,
        sha256: report.sha256,
        warnings: report.warnings,
    };
    if !object_valid(cache, &result.sha256) {
        cairn_base::atomic_write(&obj(cache, &result.sha256), &bytes)?;
    }
    Ok(result)
}
/// Update the model index atomically, retaining its last successful generation if
/// any source fails validation. Even a warm run hashes all dependencies and
/// verifies the exact cached artifact rather than trusting modification times.
pub fn sync(source: &Path, cache: &Path, strict: bool, force: bool) -> Result<SyncReport> {
    let root = source.canonicalize().context("resolve source folder")?;
    ensure!(root.is_dir(), "expected a source folder");
    let cache = if cache.exists() {
        cache.canonicalize()?
    } else {
        let abs = std::path::absolute(cache)?;
        let parent = abs
            .parent()
            .context("missing cache parent")?
            .canonicalize()
            .context("cache parent must exist")?;
        parent.join(abs.file_name().context("missing cache name")?)
    };
    ensure!(
        !cache.starts_with(&root) && !root.starts_with(&cache),
        "source and cache directories must not overlap"
    );
    fs::create_dir_all(&cache)?;
    ordinary_dir(&cache)?;
    // Refuse to appropriate an existing unrelated directory. Only touch this namespace.
    let marker = cache.join(".cairn-model-cache");
    if !marker.try_exists()? {
        ensure!(
            fs::read_dir(&cache)?.next().is_none(),
            "use a new or empty dedicated cache directory"
        );
        match fs::File::create_new(&marker) {
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
    }
    ensure!(
        fs::symlink_metadata(&marker)?.file_type().is_file(),
        "invalid cache marker"
    );
    let lock = fs::File::options().read(true).write(true).open(&marker)?;
    lock.try_lock()
        .context("cache is busy; retry after the current sync")?;
    let objects = cache.join("objects");
    fs::create_dir_all(&objects)?;
    ordinary_dir(&objects)?;
    let index = cache.join(INDEX);
    let exists = index.try_exists()?;
    let old: Index = if exists {
        ensure!(
            fs::symlink_metadata(&index)?.file_type().is_file(),
            "index is not a regular file"
        );
        let value: Index = serde_json::from_slice(&fs::read(&index)?)
            .context("invalid cache index; use a new cache directory")?;
        ensure!(
            value.format == FORMAT,
            "unsupported cache index version {}",
            value.format
        );
        for (src, e) in &value.assets {
            ensure!(
                clean(Path::new(src))
                    && valid_hash(&e.sha256)
                    && e.inputs.contains_key(src)
                    && e.inputs
                        .iter()
                        .all(|(p, h)| clean(Path::new(p)) && valid_hash(h)),
                "invalid cache entry: {src}"
            );
        }
        value
    } else {
        Index::default()
    };
    let paths = scan(&root)?;
    let mut next = Index::default();
    let mut out = SyncReport::default();
    for old_src in old.assets.keys().filter(|s| !paths.contains_key(*s)) {
        out.removed.push(old_src.clone());
    }
    for (name, path) in paths {
        let e = if let Some(old_entry) = old.assets.get(&name)
            && !force
            && old.importer == IMPORTER
            && cached(old_entry, &root, &path, &cache)
        {
            out.unchanged.push(name.clone());
            old_entry.clone()
        } else {
            match sync_one(&root, &path, &cache) {
                Ok(e) => {
                    out.imported.push(name.clone());
                    e
                }
                Err(err) => {
                    out.errors.insert(name, format!("{err:#}"));
                    continue;
                }
            }
        };
        if !e.warnings.is_empty() {
            out.warnings.insert(name.clone(), e.warnings.clone());
        }
        next.assets.insert(name, e);
    }
    if out.errors.is_empty() && (!strict || out.warnings.is_empty()) {
        if !exists || old.importer != IMPORTER || old.assets != next.assets {
            cairn_base::atomic_write(&index, &serde_json::to_vec_pretty(&next)?)?;
        }
        out.committed = true;
    }
    Ok(out)
}
