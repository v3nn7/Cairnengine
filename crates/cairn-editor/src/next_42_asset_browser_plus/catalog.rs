use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};

use super::{
    previews::Stamp,
    query::{Query, Scope},
    tags::Store,
};

/// The original editor kind and spelling are used by drag, open and selection.
#[derive(Clone, Debug)]
pub struct Asset {
    pub kind: u8,
    pub path: String,
    pub(super) image: Option<Stamp>,
}

pub(super) fn valid_path(path: &str) -> bool {
    !path.contains([':', '\\', '\0'])
        && path
            .strip_suffix('/')
            .unwrap_or(path)
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
}

struct Indexed {
    asset: Asset,
    folded: String,
    category: &'static str,
}

#[derive(Clone, Copy)]
pub(super) struct ProjectApi {
    pub list: fn(&Path, &str) -> Vec<(u8, String)>,
    pub scene: fn(&str) -> bool,
}

impl ProjectApi {
    fn index(self, root: &Path, kind: u8, path: String) -> Indexed {
        let category = match kind {
            0 => "folder",
            1 if (self.scene)(&path) => "scene",
            1 => "data",
            2 => "material",
            4 => "script",
            5 => "model",
            6 => "audio",
            _ if image::ImageFormat::from_path(&path).is_ok() => "texture",
            _ if path.to_ascii_lowercase().ends_with(".wgsl") => "shader",
            _ => "file",
        };
        let image = if category == "texture" {
            Stamp::read(&root.join(&path)).ok()
        } else {
            None
        };
        Indexed {
            folded: path.to_lowercase(),
            asset: Asset { kind, path, image },
            category,
        }
    }

    fn scan(
        self,
        root: PathBuf,
        start: String,
        recursive: bool,
        stop: &AtomicBool,
    ) -> Vec<Indexed> {
        let mut pending = vec![start];
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        while let Some(folder) = pending.pop() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let Ok(real) = root.join(&folder).canonicalize() else {
                continue;
            };
            if !real.starts_with(&root) || !seen.insert(real) {
                continue;
            }
            for (kind, path) in (self.list)(&root, &folder) {
                if stop.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                let clean = path.trim_end_matches('/');
                let parent = clean.rsplit_once('/').map_or("", |(dir, _)| dir);
                if parent != folder || !valid_path(&path) {
                    continue;
                }
                // Do not crawl generated output. Opening one of these folders directly works.
                if recursive && kind == 0 && !matches!(clean, "target" | "export" | "scripts/out") {
                    pending.push(clean.to_owned());
                }
                items.push(self.index(&root, kind, path));
            }
        }
        items
    }
}

struct Scan {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<Vec<Indexed>>,
}

#[derive(Default)]
pub(super) struct Catalog {
    folder: String,
    recursive: bool,
    raw: String,
    query: Query,
    scan: Option<Scan>,
    refreshed: Option<Instant>,
    items: Vec<Indexed>,
    results: Option<Arc<[Asset]>>,
}

impl Catalog {
    pub fn loading(&self) -> bool {
        self.refreshed.is_none() && self.scan.is_some()
    }

    pub fn refilter(&mut self) {
        self.results = None;
    }

    pub fn refresh(&mut self) {
        if let Some(scan) = self.scan.take() {
            scan.stop.store(true, Ordering::Relaxed);
        }
        self.refreshed = None;
        self.refilter();
    }

    pub fn rows(
        &mut self,
        root: &Path,
        api: ProjectApi,
        tags: Option<&Store>,
        folder: &str,
        raw: &str,
    ) -> Result<Arc<[Asset]>> {
        if self.raw != raw {
            self.raw = raw.to_owned();
            self.query = Query::parse(raw);
            self.refilter();
        }
        let folder = if self.query.scope == Scope::Project {
            ""
        } else {
            folder
        };
        ensure!(
            folder.is_empty() || (valid_path(folder) && !folder.ends_with('/')),
            "Invalid project folder."
        );
        let recursive = self.query.scope != Scope::Folder;
        if self.folder != folder || self.recursive != recursive {
            self.refresh();
            self.items.clear();
            self.folder = folder.to_owned();
            self.recursive = recursive;
        }

        if self
            .scan
            .as_ref()
            .is_some_and(|scan| scan.handle.is_finished())
        {
            let scan = self.scan.take().unwrap();
            self.items = scan
                .handle
                .join()
                .map_err(|_| anyhow::anyhow!("Asset scan failed."))?;
            self.refreshed = Some(Instant::now());
            self.refilter();
        }
        let interval = Duration::from_secs(if recursive { 10 } else { 2 });
        if self.scan.is_none() && self.refreshed.is_none_or(|at| at.elapsed() >= interval) {
            let root = root.to_owned();
            let start = folder.to_owned();
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let handle = thread::Builder::new()
                .name("cairn-asset-scan".into())
                .spawn(move || api.scan(root, start, recursive, &flag))?;
            self.scan = Some(Scan { stop, handle });
        }
        if let Some(rows) = &self.results {
            return Ok(rows.clone());
        }

        let mut matches: Vec<_> = self
            .items
            .iter()
            .filter_map(|item| {
                let tags = tags.map_or(&[][..], |store| store.get(&item.asset.path));
                let score = self.query.score(&item.folded, item.category, tags)?;
                Some((score, &item.asset))
            })
            .collect();
        matches.sort_unstable_by_key(|(score, asset)| (asset.kind != 0, *score, &asset.path));
        let rows: Arc<[Asset]> = matches
            .into_iter()
            .map(|(_, asset)| asset.clone())
            .collect();
        self.results = Some(rows.clone());
        Ok(rows)
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.refresh();
    }
}
