//! Snow that gives way: runs `cairn_physics.wgsl`, the CairnPhysicsShader.
//!
//! Objects that move and the steps of the player press into a field of cells around the viewer.
//! The shader turns that field into two meshes, a fine one nearby and a coarse one around it,
//! which replace the lying snow there. Nothing runs before something touches the snow.
use crate::{
    gltf_import::{ImportedMesh, MeshPart},
    gltf_loader::GltfPbrMetallicRoughness,
    mesh::Vertex,
    snow_caps::{Ground, MID_ID, NEAR_ID},
};
use bytemuck::{Pod, Zeroable};
use glam::{IVec2, Mat4, Quat, Vec2, Vec3, Vec3Swizzles};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) const WGSL: &str = include_str!("cairn_physics.wgsl");
/// Cells along each side of the field. They are keyed by their place in the world.
const SIDE: i32 = 1024;
const CELL: f32 = 0.04;
/// Points along each side of both meshes.
const POINTS: i32 = 320;
const COARSE: i32 = 3;
/// Cells of the map of undisturbed snow are this many cells of the field wide.
const MAP_STEP: i32 = 4;
const MAP_SIDE: usize = (SIDE / MAP_STEP) as usize + 2;
const MOST: usize = 64;
/// How long snow keeps sliding after the last touch.
const SETTLE: Duration = Duration::from_millis(2500);
/// Distance from the eyes of the player to the feet, and between two steps.
const EYES: f32 = 1.7;
const STRIDE: f32 = 0.70;
/// Marks of pressed places for the loose lumps, in meters.
const MARK: f32 = 0.08;

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Params {
    origin: [i32; 2],
    before: [i32; 2],
    window: [i32; 2],
    inner_low: [i32; 2],
    inner_high: [i32; 2],
    points: u32,
    stride: i32,
    cell: f32,
    dt: f32,
    presses: u32,
    spare: u32,
    map_low: [f32; 2],
    map_cell: f32,
    map_side: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Press {
    inverse: [[f32; 4]; 4],
    half: [f32; 3],
    round: f32,
    speed: f32,
    spare: [f32; 3],
}

impl Press {
    fn new(shape: Mat4, round: bool, speed: f32) -> Option<Self> {
        let half = [shape.x_axis, shape.y_axis, shape.z_axis].map(|a| a.truncate().length());
        let inverse = shape.inverse();
        (inverse.is_finite() && half.iter().all(|h| *h > 1e-4)).then(|| Self {
            inverse: inverse.to_cols_array_2d(),
            half,
            round: f32::from(u8::from(round)),
            speed,
            spare: [0.0; 3],
        })
    }
}

/// An object that may touch the snow.
pub(crate) struct Body {
    pub id: u64,
    pub world: Mat4,
    /// Corners of its box in its own space.
    pub bounds: (Vec3, Vec3),
    /// The eyes of the player, whose body is not drawn.
    pub eyes: bool,
}

struct Track {
    world: Mat4,
    moved: Instant,
    way: f32,
    left: bool,
}

/// Finds out what presses on the snow.
#[derive(Default)]
struct Tracks {
    known: HashMap<u64, Track>,
    started: bool,
}

impl Tracks {
    fn follow(&mut self, bodies: &[Body], dt: f32, now: Instant) -> Vec<(Press, Vec3)> {
        let mut out = Vec::new();
        self.known
            .retain(|id, _| bodies.iter().any(|b| b.id == *id));
        for b in bodies {
            let (lo, hi) = b.bounds;
            let center = b.world.transform_point3((lo + hi) * 0.5);
            let shape = b.world
                * Mat4::from_translation((lo + hi) * 0.5)
                * Mat4::from_scale(((hi - lo) * 0.5).max(Vec3::splat(0.002)));
            let Some(track) = self.known.get_mut(&b.id) else {
                self.known.insert(
                    b.id,
                    Track {
                        world: b.world,
                        moved: now,
                        way: 0.0,
                        left: false,
                    },
                );
                // What stood here from the beginning has its banks already.
                if self.started && !b.eyes {
                    out.extend(Press::new(shape, false, 2.0).map(|p| (p, center)));
                }
                continue;
            };
            let step = b.world.w_axis.truncate() - track.world.w_axis.truncate();
            let speed = step.length() / dt.max(1e-4);
            let moved = !b.world.abs_diff_eq(track.world, 2e-4);
            track.world = b.world;
            if moved {
                track.moved = now;
            }
            let tall = hi - lo;
            let size = Vec3::new(
                tall.x * b.world.x_axis.truncate().length(),
                tall.y * b.world.y_axis.truncate().length(),
                tall.z * b.world.z_axis.truncate().length(),
            );
            let upright = b.world.y_axis.truncate().normalize_or_zero().y > 0.9;
            let walks = b.eyes
                || (upright && (1.1..2.6).contains(&size.y) && size.xz().max_element() < 1.1);
            if walks {
                // Nobody runs this fast: the view jumped.
                if speed > 14.0 {
                    track.way = 0.0;
                    continue;
                }
                track.way += step.xz().length();
                if track.way < STRIDE || step.xz().length() < 1e-5 {
                    continue;
                }
                track.way %= STRIDE;
                track.left = !track.left;
                let feet = if b.eyes {
                    center.y - EYES
                } else {
                    center.y - size.y * 0.5
                };
                let yaw = step.x.atan2(step.z);
                let side =
                    Vec3::new(yaw.cos(), 0.0, -yaw.sin()) * if track.left { 0.11 } else { -0.11 };
                let at = Vec3::new(center.x, feet + 0.055, center.z) + side;
                let foot = Mat4::from_scale_rotation_translation(
                    Vec3::new(0.062, 0.06, 0.15),
                    Quat::from_rotation_y(yaw),
                    at,
                );
                out.extend(Press::new(foot, true, 0.13 / dt.max(1e-3)).map(|p| (p, at)));
            } else if now.duration_since(track.moved) < Duration::from_millis(150) {
                out.extend(Press::new(shape, false, speed.min(6.0)).map(|p| (p, center)));
            }
        }
        self.started = true;
        out
    }
}

/// Keeps a window near `focus`, moving it in large steps so that it seldom changes.
fn settle(low: &mut Option<IVec2>, focus: Vec2, size: i32, snap: i32, slack: f32) -> bool {
    let wanted = (focus / CELL).round().as_ivec2() - size / 2;
    if let Some(now) = *low
        && (now - wanted).abs().max_element() as f32 * CELL <= slack
    {
        return false;
    }
    let next = IVec2::new(
        wanted.x.div_euclid(snap) * snap,
        wanted.y.div_euclid(snap) * snap,
    );
    let changed = *low != Some(next);
    *low = Some(next);
    changed
}

/// What the renderer has to do after a step.
#[derive(Default)]
pub(crate) struct Outcome {
    /// The meshes of the snow are drawn.
    pub active: bool,
    /// New vertices for the lying snow of an object.
    pub grounds: Vec<(u64, Vec<Vertex>)>,
    /// Bounds of the fine and the coarse mesh, if they moved.
    pub bounds: Option<[(Vec3, Vec3); 2]>,
}

struct Gpu {
    press: wgpu::ComputePipeline,
    shape: wgpu::ComputePipeline,
    params: [wgpu::Buffer; 2],
    map: wgpu::Buffer,
    presses: wgpu::Buffer,
    /// By the field that is read, then by mesh.
    groups: [[wgpu::BindGroup; 2]; 2],
    turn: usize,
}

pub(crate) struct CairnPhysics {
    tracks: Tracks,
    gpu: Option<Gpu>,
    last: Instant,
    touched: Option<Instant>,
    field: Option<IVec2>,
    window: Option<IVec2>,
    grounds: Vec<(u64, Arc<Ground>)>,
    marks: HashSet<IVec2>,
    marked: bool,
    written: Instant,
    low: f32,
    high: f32,
}

impl Default for CairnPhysics {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            tracks: Tracks::default(),
            gpu: None,
            last: now,
            touched: None,
            field: None,
            window: None,
            grounds: Vec::new(),
            marks: HashSet::new(),
            marked: false,
            written: now,
            low: 0.0,
            high: 0.0,
        }
    }
}

fn snow_at(grounds: &[(u64, Arc<Ground>)], p: Vec2) -> Option<Vec2> {
    grounds
        .iter()
        .filter_map(|(_, g)| g.at(p))
        .max_by(|a, b| (a.x + a.y).total_cmp(&(b.x + b.y)))
}

impl CairnPhysics {
    /// Follows the bodies and records the work of this frame. `mesh` gives the vertex and the
    /// extra buffer of the fine and the coarse mesh.
    #[allow(clippy::too_many_arguments)]
    pub fn step<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        grounds: impl Iterator<Item = (u64, &'a Arc<Ground>)>,
        bodies: &[Body],
        focus: Vec3,
        ahead: Vec3,
        mesh: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> [[wgpu::Buffer; 2]; 2],
    ) -> Outcome {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last = now;
        let mut grounds: Vec<_> = grounds.map(|(id, g)| (id, g.clone())).collect();
        grounds.sort_by_key(|g| g.0);
        let same = grounds.len() == self.grounds.len()
            && grounds
                .iter()
                .zip(&self.grounds)
                .all(|(a, b)| a.0 == b.0 && Arc::ptr_eq(&a.1, &b.1));
        self.grounds = grounds;
        let mut presses = self.tracks.follow(bodies, dt, now);
        let reach = SIDE as f32 * CELL * 0.5;
        presses.retain(|(_, at)| (at.xz() - focus.xz()).abs().max_element() < reach);
        presses.truncate(MOST);
        if self.touched.is_none() {
            // The first touch wakes the field.
            presses.retain(|(p, at)| {
                let low = at.y - Vec3::from(p.half).length();
                snow_at(&self.grounds, at.xz()).is_some_and(|s| low < s.x + s.y && at.y > s.x - 1.0)
            });
            if presses.is_empty() {
                return Outcome::default();
            }
        }
        if !presses.is_empty() {
            self.touched = Some(now);
        }
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(device, mesh(device, queue)));
        }
        let before = self.field;
        // The coarse mesh takes every third cell, and always the same ones.
        let snap = MAP_STEP * COARSE;
        let moved = settle(&mut self.field, focus.xz(), SIDE, snap, 3.0);
        let center = focus.xz() + ahead.xz().normalize_or_zero() * 2.5;
        let shifted = settle(&mut self.window, center, POINTS, snap, 1.6);
        let (Some(field), Some(near)) = (self.field, self.window) else {
            return Outcome::default();
        };
        let wide = field + (SIDE - POINTS * COARSE) / 2 / snap * snap;
        // The fine mesh must lie within the coarse one.
        let near = near.clamp(wide + snap, wide + (POINTS * COARSE - POINTS) - snap);
        let Some(gpu) = &mut self.gpu else {
            return Outcome::default();
        };
        let map_cell = CELL * MAP_STEP as f32;
        let map_low = field.as_vec2() * CELL;
        if moved || !same {
            let mut map = vec![[0.0f32; 2]; MAP_SIDE * MAP_SIDE];
            (self.low, self.high) = (f32::MAX, f32::MIN);
            for (i, m) in map.iter_mut().enumerate() {
                let c = Vec2::new((i % MAP_SIDE) as f32, (i / MAP_SIDE) as f32);
                if let Some(s) = snow_at(&self.grounds, map_low + c * map_cell) {
                    *m = s.to_array();
                    self.low = self.low.min(s.x);
                    self.high = self.high.max(s.x + s.y);
                }
            }
            if self.low > self.high {
                (self.low, self.high) = (0.0, 0.0);
            }
            // Places without snow hide below everything else.
            for m in map.iter_mut().filter(|m| m[1] <= 0.0) {
                m[0] = self.low - 0.5;
            }
            queue.write_buffer(&gpu.map, 0, bytemuck::cast_slice(&map));
        }
        let list: Vec<Press> = presses.iter().map(|p| p.0).collect();
        if !list.is_empty() {
            queue.write_buffer(&gpu.presses, 0, bytemuck::cast_slice(&list));
        }
        let common = Params {
            origin: field.to_array(),
            before: before.unwrap_or(field).to_array(),
            points: POINTS as u32,
            cell: CELL,
            dt,
            presses: list.len() as u32,
            map_low: map_low.to_array(),
            map_cell,
            map_side: MAP_SIDE as u32,
            ..Default::default()
        };
        let fine = Params {
            window: near.to_array(),
            stride: 1,
            inner_low: [0, 0],
            inner_high: [0, 0],
            ..common
        };
        let coarse = Params {
            window: wide.to_array(),
            stride: COARSE,
            inner_low: (near + 8).to_array(),
            inner_high: (near + POINTS - 8).to_array(),
            ..common
        };
        for (buffer, p) in gpu.params.iter().zip([fine, coarse]) {
            queue.write_buffer(buffer, 0, bytemuck::bytes_of(&p));
        }
        let awake = self.touched.is_some_and(|t| now.duration_since(t) < SETTLE);
        if awake || moved || shifted || !same {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("CairnPhysicsShader"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&gpu.press);
            pass.set_bind_group(0, &gpu.groups[gpu.turn][0], &[]);
            pass.dispatch_workgroups(SIDE as u32 / 8, SIDE as u32 / 8, 1);
            gpu.turn ^= 1;
            pass.set_pipeline(&gpu.shape);
            for group in &gpu.groups[gpu.turn] {
                pass.set_bind_group(0, group, &[]);
                let n = (POINTS as u32).div_ceil(8);
                pass.dispatch_workgroups(n, n, 1);
            }
        }
        for (p, at) in &presses {
            self.marked |= mark(&mut self.marks, p, *at);
        }
        let mut outcome = Outcome {
            active: true,
            ..Default::default()
        };
        let first = before.is_none();
        let crumbs = self.marked && self.written.elapsed() > Duration::from_millis(120);
        if moved || !same || first || crumbs {
            self.written = now;
            self.marked = false;
            let margin = 1.9;
            let low = wide.as_vec2() * CELL + margin;
            let high = (wide + POINTS * COARSE).as_vec2() * CELL - margin;
            for (id, g) in &self.grounds {
                outcome.grounds.push((*id, sink(g, low, high, &self.marks)));
            }
        }
        if moved || shifted || !same || first {
            let span = |low: IVec2, size: i32| {
                let (a, b) = (low.as_vec2() * CELL, (low + size).as_vec2() * CELL);
                (
                    Vec3::new(a.x, self.low - 1.0, a.y),
                    Vec3::new(b.x, self.high + 0.6, b.y),
                )
            };
            outcome.bounds = Some([span(near, POINTS), span(wide, POINTS * COARSE)]);
        }
        outcome
    }
}

/// Remembers where the snow was pressed. Returns whether a place is new.
fn mark(marks: &mut HashSet<IVec2>, p: &Press, at: Vec3) -> bool {
    let shape = Mat4::from_cols_array_2d(&p.inverse).inverse();
    let reach = Vec2::new(
        Vec3::new(shape.x_axis.x, shape.y_axis.x, shape.z_axis.x)
            .abs()
            .element_sum(),
        Vec3::new(shape.x_axis.z, shape.y_axis.z, shape.z_axis.z)
            .abs()
            .element_sum(),
    );
    let low = ((at.xz() - reach) / MARK).floor().as_ivec2();
    let high = ((at.xz() + reach) / MARK).floor().as_ivec2();
    let inverse = Mat4::from_cols_array_2d(&p.inverse);
    let mut new = false;
    for z in low.y..=high.y.min(low.y + 400) {
        for x in low.x..=high.x.min(low.x + 400) {
            let c = (IVec2::new(x, z).as_vec2() + 0.5) * MARK;
            let local = inverse.transform_point3(Vec3::new(c.x, at.y, c.y)).xz();
            let hit = if p.round > 0.5 {
                local.length() < 1.3
            } else {
                local.abs().max_element() < 1.05
            };
            new |= hit && marks.insert(IVec2::new(x, z));
        }
    }
    new
}

/// Lowers the lying snow where the meshes of the physics take its place, and the loose lumps that
/// something stepped on.
fn sink(g: &Ground, low: Vec2, high: Vec2, marks: &HashSet<IVec2>) -> Vec<Vertex> {
    let mut out = g.vertices.clone();
    for (i, v) in out.iter_mut().enumerate() {
        let p = Vec2::new(v.position[0], v.position[2]) + g.origin.xz();
        let gone = if i < g.lying {
            p.cmpgt(low).all() && p.cmplt(high).all()
        } else {
            marks.contains(&(p / MARK).floor().as_ivec2())
        };
        if gone {
            v.position[1] -= 0.9;
        }
    }
    out
}

/// A level grid whose points the shader places.
pub(crate) fn blank() -> ImportedMesh {
    let n = POINTS as u32;
    let count = (n * n) as usize;
    let mut indices = Vec::with_capacity(count * 6);
    for z in 0..n - 1 {
        for x in 0..n - 1 {
            let a = z * n + x;
            let c = [a, a + n, a + n + 1, a + 1];
            indices.extend([c[0], c[1], c[2], c[0], c[2], c[3]]);
        }
    }
    let total = indices.len() as u32;
    ImportedMesh {
        vertices: vec![
            Vertex {
                position: [0.0, -1.0e3, 0.0],
                normal: [0.0, 1.0, 0.0],
            };
            count
        ],
        uvs: vec![[0.0; 2]; count],
        tangents: vec![[0.0; 4]; count],
        indices,
        images: HashMap::new(),
        parts: vec![MeshPart {
            indices: 0..total,
            material: GltfPbrMetallicRoughness {
                base_color_factor: [1.0; 4],
                metallic_factor: 0.0,
                roughness_factor: 1.0,
                base_color_texture: None,
                metallic_roughness_texture: None,
            },
            maps: [None; 3],
            normal_scale: 1.0,
            blend: false,
            emission: [0.0; 3],
            transmission: [0.0; 4],
            cutoff: 0.0,
        }],
        warnings: Vec::new(),
    }
}

/// Paths of the fine and the coarse mesh.
pub(crate) fn paths() -> [String; 2] {
    [NEAR_ID, MID_ID].map(crate::snow_caps::path)
}

impl Gpu {
    fn new(device: &wgpu::Device, mesh: [[wgpu::Buffer; 2]; 2]) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("CairnPhysicsShader"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let entry = |binding: u32, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("CairnPhysics"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(1, storage(true)),
                entry(2, storage(true)),
                entry(3, storage(false)),
                entry(4, storage(true)),
                entry(5, storage(false)),
                entry(6, storage(false)),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("CairnPhysics"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let buffer = |label: &str, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let store = wgpu::BufferUsages::STORAGE;
        let uniform = wgpu::BufferUsages::UNIFORM;
        let params: [_; 2] =
            std::array::from_fn(|_| buffer("Snow physics", size_of::<Params>() as u64, uniform));
        let map = buffer("Undisturbed snow", (MAP_SIDE * MAP_SIDE * 8) as u64, store);
        let presses = buffer("Snow presses", (MOST * size_of::<Press>()) as u64, store);
        let size = SIDE as u64 * SIDE as u64 * 8;
        let fields: [_; 2] = std::array::from_fn(|_| buffer("Snow field", size, store));
        let groups = std::array::from_fn(|turn| {
            std::array::from_fn(|level: usize| {
                let [vertices, extras] = &mesh[level];
                let parts = [
                    &params[level],
                    &map,
                    &fields[turn],
                    &fields[turn ^ 1],
                    &presses,
                    vertices,
                    extras,
                ];
                let entries: Vec<_> = parts
                    .iter()
                    .enumerate()
                    .map(|(i, b)| wgpu::BindGroupEntry {
                        binding: i as u32,
                        resource: b.as_entire_binding(),
                    })
                    .collect();
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("CairnPhysics"),
                    layout: &layout,
                    entries: &entries,
                })
            })
        });
        Self {
            press: pipeline("press"),
            shape: pipeline("shape"),
            params,
            map,
            presses,
            groups,
            turn: 0,
        }
    }
}

#[cfg(test)]
#[path = "cairn_physics_tests.rs"]
mod tests;
