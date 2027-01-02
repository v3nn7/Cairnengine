//! Progressive path tracing of meshes in compute shaders, without ray tracing hardware.
//!
//! The scene is flattened into one triangle hierarchy on a worker thread. Every frame then
//! traces as many rows of the picture as fit into a frame, adds them to the samples so far and
//! shows their average. A change of the view or the light starts over, a change of geometry
//! rebuilds the hierarchy. Meanwhile, and as long as the camera moves, the view keeps its
//! ordinary shading. Procedural forests, terrain shaders and particles are not traced.
mod bvh;
mod world;

use bytemuck::{Pod, Zeroable};
use cairn_scene::{LightKind, Scene};
use glam::{Mat4, Vec3};
use std::{
    hash::{Hash, Hasher},
    path::Path,
    sync::mpsc,
    time::Instant,
};
use wgpu::util::DeviceExt;
use world::{CLASSES, Instance, Meshes, Shape, World};

const TRACE: &str = concat!(
    include_str!("frame.wgsl"),
    "\n",
    include_str!("../experimental_atmosphere/atmosphere.wgsl"),
    "\n",
    include_str!("trace.wgsl")
);
const DISPLAY: &str = concat!(
    include_str!("frame.wgsl"),
    "\n",
    include_str!("display.wgsl")
);
const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Distances between the taps of the noise filter.
const FILTER: [u32; 4] = [1, 2, 4, 8];
/// Enough samples to show them unfiltered.
const CLEAN: u32 = 1024;
/// Samples that look better than ordinary shading.
const PRESENTABLE: u32 = 2;
/// Time for one frame while the picture refines, and while ordinary shading still shows.
const TARGET_SECONDS: [f32; 2] = [0.045, 0.085];
/// Scenes this small follow moving objects without a worker thread.
const IMMEDIATE_TRIANGLES: usize = 40_000;
const MAX_LAMPS: usize = 64;

/// What [`crate::ShadingMode::PathTraced`] currently shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathStatus {
    /// The mode has not been used yet.
    Idle,
    /// The view shows ordinary shading until the scene is ready.
    Building,
    /// Complete samples per pixel.
    Tracing { samples: u32, triangles: usize },
    /// The view keeps ordinary shading.
    Unavailable(String),
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Frame {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    ambient: [f32; 4],
    sky: [f32; 4],
    size: [u32; 4],
    run: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Lamp {
    position: [f32; 4],
    power: [f32; 4],
    axis: [f32; 4],
}

/// The camera and light of one frame.
pub(crate) struct View<'a> {
    pub scene: &'a Scene,
    pub view_proj: Mat4,
    pub eye: Vec3,
    pub fov_y: f32,
    pub size: [u32; 2],
    pub sun_radius: f32,
}

struct Loaded {
    buffers: [wgpu::Buffer; 4],
    textures: wgpu::BindGroup,
    triangles: usize,
}

struct Targets {
    size: [u32; 2],
    lamps: wgpu::Buffer,
    light: wgpu::Buffer,
    trace: wgpu::BindGroup,
    views: [wgpu::TextureView; 2],
    /// Display bindings reading view 0 or 1, one per filter level.
    display: Vec<wgpu::BindGroup>,
}

type Built = (u64, Result<World, String>, Meshes);

pub(crate) struct PathTracer {
    trace: wgpu::ComputePipeline,
    scene_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    display_layout: wgpu::BindGroupLayout,
    split: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    present: wgpu::RenderPipeline,
    frame: wgpu::Buffer,
    levels: Vec<wgpu::Buffer>,
    meshes: Meshes,
    worker: Option<(u64, mpsc::Receiver<Built>)>,
    /// Geometry that `loaded` or the error belongs to.
    key: Option<u64>,
    loaded: Option<Loaded>,
    error: Option<String>,
    targets: Option<Targets>,
    /// Everything but the counters of the last frame.
    shown: Option<(Frame, Vec<Lamp>)>,
    bounces: u32,
    /// Complete passes over the picture, next row and rows per frame.
    samples: u32,
    row: u32,
    rows: u32,
    restarts: u32,
    clock: Option<Instant>,
}

pub(crate) fn supported(device: &wgpu::Device) -> bool {
    let l = device.limits();
    l.max_storage_buffers_per_shader_stage >= 7
        && l.max_compute_workgroup_size_x >= 8
        && l.max_compute_invocations_per_workgroup >= 64
        && l.max_texture_array_layers >= 256
        && l.max_texture_dimension_2d >= CLASSES[0]
}

fn fits(device: &wgpu::Device, bytes: usize) -> bool {
    bytes as u64 <= device.limits().max_storage_buffer_binding_size
}

/// Meshes that the tracer sees, and a fingerprint of them.
fn collect(
    scene: &Scene,
    root: &Path,
    epoch: u64,
    visible: impl Fn(u64) -> bool,
    world: impl Fn(u64) -> Mat4,
) -> (Vec<Instance>, u64) {
    let mut hash = std::hash::DefaultHasher::new();
    epoch.hash(&mut hash);
    let mut out = Vec::new();
    for e in &scene.entities {
        let water = e.tag.eq_ignore_ascii_case("water");
        if !(e.has_mesh_renderer || water)
            || e.opacity <= 0.0
            || e.tag.eq_ignore_ascii_case("IrradianceVolume")
            || crate::scene_transport_bridge::is_proxy(e)
            || !visible(e.id)
        {
            continue;
        }
        let path = e.mesh_path.as_deref().map(str::trim);
        let shape = match path.filter(|p| !p.is_empty() && !water) {
            Some(p) => Shape::Model(root.join(p)),
            None => Shape::Cube,
        };
        let mut i = Instance {
            shape,
            world: world(e.id),
            color: Vec3::from(e.color),
            roughness: e.roughness.clamp(0.04, 1.0),
            metallic: e.metallic.clamp(0.0, 1.0),
            opacity: e.opacity.clamp(0.0, 1.0),
        };
        if water {
            (i.color, i.roughness, i.metallic) = (Vec3::new(0.01, 0.03, 0.035), 0.06, 0.0);
        }
        if !i.world.is_finite() {
            continue;
        }
        match &i.shape {
            Shape::Cube => 0u8.hash(&mut hash),
            Shape::Model(p) => p.hash(&mut hash),
        }
        i.world.to_cols_array().map(f32::to_bits).hash(&mut hash);
        let look = [
            i.color.x,
            i.color.y,
            i.color.z,
            i.roughness,
            i.metallic,
            i.opacity,
        ];
        look.map(f32::to_bits).hash(&mut hash);
        out.push(i);
    }
    (out, hash.finish())
}

fn lamps(scene: &Scene, visible: impl Fn(u64) -> bool, world: impl Fn(u64) -> Mat4) -> Vec<Lamp> {
    let lit = scene
        .entities
        .iter()
        .filter_map(|e| Some((e.id, e.light.as_ref()?)));
    lit.filter(|(id, l)| l.kind != LightKind::Directional && l.intensity > 0.0 && visible(*id))
        .take(MAX_LAMPS)
        .map(|(id, l)| {
            let m = world(id);
            let power = Vec3::from(l.color).max(Vec3::ZERO) * l.intensity;
            let spot = l.kind == LightKind::Spot;
            let axis = m.transform_vector3(Vec3::NEG_Z).normalize_or(Vec3::NEG_Y);
            Lamp {
                position: m.w_axis.truncate().extend(l.range.max(0.1)).to_array(),
                power: power.extend(f32::from(u8::from(spot))).to_array(),
                axis: axis.extend(0.0).to_array(),
            }
        })
        .collect()
}

/// The scene without everything the tracer draws itself. It still has the camera, the sky and
/// the post-processing, so the rest of the frame treats the traced picture like any other.
pub(crate) fn stage(scene: &Scene) -> Scene {
    const KEPT: [&str; 10] = [
        "AutoExposure",
        "Auto Exposure",
        "Bloom",
        "LensFlare",
        "Lens Flare",
        "ContrastSharpen",
        "Contrast Sharpen",
        "FastApproximateAA",
        "Fast Approximate AA",
        "PostProcess",
    ];
    let kept = |name: &str| KEPT.iter().any(|k| k.eq_ignore_ascii_case(name));
    let mut out = scene.clone();
    out.forest = None;
    for e in &mut out.entities {
        e.has_mesh_renderer = false;
        e.light = None;
        e.falling_leaves = None;
        e.extra_components.retain(|c| kept(c));
        if !kept(&e.tag) {
            e.tag.clear();
        }
    }
    out
}

impl PathTracer {
    pub fn new(device: &wgpu::Device) -> Self {
        use wgpu::{BindingType as B, ShaderStages as S};
        let buffer = |binding, stage, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stage,
            ty: B::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding, stage, dimension, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: stage,
            ty: B::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: dimension,
                multisampled: false,
            },
            count: None,
        };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let storage = |read_only| wgpu::BufferBindingType::Storage { read_only };
        let mut entries = vec![buffer(0, S::COMPUTE, wgpu::BufferBindingType::Uniform)];
        entries.extend((1..=7).map(|i| buffer(i, S::COMPUTE, storage(i < 6))));
        let scene_layout = layout("Path tracing scene", &entries);
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: S::COMPUTE,
            ty: B::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        }];
        let array = wgpu::TextureViewDimension::D2Array;
        entries.extend((1..=6).map(|i| texture(i, S::COMPUTE, array, true)));
        let texture_layout = layout("Path tracing textures", &entries);
        let display_layout = layout(
            "Path tracing display",
            &[
                buffer(0, S::FRAGMENT, wgpu::BufferBindingType::Uniform),
                buffer(1, S::FRAGMENT, storage(true)),
                buffer(2, S::FRAGMENT, storage(true)),
                texture(3, S::FRAGMENT, wgpu::TextureViewDimension::D2, false),
                buffer(4, S::FRAGMENT, wgpu::BufferBindingType::Uniform),
            ],
        );
        let module = |label, source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let pipeline_layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Path tracing"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let trace = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Path tracing"),
            layout: Some(&pipeline_layout(&[
                Some(&scene_layout),
                Some(&texture_layout),
            ])),
            module: &module("Path tracing", TRACE),
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let display = module("Path tracing display", DISPLAY);
        let display_pipeline = pipeline_layout(&[Some(&display_layout)]);
        let fullscreen = |entry, depth: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Path tracing display"),
                layout: Some(&display_pipeline),
                vertex: wgpu::VertexState {
                    module: &display,
                    entry_point: Some("full"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &display,
                    entry_point: Some(entry),
                    targets: &[Some(HDR.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: depth.then(|| wgpu::DepthStencilState {
                    format: crate::DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let uniform = |size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Path tracing frame"),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let levels = FILTER.map(|step| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Path tracing filter"),
                contents: bytemuck::bytes_of(&[step, 0, 0, 0]),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        });
        Self {
            split: fullscreen("split", false),
            smooth: fullscreen("smooth_light", false),
            present: fullscreen("present", true),
            frame: uniform(std::mem::size_of::<Frame>() as u64),
            levels: levels.into(),
            trace,
            scene_layout,
            texture_layout,
            display_layout,
            meshes: Meshes::new(),
            worker: None,
            key: None,
            loaded: None,
            error: None,
            targets: None,
            shown: None,
            bounces: 6,
            samples: 0,
            row: 0,
            rows: 0,
            restarts: 0,
            clock: None,
        }
    }

    pub fn status(&self) -> PathStatus {
        if let Some(e) = &self.error {
            return PathStatus::Unavailable(e.clone());
        }
        match &self.loaded {
            Some(l) if self.worker.is_none() => PathStatus::Tracing {
                samples: self.samples,
                triangles: l.triangles,
            },
            _ => PathStatus::Building,
        }
    }

    pub fn set_bounces(&mut self, bounces: u32) {
        self.bounces = bounces.clamp(0, 16);
    }

    /// Brings the triangles up to date. Returns whether the scene can be traced now.
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        root: &Path,
        epoch: u64,
        wait: bool,
        visible: impl Fn(u64) -> bool,
        world: impl Fn(u64) -> Mat4,
    ) -> bool {
        let (instances, key) = collect(scene, root, epoch, visible, world);
        if self.key != Some(key) && self.worker.as_ref().is_none_or(|w| w.0 != key) {
            let busy = self.worker.is_some() && !wait;
            if !busy {
                self.start(key, instances, wait);
            }
        }
        if let Some((_, results)) = &self.worker {
            let built = if wait {
                results.recv().ok()
            } else {
                match results.try_recv() {
                    Ok(b) => Some(b),
                    Err(mpsc::TryRecvError::Empty) => return false,
                    Err(mpsc::TryRecvError::Disconnected) => None,
                }
            };
            self.worker = None;
            self.finish(device, queue, built, key);
        }
        self.key == Some(key) && self.loaded.is_some()
    }

    fn start(&mut self, key: u64, instances: Vec<Instance>, wait: bool) {
        let (send, results) = mpsc::channel();
        let mut meshes = std::mem::take(&mut self.meshes);
        let triangles = instances.iter().map(|i| match &i.shape {
            Shape::Cube => 12,
            Shape::Model(p) => match meshes.get(p) {
                Some(m) => m.as_ref().map_or(0, |m| m.indices.len() / 3),
                None => usize::MAX / instances.len().max(1),
            },
        });
        let small = triangles.sum::<usize>() <= IMMEDIATE_TRIANGLES;
        let work = move || {
            let used = |p: &std::path::PathBuf| {
                instances
                    .iter()
                    .any(|i| matches!(&i.shape, Shape::Model(q) if q == p))
            };
            meshes.retain(|p, _| used(p));
            let world = world::build(&instances, &mut meshes);
            // The renderer may be gone by now.
            let _ = send.send((key, world, meshes));
        };
        if small || wait {
            work();
        } else {
            std::thread::spawn(work);
        }
        self.worker = Some((key, results));
    }

    fn finish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        built: Option<Built>,
        wanted: u64,
    ) {
        self.shown = None;
        self.targets = None;
        self.loaded = None;
        self.error = None;
        let Some((key, world, meshes)) = built else {
            self.key = Some(wanted);
            self.error = Some("the scene could not be prepared".into());
            return;
        };
        self.key = Some(key);
        self.meshes = meshes;
        match world {
            Ok(w) if w.triangles.is_empty() => {
                self.error = Some("the scene has no meshes".into());
            }
            Ok(w) if !fits(device, w.nodes.len() * std::mem::size_of::<bvh::Node>()) => {
                self.error = Some("the scene has too many triangles".into());
            }
            Ok(w) => self.loaded = Some(self.upload(device, queue, &w)),
            Err(e) => self.error = Some(e),
        }
    }

    fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue, w: &World) -> Loaded {
        let storage = |label, contents| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: wgpu::BufferUsages::STORAGE,
            })
        };
        let views: Vec<_> = [(&w.color, true), (&w.surface, false)]
            .into_iter()
            .flat_map(|(layers, srgb)| {
                layers.iter().zip(CLASSES).map(move |(l, edge)| {
                    let empty = [255; 4];
                    let (edge, count, data) = match l.count {
                        0 => (1, 1, &empty[..]),
                        n => (edge, n, &l.data[..]),
                    };
                    let texture = device.create_texture_with_data(
                        queue,
                        &wgpu::TextureDescriptor {
                            label: Some("Path tracing texture layers"),
                            size: wgpu::Extent3d {
                                width: edge,
                                height: edge,
                                depth_or_array_layers: count,
                            },
                            mip_level_count: edge.ilog2() + 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: if srgb {
                                wgpu::TextureFormat::Rgba8UnormSrgb
                            } else {
                                wgpu::TextureFormat::Rgba8Unorm
                            },
                            usage: wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        },
                        wgpu::util::TextureDataOrder::LayerMajor,
                        data,
                    );
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    })
                })
            })
            .collect();
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Sampler(&sampler),
        }];
        entries.extend((1..).zip(&views).map(|(binding, v)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(v),
        }));
        Loaded {
            buffers: [
                storage("Path tracing nodes", bytemuck::cast_slice(&w.nodes)),
                storage("Path tracing triangles", bytemuck::cast_slice(&w.triangles)),
                storage("Path tracing shading", bytemuck::cast_slice(&w.shading)),
                storage("Path tracing materials", bytemuck::cast_slice(&w.materials)),
            ],
            textures: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Path tracing textures"),
                layout: &self.texture_layout,
                entries: &entries,
            }),
            triangles: w.triangles.len(),
        }
    }

    fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        let Some(loaded) = &self.loaded else { return };
        let pixels = u64::from(size[0]) * u64::from(size[1]);
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE;
        let clear = storage | wgpu::BufferUsages::COPY_DST;
        let light = buffer("Path tracing samples", pixels * 16, clear);
        let guides = buffer("Path tracing guides", pixels * 16, storage);
        let lamps = buffer(
            "Path tracing lamps",
            (MAX_LAMPS * std::mem::size_of::<Lamp>()) as u64,
            storage | wgpu::BufferUsages::COPY_DST,
        );
        let all = [&self.frame]
            .into_iter()
            .chain(&loaded.buffers)
            .chain([&lamps, &light, &guides]);
        let entries: Vec<_> = (0..)
            .zip(all)
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        let trace = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Path tracing scene"),
            layout: &self.scene_layout,
            entries: &entries,
        });
        let views = [0, 1].map(|_| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Path tracing filter"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            texture.create_view(&Default::default())
        });
        // Level k reads view k % 2. The first pass writes view 0 and reads nothing of view 1.
        let levels = self.levels.iter().chain(&self.levels[..1]).enumerate();
        let mut display: Vec<_> = levels
            .map(|(k, level)| self.display(device, [&light, &guides, level], &views[k % 2]))
            .collect();
        display.push(self.display(device, [&light, &guides, &self.levels[0]], &views[1]));
        self.targets = Some(Targets {
            size,
            lamps,
            light,
            trace,
            views,
            display,
        });
    }

    fn display(
        &self,
        device: &wgpu::Device,
        [light, guides, level]: [&wgpu::Buffer; 3],
        previous: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let bind = |binding, b: &'_ wgpu::Buffer| (binding, b.clone());
        let buffers = [
            bind(0, &self.frame),
            bind(1, light),
            bind(2, guides),
            bind(4, level),
        ];
        let mut entries: Vec<_> = buffers
            .iter()
            .map(|(binding, b)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: b.as_entire_binding(),
            })
            .collect();
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(previous),
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Path tracing display"),
            layout: &self.display_layout,
            entries: &entries,
        })
    }

    /// Traces the next part of the picture. Call after a successful [`Self::load`]. Returns
    /// whether there are enough samples to show.
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &View<'_>,
        visible: impl Fn(u64) -> bool,
        world: impl Fn(u64) -> Mat4,
    ) -> bool {
        let [w, h] = view.size.map(|v| v.max(1));
        let scene = view.scene;
        let lamps = lamps(scene, visible, world);
        let rgb = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
        let mut frame = Frame {
            view_proj: view.view_proj.to_cols_array_2d(),
            inv_view_proj: view.view_proj.inverse().to_cols_array_2d(),
            eye: view
                .eye
                .extend(2.0 * (view.fov_y * 0.5).tan() / h as f32)
                .to_array(),
            sun_dir: scene
                .sun_direction
                .normalize_or(Vec3::NEG_Y)
                .extend(view.sun_radius)
                .to_array(),
            sun_color: rgb(scene.sun_color, 1.0 - scene.clear_air.clamp(0.0, 1.0)),
            ambient: rgb(scene.ambient_color, 0.0),
            sky: rgb(scene.sky_color, 0.0),
            size: [w, h, 0, 0],
            run: [0, self.bounces, lamps.len() as u32, 0],
        };
        if !fits(device, w as usize * h as usize * 16) {
            // More than 4K. Ordinary shading has no such limit.
            self.targets = None;
            self.shown = None;
            return false;
        }
        if self.targets.as_ref().is_none_or(|t| t.size != [w, h]) {
            self.resize(device, [w, h]);
            self.shown = None;
        }
        let Some(targets) = &self.targets else {
            return false;
        };
        let same = self
            .shown
            .as_ref()
            .is_some_and(|s| s.0 == frame && s.1 == lamps);
        let now = Instant::now();
        let elapsed = self.clock.replace(now).map(|t| (now - t).as_secs_f32());
        if !same {
            // Trace nothing yet: a moving camera would throw it away.
            self.shown = Some((frame, lamps.clone()));
            (self.samples, self.row) = (0, 0);
            self.restarts = self.restarts.wrapping_add(1);
            encoder.clear_buffer(&targets.light, 0, None);
            if !lamps.is_empty() {
                queue.write_buffer(&targets.lamps, 0, bytemuck::cast_slice(&lamps));
            }
            queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
            return false;
        }
        // Follow the speed of the GPU: a frame must stay short even on a slow one.
        if self.rows == 0 {
            self.rows = h / 16;
        } else if let Some(t) = elapsed {
            let target = TARGET_SECONDS[usize::from(self.samples < PRESENTABLE)];
            let change = (target / t.max(1e-3)).clamp(0.5, 1.5);
            self.rows = (self.rows as f32 * change) as u32;
        }
        self.rows = self
            .rows
            .clamp(8, h.next_multiple_of(8))
            .next_multiple_of(8);
        let end = (self.row + self.rows).min(h);
        frame.size[2..].copy_from_slice(&[self.row, end]);
        frame.run[0] = self
            .samples
            .wrapping_add(self.restarts.wrapping_mul(0x9e37_79b9));
        let rows = end - self.row;
        self.row = end;
        if end == h {
            self.row = 0;
            self.samples += 1;
        }
        queue.write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Path tracing"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.trace);
        pass.set_bind_group(0, &targets.trace, &[]);
        pass.set_bind_group(1, &self.loaded.as_ref().unwrap().textures, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), rows.div_ceil(8), 1);
        self.samples >= PRESENTABLE
    }

    /// Replaces the HDR picture and its depth with the samples so far.
    pub fn compose(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
    ) {
        let Some(t) = &self.targets else { return };
        let mut draw = |pipeline, group: &wgpu::BindGroup, view, depth: Option<_>| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Path tracing display"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: depth.map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        draw(&self.split, t.display.last().unwrap(), &t.views[0], None);
        let levels = if self.samples < CLEAN {
            FILTER.len()
        } else {
            0
        };
        for k in 0..levels {
            draw(&self.smooth, &t.display[k], &t.views[(k + 1) % 2], None);
        }
        // An even number of filter passes ends in the view that they started from.
        draw(&self.present, &t.display[levels], color, Some(depth));
    }
}

#[cfg(test)]
mod tests;
