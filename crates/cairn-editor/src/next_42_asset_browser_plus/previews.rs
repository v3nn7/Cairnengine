//! One project per cache. Only the render thread may publish texture IDs.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
    time::SystemTime,
};

use anyhow::{Result, ensure};
use image::RgbaImage;

use super::Asset;

pub(super) const WIDTH: u32 = 160;
pub(super) const HEIGHT: u32 = 90;
const FIRST_ID: u64 = 4200;
const SLOTS: usize = 64;
const IN_FLIGHT: usize = 8;
const UPLOADS: usize = 2;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct Stamp {
    modified: SystemTime,
    size: u64,
}

impl Stamp {
    pub fn read(path: &Path) -> Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        ensure!(meta.is_file(), "Expected an image file.");
        Ok(Self {
            modified: meta.modified()?,
            size: meta.len(),
        })
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    path: String,
    stamp: Stamp,
}

fn decode(root: &Path, key: &Key) -> Result<RgbaImage> {
    let path = root.join(&key.path);
    ensure!(
        path.canonicalize()?.starts_with(root),
        "Image outside the project."
    );
    ensure!(key.stamp.size <= 128 << 20, "Image file too large.");
    ensure!(
        Stamp::read(&path)? == key.stamp,
        "Image changed before decoding."
    );
    let mut reader = image::ImageReader::open(&path)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let image = reader.decode()?.thumbnail(WIDTH, HEIGHT).into_rgba8();
    ensure!(
        Stamp::read(&path)? == key.stamp,
        "Image changed during decoding."
    );
    Ok(image)
}

struct Worker {
    send: SyncSender<Key>,
    done: Receiver<(Key, Option<RgbaImage>)>,
}

impl Worker {
    fn start(root: PathBuf) -> std::io::Result<Self> {
        let (send, jobs) = mpsc::sync_channel(IN_FLIGHT);
        let (results, done) = mpsc::sync_channel(IN_FLIGHT);
        thread::Builder::new()
            .name("cairn-texture-thumbnails".into())
            .spawn(move || {
                while let Ok(key) = jobs.recv() {
                    let pixels = decode(&root, &key).ok();
                    if results.send((key, pixels)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { send, done })
    }
}

struct Slot {
    key: Key,
    id: u64,
    ready: bool,
}

#[derive(Default)]
pub(super) struct Cache {
    worker: Option<Worker>,
    pending: HashSet<Key>,
    visible: HashSet<Key>,
    // Oldest first. Failed images share the same bounded LRU as successful ones.
    slots: Vec<Slot>,
}

impl Cache {
    pub fn request(&mut self, root: &Path, asset: &Asset) -> Option<u64> {
        let stamp = asset.image?;
        let key = Key {
            path: asset.path.clone(),
            stamp,
        };
        if self.visible.len() == SLOTS && !self.visible.contains(&key) {
            return None;
        }
        self.visible.insert(key.clone());
        if let Some(pos) = self.slots.iter().position(|slot| slot.key == key) {
            let slot = self.slots.remove(pos);
            let id = slot.ready.then_some(slot.id);
            self.slots.push(slot);
            return id;
        }

        if self.pending.len() < IN_FLIGHT && !self.pending.contains(&key) {
            if self.worker.is_none() {
                self.worker = Worker::start(root.to_owned()).ok();
            }
            if self.worker.as_ref()?.send.try_send(key.clone()).is_ok() {
                self.pending.insert(key);
            }
        }
        None
    }

    /// Consume last frame's visibility before issuing any draw commands this frame.
    pub fn begin_frame(&mut self, mut upload: impl FnMut(u64, &RgbaImage)) {
        for _ in 0..UPLOADS {
            let Some(worker) = &self.worker else { break };
            match worker.done.try_recv() {
                Ok((key, pixels)) => {
                    self.pending.remove(&key);
                    self.publish(key, pixels, &mut upload);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.pending.clear();
                    self.worker = None;
                    break;
                }
            }
        }
        self.visible.clear();
    }

    fn publish(
        &mut self,
        key: Key,
        pixels: Option<RgbaImage>,
        upload: &mut impl FnMut(u64, &RgbaImage),
    ) {
        if !self.visible.contains(&key) {
            return;
        }
        let id = if self.slots.len() < SLOTS {
            FIRST_ID + self.slots.len() as u64
        } else if let Some(pos) = self
            .slots
            .iter()
            .position(|slot| !self.visible.contains(&slot.key))
        {
            self.slots.remove(pos).id
        } else {
            return;
        };
        if let Some(ref rgba) = pixels {
            upload(id, rgba);
        }
        self.slots.push(Slot {
            key,
            id,
            ready: pixels.is_some(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: usize) -> Key {
        Key {
            path: format!("image_{n}.png"),
            stamp: Stamp {
                modified: SystemTime::UNIX_EPOCH,
                size: 42,
            },
        }
    }

    #[test]
    fn lru_pins_visible_slots_reuses_ids_and_ignores_obsolete_results() {
        let mut c = Cache::default();
        let mut published = Vec::new();
        for n in 0..SLOTS {
            let k = key(n);
            c.visible.insert(k.clone());
            c.publish(k, Some(RgbaImage::new(1, 1)), &mut |id, _| {
                published.push(id)
            });
        }
        assert_eq!(published.len(), SLOTS);
        c.visible.clear();
        let asset = Asset {
            kind: 3,
            path: key(0).path,
            image: Some(key(0).stamp),
        };
        assert_eq!(c.request(Path::new("."), &asset), Some(FIRST_ID));
        c.visible.clear();
        c.visible.insert(key(1));
        c.visible.insert(key(SLOTS));
        c.publish(key(SLOTS), Some(RgbaImage::new(1, 1)), &mut |id, _| {
            published.push(id)
        });
        assert_eq!(published.last(), Some(&(FIRST_ID + 2)));
        assert_eq!(c.slots.len(), SLOTS);
        c.publish(key(999), Some(RgbaImage::new(1, 1)), &mut |_, _| {
            panic!("stale upload")
        });
        assert!(!c.slots.iter().any(|s| s.key == key(999)));
    }

    #[test]
    fn caps_uploads_per_frame_and_caches_failed_decodes() {
        let (send, _jobs) = mpsc::sync_channel(IN_FLIGHT);
        let (results, done) = mpsc::sync_channel(IN_FLIGHT);
        let mut c = Cache {
            worker: Some(Worker { send, done }),
            ..Default::default()
        };
        for n in 0..=UPLOADS {
            c.visible.insert(key(n));
            c.pending.insert(key(n));
            results
                .send((key(n), (n < UPLOADS).then(|| RgbaImage::new(1, 1))))
                .unwrap();
        }
        let mut uploads = 0;
        c.begin_frame(|_, _| uploads += 1);
        assert_eq!(uploads, UPLOADS);
        assert_eq!(c.pending.len(), 1);
        c.visible.insert(key(UPLOADS));
        c.begin_frame(|_, _| panic!("failed decode uploaded"));
        let failed = Asset {
            kind: 3,
            path: key(UPLOADS).path,
            image: Some(key(UPLOADS).stamp),
        };
        assert_eq!(c.request(Path::new("."), &failed), None);
        assert!(c.pending.is_empty());
    }
}
