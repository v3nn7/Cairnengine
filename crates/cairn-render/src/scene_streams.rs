//! Opt-in per-project material residency. Original samplers survive every compact-tail swap.
//! The CPU keeps the decoded mip chains; this limits GPU residency, not system memory.
use super::GpuMesh;
use crate::{
    gltf_import::{ImportedMesh, MeshPart, TextureSampler},
    gltf_textures as gt,
    next_03_texture_budget::*,
};
use std::collections::{HashMap, HashSet};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
type Views = HashMap<(usize, bool), TextureId>;
struct Image {
    path: String,
    srgb: bool,
    levels: Vec<image::RgbaImage>,
    tail: Option<GpuTail>,
}
struct MaterialSet {
    views: Views,
    samplers: HashMap<TextureSampler, wgpu::Sampler>,
}
pub(super) struct Streams {
    budget: TextureBudget,
    sets: HashMap<String, MaterialSet>,
    images: HashMap<TextureId, Image>,
    last: u64,
    pending: Vec<(Arc<AtomicBool>, Vec<Transfer>)>,
    limits: Limits,
}
impl Default for Streams {
    fn default() -> Self {
        let limits = Limits {
            resident_bytes: 96 << 20,
            overlap_bytes: 32 << 20,
            upload_bytes_per_frame: 16 << 20,
            transfers_per_frame: 16,
            max_in_flight: 24,
        };
        Self {
            budget: TextureBudget::new(limits),
            sets: HashMap::new(),
            images: HashMap::new(),
            pending: Vec::new(),
            limits,
            last: 0,
        }
    }
}
impl Streams {
    pub fn stats(&self) -> Stats {
        self.budget.stats()
    }
    pub fn register(&mut self, d: &wgpu::Device, path: &str, mesh: &ImportedMesh) -> bool {
        if self.sets.contains_key(path) {
            return true;
        }
        let mut keys = HashSet::new();
        let mut samplers = HashMap::new();
        for part in &mesh.parts {
            for (slot, map) in part.maps.iter().enumerate() {
                let Some(m) = map else { continue };
                if gt::mip_filter(m.sampler.min_filter).is_none()
                    || !mesh.images.contains_key(&m.image)
                {
                    return false;
                }
                keys.insert((m.image, slot == 0));
                samplers
                    .entry(m.sampler)
                    .or_insert_with(|| gt::sampler(d, m.sampler));
            }
        }
        if keys.is_empty() {
            return false;
        }
        let total: u64 = keys
            .iter()
            .map(|(i, _)| mesh.images[i].as_raw().len() as u64)
            .sum();
        if total > 96 << 20 {
            return false;
        }
        samplers
            .entry(TextureSampler::default())
            .or_insert_with(|| gt::sampler(d, Default::default()));
        let mut sorted: Vec<_> = keys.into_iter().collect();
        sorted.sort_unstable();
        let mut ids = HashMap::new();
        for (idx, srgb) in sorted {
            let mut levels = vec![mesh.images[&idx].clone()];
            let (w, h) = levels[0].dimensions();
            if w == 0 || h == 0 {
                continue;
            }
            while levels
                .last()
                .is_some_and(|im| im.width().max(im.height()) > 1)
            {
                levels.push(gt::downsample(levels.last().unwrap(), srgb));
            }
            self.last += 1;
            let id = TextureId(self.last);
            if self
                .budget
                .register(
                    id,
                    TextureDesc {
                        width: w,
                        height: h,
                        levels: levels.len() as u32,
                        format: crate::texture_compress::TextureFormatClass::Rgba8,
                    },
                )
                .is_ok()
            {
                self.images.insert(
                    id,
                    Image {
                        path: path.into(),
                        srgb,
                        levels,
                        tail: None,
                    },
                );
                ids.insert((idx, srgb), id);
            }
        }
        self.sets.insert(
            path.into(),
            MaterialSet {
                views: ids,
                samplers,
            },
        );
        true
    }
    pub fn groups(
        &self,
        d: &wgpu::Device,
        mat: &gt::Materials,
        path: &str,
        parts: &[MeshPart],
    ) -> Vec<wgpu::BindGroup> {
        let set = &self.sets[path];
        let mut dedup = HashMap::new();
        parts
            .iter()
            .map(|p| {
                if p.maps == [None; 3] {
                    return mat.plain.clone();
                }
                dedup
                    .entry((p.maps, p.normal_scale.to_bits()))
                    .or_insert_with(|| {
                        let mut params = [0., 0., 0., p.normal_scale];
                        let views: [_; 3] = std::array::from_fn(|i| {
                            let v = p.maps[i]
                                .and_then(|m| set.views.get(&(m.image, i == 0)))
                                .and_then(|id| self.images.get(id))
                                .and_then(|im| im.tail.as_ref());
                            if let Some(t) = v {
                                params[i] = 1.;
                                t.view()
                            } else {
                                &mat.dummy
                            }
                        });
                        let sams = std::array::from_fn(|i| {
                            &set.samplers[&p.maps[i].map(|m| m.sampler).unwrap_or_default()]
                        });
                        gt::bind(d, &mat.layout, views, sams, params)
                    })
                    .clone()
            })
            .collect()
    }
    pub fn frame(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        mat: &gt::Materials,
        meshes: &mut HashMap<String, Option<GpuMesh>>,
        demand: &HashMap<String, f32>,
    ) {
        // Polling drives completion callbacks even when there is no surface present. Never wait in a live frame.
        if !self.pending.is_empty() {
            let _ = d.poll(wgpu::PollType::Poll);
        }
        self.pending.retain(|(done, works)| {
            if done.load(Ordering::Acquire) {
                for &w in works {
                    let _ = self.budget.finish(w, true);
                }
                false
            } else {
                true
            }
        });
        self.budget.begin_frame(self.limits);
        for (id, im) in &self.images {
            if let Some(pixels) = demand.get(&im.path) {
                let max = im.levels[0].width().max(im.levels[0].height()) as f32;
                let target = (max / pixels.max(1.))
                    .log2()
                    .floor()
                    .clamp(0., (im.levels.len() - 1) as f32) as u32;
                let _ = self
                    .budget
                    .request(*id, target, (*pixels).clamp(1., 8192.) as u32);
            } else {
                let _ = self.budget.release(*id);
            }
        }
        let mut enc = None;
        let mut dirty = HashSet::new();
        let mut issued = Vec::new();
        while let Some(w) = self.budget.next_transfer() {
            let im = self.images.get_mut(&w.id()).unwrap();
            let data = w
                .load_mip()
                .map_or(&[][..], |i| im.levels[i as usize].as_raw().as_slice());
            let cmd = enc.get_or_insert_with(|| {
                d.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Cairn frame-bounded texture mips"),
                })
            });
            match GpuTail::encode_rgba8(d, q, cmd, w, im.tail.as_ref(), im.srgb, data) {
                Ok(next) => {
                    im.tail = next;
                    dirty.insert(im.path.clone());
                    issued.push(w);
                }
                Err(e) => {
                    let _ = self.budget.finish(w, false);
                    log::warn!("Cairn texture tail: {e}");
                    break;
                }
            }
        }
        if let Some(enc) = enc {
            q.submit(Some(enc.finish()));
        }
        for path in dirty {
            if let Some(Some(mesh)) = meshes.get_mut(&path) {
                mesh.bindings = self.groups(d, mat, &path, &mesh.parts);
            }
        }
        if !issued.is_empty() {
            let done = Arc::new(AtomicBool::new(false));
            let signal = done.clone();
            q.on_submitted_work_done(move || signal.store(true, Ordering::Release));
            self.pending.push((done, issued));
        }
    }
}
