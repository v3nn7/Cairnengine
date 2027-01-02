#[path = "contact_visibility.rs"]
mod contact_visibility;

use anyhow::Result;
use cairn_scene::{FlyCamera, Scene};

use std::collections::HashMap;
use std::path::Path;
use wgpu::util::DeviceExt;

use crate::camera_uniform::{CameraUniform, ShadingMode};
use crate::depth::DepthTexture;
use crate::gltf_import::import_gltf_file;
use crate::mesh::{InstanceRaw, Vertex, unit_cube_geometry};
pub use crate::scene_cascades::SunShadowSubmission;

/// Reads back a 2D `COPY_SRC` texture into tightly packed `width * height * 4` bytes.
pub fn readback_texture_rgba(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let unpadded_bytes_per_row = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
    let buffer_size = (padded_bytes_per_row * height) as u64;

    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Cairn Readback Buffer"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("Cairn Readback Encoder"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let _ = rx.recv();

    let mut out = Vec::with_capacity((unpadded_bytes_per_row * height) as usize);
    if let Ok(data) = slice.get_mapped_range() {
        for row in 0..height as usize {
            let start = row * padded_bytes_per_row as usize;
            let end = start + unpadded_bytes_per_row as usize;
            out.extend_from_slice(&data[start..end]);
        }
    }
    staging.unmap();
    out
}

/// Offscreen color + depth render target used by Cairn Editor's 3D Viewport.
pub struct OffscreenTarget {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub depth: DepthTexture,
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
}

impl OffscreenTarget {
    pub fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cairn Offscreen Viewport Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = DepthTexture::new(device, width, height, "Cairn Offscreen Depth");

        Self {
            texture,
            view,
            depth,
            width,
            height,
            format,
        }
    }

    pub fn resize_if_needed(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return false;
        }
        *self = Self::new(device, width, height, self.format);
        true
    }

    /// Reads back the rendered 2D texture as tightly packed `width * height * 4` bytes.
    pub fn readback_bytes(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Vec<u8> {
        let unpadded_bytes_per_row = self.width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;
        let buffer_size = (padded_bytes_per_row * self.height) as u64;

        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn Offscreen Readback Buffer"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Cairn Offscreen Readback Encoder"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let _ = rx.recv();

        let mut out = Vec::with_capacity((unpadded_bytes_per_row * self.height) as usize);
        if let Ok(data) = slice.get_mapped_range() {
            for row in 0..self.height as usize {
                let start = row * padded_bytes_per_row as usize;
                let end = start + unpadded_bytes_per_row as usize;
                out.extend_from_slice(&data[start..end]);
            }
        }
        staging.unmap();
        out
    }
}

/// Share of bounced light in the ambient light of scenes that do not set `bounce_light`.
pub const DEFAULT_BOUNCE_LIGHT: f32 = 0.28;

#[path = "scene_stands.rs"]
mod scene_stands;
/// Forward 3D scene renderer capable of targeting either a swapchain surface or an offscreen texture.
#[path = "scene_streams.rs"]
mod scene_streams;
pub struct SceneRenderer {
    texture_streams: Option<scene_streams::Streams>,
    stands: Option<scene_stands::Stands>,
    forest: Option<crate::forest::Forest>,
    sky_pipeline: wgpu::RenderPipeline,
    native_sky: bool,
    sky_reload: crate::next_49_shader_reload::ShaderReload<(
        wgpu::RenderPipeline,
        Option<wgpu::RenderPipeline>,
    )>,
    sky_layout: wgpu::PipelineLayout,
    sky_revision: u64,
    shadow_pipeline: wgpu::RenderPipeline,
    cutout_shadow_pipeline: wgpu::RenderPipeline,
    /// Depth of whole surfaces and of alpha cutouts, drawn before costly lighting.
    depth_pipelines: [wgpu::RenderPipeline; 2],
    known_depth_pipeline: wgpu::RenderPipeline,
    pipeline: wgpu::RenderPipeline,
    blend_pipeline: Option<wgpu::RenderPipeline>,
    grid_pipeline: wgpu::RenderPipeline,
    post_fx: crate::experimental_postfx::PostFx,
    exposure_ev: f32,
    spatial_aa: f32,
    spatial_aa_mode_override: Option<crate::experimental_postfx::SpatialAaMode>,
    contrast_sharpen_override: Option<f32>,
    water_pipelines: crate::experimental_water::WaterPipelines,
    water: Option<(
        wgpu::Texture,
        wgpu::TextureView,
        crate::experimental_water::WaterPass,
    )>,
    water_started: std::time::Instant,
    water_time_override: Option<f64>,
    river_wakes: bool,
    river_current: bool,
    river_parallax: bool,
    rain_particles: bool,
    river_spray: bool,
    forest_bounce: bool,
    forest_leaf_shadows: bool,
    forest_performance: bool,
    forest_leaf_transmission: bool,
    forest_lamp_transmission: bool,
    contact: contact_visibility::ContactPass,
    contact_enabled: bool,
    neural_occlusion: Option<bool>,
    direct_contact_override: Option<bool>,
    lod_worker: Option<crate::scene_lods::Cook>,
    lod_view: crate::next_02_mesh_lod::LodView,
    scene_frame_cache: cairn_scene::scene_graph_eval::SceneFrameCache,
    lod_clock: std::time::Instant,
    adapter: Option<wgpu::Adapter>,
    gpu_cull: Option<crate::next_01_gpu_cull::GpuCull>,
    particles: Option<crate::next_10_gpu_particles::GpuParticles>,
    particle_ids: Vec<u64>,
    particle_time: Option<f64>,
    profiler: Option<crate::next_47_gpu_timestamps::GpuPassProfiler>,
    profile_index: u64,
    last_irradiance_weight: f32,
    capture_pool: Option<crate::next_56_transient_resources::TransientResources>,
    decals: Option<SceneDecals>,
    terrain_material: Option<crate::scene_terrain_material::Surface>,
    show_grid: bool,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    tiled_lights: crate::tiled_lights::TiledLights,
    dummy_atlas: Option<crate::next_52_reflection_probes::ProbeAtlas>,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    materials: crate::gltf_textures::Materials,
    cube_uv: wgpu::Buffer,
    project_root: std::path::PathBuf,
    mesh_cache: HashMap<String, Option<GpuMesh>>,
    /// Imported models kept for work on the CPU, filled on demand.
    cpu_meshes: HashMap<String, Option<std::sync::Arc<crate::gltf_import::ImportedMesh>>>,
    /// Triangles of models for height maps, without their textures.
    shapes: HashMap<String, std::sync::Arc<crate::gltf_import::ImportedMesh>>,
    target_format: wgpu::TextureFormat,
    path_tracer: Option<Box<crate::path_tracer::PathTracer>>,
    /// The current frame shows the traced picture instead of drawing meshes.
    path_frame: bool,
    snow_caps: Option<crate::snow_caps::SnowCaps>,
    snow_physics: Option<crate::cairn_physics::CairnPhysics>,
    /// The scene of this frame already contains its snow.
    snow_frame: bool,
    /// The camera without the jitter of temporal antialiasing.
    steady_camera: (wgpu::Buffer, wgpu::BindGroup),
    temporal_phase: u32,
    /// Frames since the tracer was last needed.
    path_idle: u32,
    path_bounces: u32,
    path_samples: u32,
    falling_leaves: Option<crate::falling_leaves::FallingLeaves>,
    /// Terrain heights of one leaf box, reused while objects move over it.
    leaf_ground: HashMap<u64, crate::falling_leaves::Ground>,
    covers: crate::cover::Covers,
    transport: Option<crate::scene_transport_runtime::SceneTransportRuntime>,
    paged: Option<crate::scene_paged_transport::Paged>,
    snapshot_enabled: bool,
    asset_epoch: u64,
    /// Changes only when all models load again, so levels on their way stay welcome.
    lod_epoch: u64,
    offline_probes: bool,
    sun_angular_radius: f32,
    transport_strength: f32,
    skins: HashMap<String, Option<crate::scene_skin::SceneSkin>>,
    skin_pipeline: Option<crate::next_23_gpu_skin::SkinPipeline>,
    pose_time: Option<f64>,
    local_shadows: Option<crate::next_51_local_light_shadow::LocalShadows>,
    local_shadow_maps_enabled: bool,
    temporal: Option<crate::next_08_temporal_aa::TemporalAa>,
    temporal_enabled: bool,
    meter: Option<crate::next_09_auto_exposure::AutoExposure>,
    meter_enabled: bool,
    meter_key: Option<(String, glam::Vec3, glam::Vec3)>,
    meter_clock: std::time::Instant,
    bloom: Option<crate::next_55_hdr_bloom::HdrBloom>,
    bloom_settings: Option<crate::next_55_hdr_bloom::Settings>,
    volume_vignette: Option<crate::volume_vignette::VignettePass>,
    lens_post: Option<crate::lens_post::LensPost>,
    lens_history: crate::lens_post::ViewHistory,
    volume_post_enabled: bool,
    grain_frame: u32,
    lens_flare: Option<crate::lens_flare::LensFlarePass>,
    lens_flare_settings: Option<crate::lens_flare::Settings>,
    volume_lights: Option<crate::next_53_volumetric_lights::VolumePass>,
    volume_enabled: bool,
    probe_group: Option<(u64, wgpu::BindGroup)>,
    probe_supported: bool,
    probes_enabled: bool,
    planar_enabled: bool,
    capture_mesh: wgpu::RenderPipeline,
    capture_layout: wgpu::BindGroupLayout,
    world_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    planar_surface: Option<crate::scene_reflections::Surface>,
    plane_mirror: Option<crate::scene_mirror::Mirror>,
    previous_eye: Option<(glam::Vec3, glam::Vec3)>,
    previous_scene: String,
    cascades: crate::scene_cascades::SceneCascades,
    clouds: Option<crate::next_04_cloud_volume::CloudVolumePass>,
    cloud_quality: crate::next_04_cloud_volume::CloudQuality,
    /// The last pipeline needs the depth of the scene in the buffer.
    ssr: Option<(
        crate::next_07_screen_reflect::ScreenReflectPass,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
    )>,
    ssr_settings: crate::ssr::SsrSettings,
}

struct SceneDecals {
    layout: wgpu::BindGroupLayout,
    color: wgpu::RenderPipeline,
    mrt: Option<wgpu::RenderPipeline>,
    maps: Option<crate::next_54_pbr_decals::DecalMaps>,
    binding: Option<(
        wgpu::TextureView,
        Vec<crate::next_54_pbr_decals::PbrDecal>,
        crate::next_54_pbr_decals::DecalBinding,
    )>,
}
impl SceneDecals {
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        signal: &wgpu::TextureView,
        scene: &Scene,
    ) -> bool {
        use crate::next_54_pbr_decals::{DecalBinding, DecalMaps, MAX_DECALS, Stamp};
        let mut stamps = Vec::new();
        for e in &scene.entities {
            if e.has_mesh_renderer {
                continue;
            }
            let (kind, right) = match e.tag.as_str() {
                "Decal.BootLeft" => (Stamp::BootPrint, false),
                "Decal.BootRight" => (Stamp::BootPrint, true),
                "Decal.Mud" => (Stamp::Mud, false),
                "Decal.Wear" => (Stamp::Wear, false),
                _ => continue,
            };
            if !scene.is_effectively_visible(e.id) {
                continue;
            }
            let world = scene.world_matrix(e.id);
            if !world.is_finite() || world.determinant().abs() < 1e-8 {
                continue;
            }
            let (scale, rotation, position) = world.to_scale_rotation_translation();
            let mut stamp = kind.project(crate::decal_system::DecalTransform {
                half_extents: scale.abs() * 0.5,
                rotation: rotation.normalize(),
                position,
            });
            stamp.mirror_u = right;
            stamps.push(stamp);
            if stamps.len() >= MAX_DECALS {
                break;
            }
        }
        if stamps.is_empty() {
            return false;
        }
        if let Some((old, prev, binding)) = &mut self.binding
            && old == signal
        {
            if *prev == stamps {
                return true;
            }
            if binding.update(queue, &stamps).is_ok() {
                *prev = stamps;
                return true;
            }
            return false;
        }
        let maps = self
            .maps
            .get_or_insert_with(|| DecalMaps::built_in(device, queue));
        self.binding = DecalBinding::new(device, &self.layout, signal, maps, &stamps)
            .ok()
            .map(|b| (signal.clone(), stamps, b));
        self.binding.is_some()
    }
}
struct GpuMesh {
    lod: Option<crate::next_02_mesh_lod::LodRanges>,
    snapshot: Option<crate::scene_transport_bridge::ModelSnapshot>,
    bounds: Option<(glam::Vec3, glam::Vec3)>,
    uv: wgpu::Buffer,
    bindings: Vec<wgpu::BindGroup>,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    parts: Vec<crate::gltf_import::MeshPart>,
    /// Model-space middle of each part, for depth sorting.
    centers: Vec<glam::Vec3>,
}

/// Texture coordinates and tangents, apart from the positions that depth passes read.
const fn uv_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![8 => Float32x2, 9 => Float32x4];
    wgpu::VertexBufferLayout {
        array_stride: 24,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRIBUTES,
    }
}

fn scene_sky_pipeline(
    device: &wgpu::Device,
    native_sky: bool,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    targets: &[Option<wgpu::ColorTargetState>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Cairn Sky Pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_sky"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_sky"),
            targets,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DepthTexture::FORMAT,
            depth_write_enabled: Some(false),
            // The built-in triangle emits z = w. When drawn last, the depth
            // test rejects covered pixels before atmospheric integration.
            depth_compare: Some(if native_sky {
                wgpu::CompareFunction::Equal
            } else {
                wgpu::CompareFunction::Always
            }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl SceneRenderer {
    pub fn forest_stats(&self) -> Option<crate::forest::ForestStats> {
        self.forest.as_ref().map(|f| f.stats)
    }
    /// Allocated forward light capacity, including the four shadow-capable slots.
    pub fn dynamic_light_capacity(&self) -> usize {
        self.tiled_lights.capacity()
    }

    /// Extra light references across all cells before and after shape culling.
    /// Returns None when the main view directly traverses page masks.
    pub fn dynamic_light_cell_counts(&self) -> Option<(usize, usize)> {
        self.tiled_lights.cell_counts()
    }

    /// Compare compact lists with direct mask traversal on the next frame.
    /// This does not change the number of lights, their order or their ranges.
    pub fn set_dynamic_light_lists(&mut self, enabled: bool) {
        self.tiled_lights.use_lists = enabled;
    }

    /// Creates a `SceneRenderer` configured for `Rgba8UnormSrgb` headless offscreen rendering.
    pub fn new_headless(device: &wgpu::Device) -> Self {
        Self::new(device, wgpu::TextureFormat::Rgba8UnormSrgb)
    }

    /// Fix wave time for an offline comparison, or pass None for the continuously animated surface.
    pub fn set_water_time(&mut self, time: Option<f64>) {
        self.water_time_override = time.filter(|t| t.is_finite());
    }

    /// Toggle local ripples and foam from rocks on generated rivers.
    pub fn set_river_wakes(&mut self, enabled: bool) {
        self.river_wakes = enabled;
    }

    /// Use the bed-derived velocity field for the generated woodland river.
    pub fn set_river_current(&mut self, enabled: bool) {
        self.river_current = enabled;
    }

    /// Use the reflected scene depth to locate the river's rippled reflections.
    pub fn set_river_parallax(&mut self, enabled: bool) {
        self.river_parallax = enabled;
    }

    /// Toggle visible drops without changing cloud cover, wet surfaces or waves.
    pub fn set_rain_particles(&mut self, enabled: bool) {
        self.rain_particles = enabled;
    }

    /// Toggle droplets at the impact sites of river ripples.
    pub fn set_river_spray(&mut self, enabled: bool) {
        self.river_spray = enabled;
    }

    /// Gather nearby ground and canopy light for generated woodland.
    pub fn set_forest_bounce(&mut self, enabled: bool) {
        self.forest_bounce = enabled;
    }

    /// Resolve nearby shoots in the first sun cascade when its texels
    /// are fine enough. Coarse foliage still casts shadows when disabled.
    pub fn set_forest_leaf_shadows(&mut self, enabled: bool) {
        self.forest_leaf_shadows = enabled;
    }

    /// Match forest geometry to shadow and reflection resolution and
    /// simplify grass bends at 8–14.5 m outside telephoto views.
    /// Enabled by default. Disable to compare the original detail levels.
    pub fn set_forest_performance(&mut self, enabled: bool) {
        self.forest_performance = enabled;
    }

    /// Compare directional canopy transmission with the original wrapped leaf shading.
    pub fn set_forest_leaf_transmission(&mut self, enabled: bool) {
        self.forest_leaf_transmission = enabled;
    }

    /// Isolate the backlit contribution from point and spot lights on foliage.
    pub fn set_forest_lamp_transmission(&mut self, enabled: bool) {
        self.forest_lamp_transmission = enabled;
    }

    /// Angular half-radius of the single directional emitter in degrees.
    /// Earth daylight is approximately 0.266 degrees; zero gives hard shadows.
    pub fn set_sun_angular_radius(&mut self, degrees: f32) {
        if degrees.is_finite() {
            self.sun_angular_radius = degrees.clamp(0.0, 5.0).to_radians();
        }
    }

    /// Blend measured static indirect light into the artist's original ambient
    /// lighting. Zero disables the bake. A small default keeps clean daylight.
    pub fn set_local_diffuse_strength(&mut self, value: f32) {
        if value.is_finite() {
            self.transport_strength = value.clamp(0.0, 1.0);
        }
    }

    /// Preferred spacing in metres for the opt-in fixed IrradianceVolume.
    /// The default is 2 m. An explicit 1 m preference gives small volumes more
    /// detail within the same GPU allocation, but requires more frames to bake.
    /// Oversized volumes automatically coarsen; streamed pages are unchanged.
    pub fn set_local_diffuse_spacing(&mut self, metres: f32) -> bool {
        if let Some(runtime) = &mut self.transport {
            runtime.set_probe_spacing(metres);
            true
        } else {
            false
        }
    }

    /// Optional first-hit reflection of the sky on diffuse surfaces in the
    /// fixed IrradianceVolume. Disabled by default; budgeted CPU probes use
    /// at most one extra visibility query per diffuse primary hit.
    /// Streamed pages and direct lighting are unchanged.
    pub fn set_local_diffuse_sky_bounce(&mut self, enabled: bool) -> bool {
        if let Some(runtime) = &mut self.transport {
            runtime.set_sky_diffuse_bounce(enabled);
            true
        } else {
            false
        }
    }

    /// Enable temporally accumulated opaque samples in continuous, grid-free
    /// views. Screenshots, debug modes and transparent water keep spatial AA.
    pub fn set_temporal_aa(&mut self, enabled: bool) {
        self.temporal_enabled = enabled;
        if !enabled {
            self.temporal = None;
            self.previous_eye = None;
        }
    }

    pub fn set_volumetric_lights(&mut self, on: bool) {
        self.volume_enabled = on;
        if !on {
            self.volume_lights = None;
        }
    }
    pub fn set_auto_exposure(&mut self, on: bool) {
        self.meter_enabled = on;
        if !on {
            self.meter = None;
            self.meter_key = None;
        }
    }
    /// Optionally enable directional lens optics; visible LensFlare scene markers also opt in.
    /// A zero-intensity override explicitly disables the effect for this view.
    pub fn set_lens_flare(&mut self, settings: Option<crate::lens_flare::Settings>) {
        self.lens_flare_settings = settings;
    }

    /// Turns authored post-process volumes on or off for this renderer.
    pub fn set_volume_post(&mut self, enabled: bool) {
        self.volume_post_enabled = enabled;
    }

    pub fn set_hdr_bloom(&mut self, s: Option<crate::next_55_hdr_bloom::Settings>) {
        self.bloom_settings = s;
        if s.is_none() {
            self.bloom = None;
        }
    }
    pub fn set_reflection_probes(&mut self, enabled: bool) {
        self.probes_enabled = enabled;
        if !enabled {
            self.probe_group = None;
        }
    }
    pub fn set_water_planar_reflection(&mut self, enabled: bool) {
        self.planar_enabled = enabled;
        if !enabled {
            self.planar_surface = None;
            self.water = None;
        }
    }
    pub fn set_local_light_shadows(&mut self, enabled: bool) {
        self.local_shadow_maps_enabled = enabled;
    }
    /// Diffuse source used by the last rendered view, not an estimate from scene tags.
    /// State of [`ShadingMode::PathTraced`].
    pub fn path_status(&self) -> crate::path_tracer::PathStatus {
        self.path_tracer
            .as_ref()
            .map_or(crate::path_tracer::PathStatus::Idle, |p| p.status())
    }

    /// Reflections of light between surfaces that [`ShadingMode::PathTraced`] follows.
    pub fn set_path_bounces(&mut self, bounces: u32) {
        self.path_bounces = bounces.clamp(1, 16);
    }

    pub fn path_bounces(&self) -> u32 {
        self.path_bounces
    }

    /// Samples per pixel of a path-traced still from [`Self::render_to_png`].
    pub fn set_path_samples(&mut self, samples: u32) {
        self.path_samples = samples.clamp(1, 65_536);
    }

    /// Traces a part of the picture. Returns what is left to draw around it, or `None` if the
    /// view has to keep ordinary shading for now.
    #[allow(clippy::too_many_arguments)]
    fn trace_paths(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        camera: &FlyCamera,
        scene: &Scene,
        wait: bool,
    ) -> Option<Scene> {
        if scene.forest.is_some() || !crate::path_tracer::supported(device) {
            self.path_tracer = None;
            return None;
        }
        let tracer = self
            .path_tracer
            .get_or_insert_with(|| Box::new(crate::path_tracer::PathTracer::new(device)));
        tracer.set_bounces(self.path_bounces);
        let mut cache = std::mem::take(&mut self.scene_frame_cache);
        let valid = cache.refresh(scene).is_ok();
        let visible = |id| match valid {
            true => cache.is_visible(id).unwrap_or(false),
            false => scene.is_effectively_visible(id),
        };
        let world = |id| match valid {
            true => cache.world_matrix(id).unwrap_or(glam::Mat4::IDENTITY),
            false => scene.world_matrix(id),
        };
        let root = &self.project_root;
        let epoch = self.asset_epoch;
        let ready = tracer.load(device, queue, scene, root, epoch, wait, visible, world);
        // Stills wait for their samples.
        let mut show = wait;
        if ready {
            let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
            let view = crate::path_tracer::View {
                scene,
                view_proj: camera.view_projection_matrix(aspect),
                eye: camera.position,
                fov_y: camera.fov_y_radians,
                size,
                sun_radius: self.sun_angular_radius,
            };
            show |= tracer.record(device, queue, encoder, &view, visible, world);
        }
        self.scene_frame_cache = cache;
        (ready && show).then(|| crate::path_tracer::stage(scene))
    }

    /// Collects the samples of a still, one short submission at a time. That keeps the desktop
    /// responsive and the driver patient.
    fn trace_still(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        camera: &FlyCamera,
        scene: &Scene,
    ) -> Result<()> {
        use crate::path_tracer::PathStatus::Tracing;
        loop {
            let mut encoder = device.create_command_encoder(&Default::default());
            let traced = self.trace_paths(device, queue, &mut encoder, size, camera, scene, true);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely())?;
            // The count belongs to this view only after the first call.
            let done = matches!(self.path_status(),
                Tracing { samples, .. } if samples >= self.path_samples);
            if done || traced.is_none() {
                return Ok(());
            }
        }
    }

    pub fn last_irradiance_source(&self) -> &'static str {
        if self.last_irradiance_weight > 0.0 {
            "Irradiance volume + ambient fallback"
        } else if self.last_irradiance_weight < 0.0 {
            "Streamed irradiance + ambient fallback"
        } else {
            "Ambient fallback (no active probe solution)"
        }
    }

    /// Compatibility query: main opaque pass only, including its legacy aggregate.
    pub fn opaque_pass_timing(&mut self) -> Option<crate::next_47_gpu_timestamps::ProfileSnapshot> {
        let mut snapshot = self.render_pass_timing()?;
        snapshot
            .timings
            .passes
            .retain(|p| p.name == "Cairn 3D Scene Pass");
        snapshot.timings.total_last_ms = snapshot.timings.passes.iter().map(|p| p.last_ms).sum();
        snapshot.timings.total_ema_ms = snapshot.timings.passes.iter().map(|p| p.ema_ms).sum();
        for p in &mut snapshot.timings.passes {
            p.share_of_frame = if p.ema_ms > 0.0 { 1.0 } else { 0.0 };
        }
        Some(snapshot)
    }

    /// Non-blocking timing of instrumented passes. Sum is not the whole GPU frame.
    pub fn render_pass_timing(&mut self) -> Option<crate::next_47_gpu_timestamps::ProfileSnapshot> {
        self.profiler.as_mut().map(|p| {
            p.poll();
            let mut snapshot = p.snapshot();
            // The timer retains history for passes that have gone away.
            // Only advertise work in the latest resolved frame. Keep the
            // pass history internally for when water comes back into view.
            snapshot.timings.passes.retain(|stat| {
                p.last_passes()
                    .iter()
                    .any(|sample| sample.pass == stat.pass)
            });
            snapshot
        })
    }
    pub fn capture_pool_stats(&self) -> Option<crate::next_56_transient_resources::Snapshot> {
        self.capture_pool.as_ref().map(|p| p.snapshot())
    }
    /// Enables optional native paths only when this is the adapter used to request the current device.
    pub fn probe_stream_progress(&self) -> Option<crate::next_06_probe_stream::Progress> {
        self.paged.as_ref().map(|p| p.progress())
    }
    pub fn material_streaming_stats(&self) -> Option<crate::next_03_texture_budget::Stats> {
        self.texture_streams.as_ref().map(|s| s.stats())
    }
    pub fn configure_adapter(&mut self, adapter: &wgpu::Adapter) {
        self.adapter = Some(adapter.clone());
        self.gpu_cull = None;
        self.particles = None;
        self.particle_time = None;
    }
    pub fn set_pose_time(&mut self, time: Option<f64>) {
        self.pose_time = time.filter(|x| x.is_finite());
    }
    pub fn set_cascade_shadows(&mut self, enabled: bool) {
        if self.cascades.enabled != enabled {
            self.cascades.invalidate_cache();
        }
        self.cascades.enabled = enabled;
    }

    /// The caller must take this ticket after recording the view and confirm
    /// it only after submitting that encoder, in order, on the owning queue.
    /// Callers that do not acknowledge submissions retain full CSM redraws.
    pub fn sun_shadow_submission_ticket(&self) -> Option<SunShadowSubmission> {
        self.cascades.pending_ticket()
    }

    pub fn confirm_sun_shadow_submission(&mut self, ticket: Option<SunShadowSubmission>) {
        self.cascades.confirm_submission(ticket);
    }

    /// Whether the last view reused the previously submitted sun depth atlas.
    pub fn last_sun_shadow_reused(&self) -> bool {
        self.cascades.reused()
    }
    pub fn set_cloud_quality(&mut self, quality: crate::next_04_cloud_volume::CloudQuality) {
        self.cloud_quality = quality;
        if quality == crate::next_04_cloud_volume::CloudQuality::Off {
            self.clouds = None;
        }
    }

    /// Set screen-space rough reflections; misses keep the
    /// environment solution. Unlit, wireframe and normal views always bypass it.
    pub fn set_screen_reflections(&mut self, settings: crate::ssr::SsrSettings) -> bool {
        if settings.validate().is_err() {
            return false;
        }
        self.ssr_settings = settings;
        true
    }

    /// Sets manual exposure in photographic stops. Zero is neutral; debug colors are unchanged.
    pub fn set_exposure_ev(&mut self, ev: f32) {
        self.exposure_ev = if ev.is_finite() {
            ev.clamp(-16.0, 16.0)
        } else {
            0.0
        };
    }

    /// Sets final spatial anti-aliasing strength. Zero is useful for raw shader comparisons.
    pub fn set_spatial_aa(&mut self, strength: f32) {
        self.spatial_aa = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Choose a spatial AA alternative independently of temporal AA. None
    /// returns control to authored Fast Approximate AA markers (default Tangent).
    pub fn set_spatial_aa_mode(&mut self, mode: Option<crate::experimental_postfx::SpatialAaMode>) {
        self.spatial_aa_mode_override = mode;
    }

    pub fn spatial_aa_mode_override(&self) -> Option<crate::experimental_postfx::SpatialAaMode> {
        self.spatial_aa_mode_override
    }

    /// A finite 0–1 CAS-like strength overrides authored Contrast Sharpen
    /// markers for this renderer. None returns control to scene authors.
    pub fn set_contrast_sharpen(&mut self, strength: Option<f32>) {
        self.contrast_sharpen_override = strength.map(|v| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        });
    }

    pub fn contrast_sharpen_override(&self) -> Option<f32> {
        self.contrast_sharpen_override
    }

    /// Enables half-resolution geometry contact shadows on indirect lighting.
    /// Disable on constrained GPUs to skip both the geometry and visibility passes.
    pub fn set_contact_occlusion(&mut self, enabled: bool) {
        self.contact_enabled = enabled;
    }

    /// Uses the NNAO network for contact occlusion. `None` follows the post-process volume.
    pub fn set_neural_occlusion(&mut self, enabled: Option<bool>) {
        self.neural_occlusion = enabled;
    }

    /// Optional direct-sun screen-space contact shadows; None respects authored
    /// Sun Contact Shadows markers and is OFF when no marker is present.
    /// Some(false) explicitly disables the direct layer, independently of AO.
    pub fn set_direct_contact_shadows(&mut self, enabled: Option<bool>) {
        self.direct_contact_override = enabled;
    }

    pub fn direct_contact_shadows_override(&self) -> Option<bool> {
        self.direct_contact_override
    }

    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let transport = crate::scene_transport_runtime::SceneTransportRuntime::new(device);
        let paged = transport
            .as_ref()
            .and_then(|_| crate::scene_paged_transport::Paged::new(device));
        let local_shadows = (device.limits().max_texture_dimension_2d >= 2048)
            .then(|| {
                crate::next_51_local_light_shadow::LocalShadows::new(
                    device,
                    crate::next_51_local_light_shadow::atlas_config(),
                )
                .ok()
            })
            .flatten();
        let dummy_probe = crate::scene_reflections::dummy(device);
        let source =
            crate::forward_source::runtime_source(transport.is_some(), local_shadows.is_some());
        let source = if let Some(p) = &paged {
            p.shader(source)
        } else {
            source
        };
        let source = if dummy_probe.is_some() {
            crate::next_52_reflection_probes::forward_variant(&source)
                .expect("forward reflection probe ABI")
        } else {
            source
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn 3D Scene Shader"),
            source: wgpu::ShaderSource::Wgsl(source.clone().into()),
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn Sky Shader"),
            source: wgpu::ShaderSource::Wgsl(crate::forward_source::sky_source().into()),
        });

        let camera_uniform = CameraUniform::from_camera_and_scene(
            &FlyCamera::default(),
            &Scene::default_demo(),
            16.0 / 9.0,
        );
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn Camera Uniform Buffer"),
            contents: bytemuck::cast_slice(&[camera_uniform]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Cairn Camera Bind Group Layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn Camera Bind Group"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });
        let steady_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn steady camera"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let steady_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn Camera Bind Group"),
            layout: &camera_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: steady_buffer.as_entire_binding(),
            }],
        });

        let sky_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cairn Sky/Shadow Pipeline Layout"),
            bind_group_layouts: &[Some(&camera_bind_group_layout)],
            immediate_size: 0,
        });

        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cairn Sun Shadow Map"),
            size: wgpu::Extent3d {
                width: 2048,
                height: 2048,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DepthTexture::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Cairn Shadow Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let cascades = crate::scene_cascades::SceneCascades::new(device, &camera_bind_group_layout);
        let mut shadow_layout = vec![
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ];
        shadow_layout.push(wgpu::BindGroupLayoutEntry {
            binding: crate::next_05_cascade_shadow::BINDING,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        if let Some(p) = &paged {
            shadow_layout.push(p.layout());
        }
        if dummy_probe.is_some() {
            shadow_layout.extend(crate::next_52_reflection_probes::layout_entries());
        }
        if local_shadows.is_some() {
            shadow_layout.extend(crate::next_51_local_light_shadow::layout_entries());
        }
        if transport.is_some() {
            shadow_layout.push(crate::experimental_transport::layout_entry());
        }
        let tiled_lights = crate::tiled_lights::TiledLights::new(device);
        shadow_layout.push(crate::tiled_lights::TiledLights::layout());
        let shadow_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Cairn Shadow and transport Bind Group Layout"),
                entries: &shadow_layout,
            });
        let mut shadow_entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&shadow_sampler),
            },
        ];
        shadow_entries.push(wgpu::BindGroupEntry {
            binding: crate::next_05_cascade_shadow::BINDING,
            resource: cascades.receiver.as_entire_binding(),
        });
        if let Some(p) = &paged {
            shadow_entries.push(p.entry());
        }
        if let Some(atlas) = &dummy_probe {
            shadow_entries.extend(atlas.entries());
        }
        if let Some(local) = &local_shadows {
            shadow_entries.extend(local.entries());
        }
        if let Some(runtime) = &transport {
            shadow_entries.push(runtime.binding());
        }
        shadow_entries.push(tiled_lights.entry());
        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn Shadow and transport Bind Group"),
            layout: &shadow_bind_group_layout,
            entries: &shadow_entries,
        });
        let materials = crate::gltf_textures::Materials::new(device);
        let contact = contact_visibility::ContactPass::new(
            device,
            &camera_bind_group_layout,
            &materials.layout,
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cairn 3D Pipeline Layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                Some(&shadow_bind_group_layout),
                Some(&materials.layout),
                Some(&contact.output),
            ],
            immediate_size: 0,
        });

        let make_sky = |t: &[Option<wgpu::ColorTargetState>]| {
            scene_sky_pipeline(device, true, &sky_pipeline_layout, &sky_shader, t)
        };

        let make_shadow = |layout: &wgpu::PipelineLayout,
                           entry,
                           buffers: &[Option<wgpu::VertexBufferLayout>],
                           fragment: Option<wgpu::FragmentState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Cairn Sun Shadow Pipeline"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    buffers,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment,
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let shadow_pipeline = make_shadow(
            &sky_pipeline_layout,
            "vs_shadow",
            &[Some(Vertex::layout()), Some(InstanceRaw::layout())],
            None,
        );
        let cutout_shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cairn cutout depth layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                None,
                Some(&materials.layout),
            ],
            immediate_size: 0,
        });
        let cutout_shadow_pipeline = make_shadow(
            &cutout_shadow_layout,
            "vs_shadow_cutout",
            &[
                Some(Vertex::layout()),
                Some(InstanceRaw::layout()),
                Some(uv_layout()),
            ],
            Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_shadow_cutout"),
                targets: &[],
                compilation_options: Default::default(),
            }),
        );

        // `known_depth`: the depth of every solid surface is already in the buffer.
        let make_mesh_with = |layout: &wgpu::PipelineLayout,
                              module: &wgpu::ShaderModule,
                              front_face: wgpu::FrontFace,
                              targets: &[Option<wgpu::ColorTargetState>],
                              known_depth: bool| {
            // Blended surfaces must not hide what is drawn after them.
            let blended = targets
                .iter()
                .flatten()
                .any(|t| t.blend == Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Cairn 3D Render Pipeline"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    buffers: &[
                        Some(Vertex::layout()),
                        Some(InstanceRaw::layout()),
                        Some(uv_layout()),
                    ],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    targets,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face,
                    cull_mode: Some(wgpu::Face::Back),
                    polygon_mode: wgpu::PolygonMode::Fill,
                    unclipped_depth: false,
                    conservative: false,
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(!blended && !known_depth),
                    depth_compare: Some(if known_depth {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Less
                    }),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let make_mesh = |layout: &wgpu::PipelineLayout,
                         module: &wgpu::ShaderModule,
                         front_face: wgpu::FrontFace,
                         targets: &[Option<wgpu::ColorTargetState>]| {
            make_mesh_with(layout, module, front_face, targets, false)
        };

        let simple = [Some(wgpu::ColorTargetState {
            format: crate::experimental_postfx::SCENE_FORMAT,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let sky_pipeline = make_sky(&simple);
        let pipeline = make_mesh(&pipeline_layout, &shader, wgpu::FrontFace::Ccw, &simple);
        let known_depth_pipeline = make_mesh_with(
            &pipeline_layout,
            &shader,
            wgpu::FrontFace::Ccw,
            &simple,
            true,
        );
        let depth_pipelines = [false, true].map(|cutout| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Cairn scene depth"),
                layout: Some(if cutout {
                    &cutout_shadow_layout
                } else {
                    &sky_pipeline_layout
                }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_depth"),
                    buffers: &[
                        Some(Vertex::layout()),
                        Some(InstanceRaw::layout()),
                        Some(uv_layout()),
                    ],
                    compilation_options: Default::default(),
                },
                fragment: cutout.then_some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_depth_cutout"),
                    targets: &[],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        let blend_pipeline = crate::scene_blend::shader(&source)
            .inspect_err(|e| log::warn!("Alpha blending unavailable: {e:#}"))
            .ok()
            .map(|src| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Cairn alpha-blended surfaces"),
                    source: wgpu::ShaderSource::Wgsl(src.into()),
                });
                let targets = [Some(wgpu::ColorTargetState {
                    format: crate::experimental_postfx::SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })];
                make_mesh(&pipeline_layout, &module, wgpu::FrontFace::Ccw, &targets)
            });
        // Secondary views reverse winding. Clip only after shading derivatives.
        let decals = (|| -> anyhow::Result<SceneDecals> {
            anyhow::ensure!(
                device.limits().max_sampled_textures_per_shader_stage >= 14,
                "not enough sampled textures for decals"
            );
            let src = crate::next_54_pbr_decals::forward_variant(&source)?;
            let layout = crate::next_54_pbr_decals::layout(device);
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Cairn decal receivers"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&shadow_bind_group_layout),
                    Some(&materials.layout),
                    Some(&layout),
                ],
                immediate_size: 0,
            });
            let mk = |s: String| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Cairn projected PBR receivers"),
                    source: wgpu::ShaderSource::Wgsl(s.into()),
                })
            };
            let mrt = if crate::next_07_screen_reflect::ScreenReflectPass::supported(device) {
                Some(make_mesh(
                    &pl,
                    &mk(crate::next_07_screen_reflect::opaque_variant(&src)?),
                    wgpu::FrontFace::Ccw,
                    &crate::next_07_screen_reflect::color_targets(false),
                ))
            } else {
                None
            };
            Ok(SceneDecals {
                color: make_mesh(&pl, &mk(src), wgpu::FrontFace::Ccw, &simple),
                layout,
                mrt,
                maps: None,
                binding: None,
            })
        })()
        .inspect_err(|e| log::debug!("PBR decal receivers not available: {e}"))
        .ok();
        let terrain_material = (|| -> anyhow::Result<crate::scene_terrain_material::Surface> {
            let src = crate::scene_terrain_material::shader(&source)?;
            let layout = crate::next_11_terrain_layers::layout(device);
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Cairn terrain receivers"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&shadow_bind_group_layout),
                    Some(&layout),
                    Some(&contact.output),
                ],
                immediate_size: 0,
            });
            let mk = |s: String| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Cairn layered terrain lighting"),
                    source: wgpu::ShaderSource::Wgsl(s.into()),
                })
            };
            let mrt = if crate::next_07_screen_reflect::ScreenReflectPass::supported(device) {
                Some(make_mesh(
                    &pl,
                    &mk(crate::next_07_screen_reflect::opaque_variant(&src)?),
                    wgpu::FrontFace::Ccw,
                    &crate::next_07_screen_reflect::color_targets(false),
                ))
            } else {
                None
            };
            Ok(crate::scene_terrain_material::Surface {
                single: make_mesh(&pl, &mk(src), wgpu::FrontFace::Ccw, &simple),
                layout,
                mrt,
                attempted: false,
                group: None,
            })
        })()
        .inspect_err(|e| log::warn!("Terrain layers unavailable: {e:#}"))
        .ok();
        let capture_wgsl=source.replacen("if mode < 0.5 { return vec4<f32>(final_rgb, 1.0); }",
            "if in.world_pos.y < camera.camera_pos.w { discard; } if mode < 0.5 { return vec4<f32>(final_rgb, 1.0); }",1);
        assert_ne!(capture_wgsl, source, "capture clipping anchor");
        let capture_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn secondary opaque camera"),
            source: wgpu::ShaderSource::Wgsl(capture_wgsl.into()),
        });
        let capture_mesh = make_mesh(
            &pipeline_layout,
            &capture_shader,
            wgpu::FrontFace::Cw,
            &simple,
        );
        let ssr = if crate::next_07_screen_reflect::ScreenReflectPass::supported(device) {
            match crate::next_07_screen_reflect::opaque_variant(&source) {
                Ok(src) => {
                    let reflective_shader =
                        device.create_shader_module(wgpu::ShaderModuleDescriptor {
                            label: Some("Cairn opaque SSR surface capture"),
                            source: wgpu::ShaderSource::Wgsl(src.into()),
                        });
                    Some((
                        crate::next_07_screen_reflect::ScreenReflectPass::new(device),
                        make_sky(&crate::next_07_screen_reflect::color_targets(true)),
                        make_mesh(
                            &pipeline_layout,
                            &reflective_shader,
                            wgpu::FrontFace::Ccw,
                            &crate::next_07_screen_reflect::color_targets(false),
                        ),
                        make_mesh_with(
                            &pipeline_layout,
                            &reflective_shader,
                            wgpu::FrontFace::Ccw,
                            &crate::next_07_screen_reflect::color_targets(false),
                            true,
                        ),
                    ))
                }
                Err(err) => {
                    log::warn!("SSR unavailable; keeping environment reflections: {err}");
                    None
                }
            }
        } else {
            None
        };
        let grid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn Infinite Editor Grid Pipeline"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_grid"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_grid"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTexture::FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let (vertices, indices) = unit_cube_geometry();
        let cube_uv = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cube UV fallback"),
            contents: bytemuck::cast_slice(&vec![[0.0f32; 6]; vertices.len()]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn Cube Vertex Buffer"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn Cube Index Buffer"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let mut sky_reload = crate::next_49_shader_reload::ShaderReload::new(device, 2);
        sky_reload
            .register(
                "sky",
                &crate::forward_source::sky_source(),
                (sky_pipeline.clone(), ssr.as_ref().map(|s| s.1.clone())),
            )
            .expect("working native sky shader");
        let initial_capacity = 64;
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn Instance Buffer"),
            size: (initial_capacity * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });

        Self {
            texture_streams: None,
            stands: None,
            forest: None,
            post_fx: crate::experimental_postfx::PostFx::new(device, target_format),
            exposure_ev: 0.0,
            spatial_aa: 1.0,
            spatial_aa_mode_override: None,
            contrast_sharpen_override: None,
            water_pipelines: Default::default(),
            water: None,
            water_started: std::time::Instant::now(),
            water_time_override: None,
            river_wakes: true,
            river_current: true,
            river_parallax: true,
            rain_particles: true,
            river_spray: true,
            forest_bounce: true,
            forest_leaf_shadows: true,
            forest_performance: true,
            forest_leaf_transmission: true,
            forest_lamp_transmission: true,
            sky_pipeline,
            native_sky: true,
            sky_reload,
            sky_layout: sky_pipeline_layout,
            sky_revision: 0,
            shadow_pipeline,
            cutout_shadow_pipeline,
            depth_pipelines,
            known_depth_pipeline,
            pipeline,
            blend_pipeline,
            grid_pipeline,
            contact,
            adapter: None,
            gpu_cull: None,
            particles: None,
            particle_ids: Vec::new(),
            particle_time: None,
            lod_worker: None,
            lod_view: Default::default(),
            scene_frame_cache: Default::default(),
            lod_clock: std::time::Instant::now(),
            contact_enabled: true,
            neural_occlusion: None,
            direct_contact_override: None,
            decals,
            terrain_material,
            profiler: None,
            profile_index: 0,
            last_irradiance_weight: 0.0,
            capture_pool: None,
            show_grid: true,
            camera_buffer,
            camera_bind_group,
            _shadow_texture: shadow_texture,
            shadow_view,
            shadow_bind_group,
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            instance_buffer,
            instance_capacity: initial_capacity,
            materials,
            cube_uv,
            project_root: Default::default(),
            mesh_cache: HashMap::new(),
            cpu_meshes: HashMap::new(),
            shapes: HashMap::new(),
            target_format,
            path_tracer: None,
            path_frame: false,
            snow_caps: None,
            snow_physics: None,
            snow_frame: false,
            steady_camera: (steady_buffer, steady_group),
            temporal_phase: 0,
            path_idle: 0,
            path_bounces: 6,
            path_samples: 64,
            falling_leaves: None,
            leaf_ground: HashMap::new(),
            covers: Default::default(),
            transport,
            paged,
            snapshot_enabled: false,
            asset_epoch: 0,
            lod_epoch: 0,
            offline_probes: false,
            sun_angular_radius: 0.00465,
            transport_strength: DEFAULT_BOUNCE_LIGHT,
            skins: HashMap::new(),
            skin_pipeline: None,
            pose_time: None,
            meter: None,
            meter_enabled: false,
            meter_key: None,
            meter_clock: std::time::Instant::now(),
            bloom: None,
            bloom_settings: None,
            volume_vignette: None,
            lens_post: None,
            lens_history: Default::default(),
            volume_post_enabled: true,
            grain_frame: 0,
            lens_flare: None,
            lens_flare_settings: None,
            volume_lights: None,
            volume_enabled: false,
            temporal: None,
            temporal_enabled: true,
            previous_eye: None,
            previous_scene: String::new(),
            cascades,
            local_shadows,
            local_shadow_maps_enabled: true,
            probe_group: None,
            probe_supported: dummy_probe.is_some(),
            tiled_lights,
            dummy_atlas: dummy_probe,
            probes_enabled: true,
            planar_enabled: true,
            capture_mesh,
            capture_layout: camera_bind_group_layout,
            world_layout: shadow_bind_group_layout,
            shadow_sampler,
            planar_surface: None,
            plane_mirror: None,
            clouds: None,
            cloud_quality: crate::next_04_cloud_volume::CloudQuality::Medium,
            ssr,
            ssr_settings: crate::ssr::SsrSettings::default(),
        }
    }

    /// Relative mesh references are anchored at the manifest directory.
    pub fn set_project_root(&mut self, root: &Path) {
        if self.project_root != root {
            self.project_root = root.to_owned();
            self.reload_project_models();
        }
    }

    /// Discard uploaded models and failed loads so the next frame reads current assets.
    /// Atomically updates both ordinary HDR and SSR MRT sky variants or leaves them both untouched.
    pub fn reload_sky_wgsl(
        &mut self,
        text: anyhow::Result<String>,
    ) -> anyhow::Result<crate::next_49_shader_reload::Change> {
        self.sky_revision = self.sky_revision.saturating_add(1);
        // Project shaders may write an arbitrary clip depth. Only opt back
        // into late drawing after the exact built-in source becomes active.
        let native_sky = text
            .as_ref()
            .is_ok_and(|s| s == &crate::forward_source::sky_source());
        self.sky_reload.enqueue("sky", self.sky_revision, text)?;
        let layout = &self.sky_layout;
        let mrt = self.ssr.is_some();
        let result = pollster::block_on(self.sky_reload.process_next(|dev, _, module| {
            let simple = [Some(wgpu::ColorTargetState {
                format: crate::experimental_postfx::SCENE_FORMAT,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })];
            Ok((
                scene_sky_pipeline(dev, native_sky, layout, module, &simple),
                mrt.then(|| {
                    scene_sky_pipeline(
                        dev,
                        native_sky,
                        layout,
                        module,
                        &crate::next_07_screen_reflect::color_targets(true),
                    )
                }),
            ))
        }))
        .expect("submitted shader revision")
        .outcome?;
        let (single, ssr) = self.sky_reload.active("sky").expect("registered sky");
        self.native_sky = native_sky;
        self.sky_pipeline = single.clone();
        if let (Some(dst), Some(p)) = (&mut self.ssr, ssr) {
            dst.1 = p.clone();
        }
        if result != crate::next_49_shader_reload::Change::Unchanged {
            self.probe_group = None;
            if let Some(t) = &mut self.temporal {
                t.reset();
            }
        }
        Ok(result)
    }
    fn apply_project_sky(&mut self) {
        use std::io::Read;
        let path = self.project_root.join("shaders").join("sky.wgsl");
        let load = (|| -> anyhow::Result<String> {
            let file = match std::fs::File::open(&path) {
                Ok(f) => f,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Ok(crate::forward_source::sky_source());
                }
                Err(e) => return Err(e.into()),
            };
            anyhow::ensure!(
                path.canonicalize()?
                    .starts_with(self.project_root.canonicalize()?),
                "sky source must stay inside the project"
            );
            let mut text = String::new();
            file.take(crate::next_49_shader_reload::MAX_SOURCE_BYTES as u64 + 1)
                .read_to_string(&mut text)?;
            Ok(text)
        })();
        if let Err(e) = self.reload_sky_wgsl(load) {
            log::warn!("Cairn sky edit rejected; retained working shader: {e:#}");
        }
    }
    pub fn reload_project_models(&mut self) {
        self.cascades.invalidate_cache();
        self.apply_project_sky();
        self.mesh_cache.clear();
        self.cpu_meshes.clear();
        self.shapes.clear();
        self.lod_view.reset();
        if let Some(st) = &mut self.texture_streams {
            *st = Default::default();
        }
        if let Some(t) = &mut self.terrain_material {
            t.group = None;
            t.attempted = false;
        }
        self.skins.clear();
        self.lod_epoch = self.lod_epoch.wrapping_add(1);
        self.asset_epoch = self.asset_epoch.wrapping_add(1);
        if let Some(taa) = &mut self.temporal {
            taa.reset();
        }
        self.previous_eye = None;
    }

    fn cpu_mesh(&mut self, path: &str) -> Option<std::sync::Arc<crate::gltf_import::ImportedMesh>> {
        let root = &self.project_root;
        self.cpu_meshes
            .entry(path.to_owned())
            .or_insert_with(|| import_gltf_file(&root.join(path)).ok().map(Into::into))
            .clone()
    }

    /// Positions and indices of a model, or of the unit cube, for height maps.
    fn cover_mesh(&mut self, path: Option<&str>) -> Option<crate::cover::Mesh> {
        let Some(path) = path else {
            let (vertices, indices) = crate::mesh::unit_cube_geometry();
            let points = vertices.iter().map(|v| v.position.into()).collect();
            return Some(
                (
                    points,
                    indices.iter().map(|&i| u32::from(i)).collect::<Vec<_>>(),
                )
                    .into(),
            );
        };
        let mesh = match self.shapes.get(path) {
            Some(mesh) => mesh.clone(),
            None => self.cpu_mesh(path)?,
        };
        let points = mesh.vertices.iter().map(|v| v.position.into()).collect();
        Some((points, mesh.indices.clone()).into())
    }

    /// Keeps the height maps below falling leaves up to date.
    #[allow(clippy::too_many_arguments)]
    fn prepare_falling_leaves(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        emitters: &[crate::falling_leaves::Emitter],
        solids: &[crate::cover::Solid],
        time: f32,
    ) {
        use crate::{
            cover,
            falling_leaves::{FallingLeaves, Ground},
        };
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut leaves = self.falling_leaves.take().unwrap_or_else(|| {
            FallingLeaves::new(device, &self.capture_layout, &self.world_layout)
        });
        self.leaf_ground
            .retain(|id, _| emitters.iter().any(|e| e.id == *id));
        let mut covers = std::mem::take(&mut self.covers);
        let epoch = self.asset_epoch;
        let forest = scene.forest.map(|f| f.bounded());
        for e in emitters {
            let grid = Ground::grid(e);
            let mut key = DefaultHasher::new();
            let place = [e.center, e.size].map(|v| v.to_array().map(f32::to_bits));
            place.hash(&mut key);
            if let Some(f) = forest {
                (f.seed, f.river, f.relief.to_bits(), f.landform as u32).hash(&mut key);
            }
            let terrain = key.finish();
            let mut ground = match self.leaf_ground.remove(&e.id) {
                Some(g) if g.terrain.0 == terrain => g,
                _ => {
                    let height = |i: usize| {
                        let p = grid.middle(i % grid.side, i / grid.side);
                        forest.map_or(e.center.y, |f| f.ground(p.x, p.y))
                    };
                    let map = (0..grid.side * grid.side).map(height).collect();
                    Ground::new((terrain, map))
                }
            };
            let mut changed = ground.settle(time);
            let objects = cover::fingerprint(&grid, solids, epoch).max(1);
            if ground.objects != objects {
                let mut map = ground.terrain.1.clone();
                let mesh = |path: Option<&str>| self.cover_mesh(path);
                covers.raise(e.id, &grid, solids, epoch, mesh, &mut map);
                let origins = solids.iter().map(|s| (s.id, s.world.w_axis.truncate()));
                ground.change(&map, origins, grid.cell, time);
                ground.objects = objects;
                changed = true;
            }
            if changed {
                leaves.place(device, queue, e.id, &ground);
            }
            self.leaf_ground.insert(e.id, ground);
        }
        self.covers = covers;
        leaves.update(queue, emitters, forest.map_or(0.0, |f| f.wind));
        self.falling_leaves = Some(leaves);
    }

    /// Tells the rain where objects stop it.
    fn prepare_rain_cover(
        &mut self,
        queue: &wgpu::Queue,
        solids: &[crate::cover::Solid],
        eye: glam::Vec3,
    ) {
        use crate::{cover, forest::rain::Rain};
        let grid = Rain::grid(eye);
        let epoch = self.asset_epoch;
        let key = cover::fingerprint(&grid, solids, epoch);
        let Some(mut forest) = self.forest.take() else {
            return;
        };
        let mut covers = std::mem::take(&mut self.covers);
        forest.rain_cover().shelter(queue, &grid, key, |map| {
            // Boxes of leaves use the ids of entities, which start at one.
            let mesh = |path: Option<&str>| self.cover_mesh(path);
            covers.raise(0, &grid, solids, epoch, mesh, map);
        });
        self.covers = covers;
        self.forest = Some(forest);
    }

    /// Returns the model-space bounds of an uploaded project model.
    pub fn model_bounds(&self, path: &str) -> Option<(glam::Vec3, glam::Vec3)> {
        self.mesh_cache.get(path.trim())?.as_ref()?.bounds
    }

    /// Prepare a model for drawing and return its bounds for camera framing.
    pub fn prepare_model(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
    ) -> Option<(glam::Vec3, glam::Vec3)> {
        self.ensure_mesh(device, queue, path);
        self.model_bounds(path)
    }

    fn ensure_mesh(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, path: &str) {
        if self.mesh_cache.contains_key(path) {
            return;
        }
        let imported = import_gltf_file(&self.project_root.join(path));
        self.install_mesh(device, queue, path, imported);
    }

    /// Loads everything that the first frames of `scene` need, so that they do not stall.
    /// `report` receives the finished share and a description.
    pub fn preload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        camera: &FlyCamera,
        report: impl Fn(f32, &str) + Sync,
    ) {
        let tagged = |tag: &str| {
            let mut all = scene.entities.iter();
            all.any(|e| e.tag.eq_ignore_ascii_case(tag))
        };
        self.snapshot_enabled |= tagged("IrradianceVolume") || tagged("StreamedIrradiance");
        let weather = scene.forest.is_some_and(|f| f.bounded().rain > 0.0)
            || scene.entities.iter().any(|e| e.falling_leaves.is_some());
        let mut paths: Vec<&str> = Vec::new();
        for e in scene.entities.iter().filter(|e| e.has_mesh_renderer) {
            let path = e.mesh_path.as_deref().map_or("", str::trim);
            if !path.is_empty() && !paths.contains(&path) && !self.mesh_cache.contains_key(path) {
                paths.push(path);
            }
        }
        let name = |path: &str| {
            let file = Path::new(path).file_name().unwrap_or_default();
            file.to_string_lossy().into_owned()
        };
        // Models share the first 70 percent by their size on disk.
        let size = |path: &&str| {
            std::fs::metadata(self.project_root.join(path)).map_or(1, |m| m.len().max(1))
        };
        let total = paths.iter().map(size).sum::<u64>().max(1);
        if let Some(first) = paths.first() {
            report(0.0, &format!("Loading {}", name(first)));
        }
        let done = std::sync::atomic::AtomicU64::new(0);
        let imported = crate::parallel::map(&paths, 3, |path| {
            let mesh = import_gltf_file(&self.project_root.join(path));
            let add = size(path);
            let sum = add + done.fetch_add(add, std::sync::atomic::Ordering::Relaxed);
            report(
                0.55 * sum as f32 / total as f32,
                &format!("Loaded {}", name(path)),
            );
            mesh
        });
        let count = paths.len().max(1) as f32;
        for (i, (path, mesh)) in paths.iter().zip(imported).enumerate() {
            let share = 0.55 + 0.15 * (i + 1) as f32 / count;
            report(share, &format!("Uploading {}", name(path)));
            if weather && let Ok(mesh) = &mesh {
                // Rain and leaves need the triangles on the CPU, too.
                let copy = crate::gltf_import::ImportedMesh {
                    images: Default::default(),
                    vertices: mesh.vertices.clone(),
                    indices: mesh.indices.clone(),
                    uvs: Vec::new(),
                    tangents: Vec::new(),
                    parts: Vec::new(),
                    warnings: Vec::new(),
                };
                self.shapes.insert((*path).to_owned(), copy.into());
            }
            self.install_mesh(device, queue, path, mesh);
        }
        report(
            0.72,
            if scene.forest.is_some() {
                "Growing the forest"
            } else {
                "Preparing the scene"
            },
        );
        let size = [320, 180];
        let format = self.target_format;
        let target = crate::OffscreenTarget::new(device, size[0], size[1], format);
        let mut encoder = device.create_command_encoder(&Default::default());
        self.render_to_view(
            device,
            queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            size[0],
            size[1],
            camera,
            scene,
        );
        queue.submit([encoder.finish()]);
        report(0.95, "Almost there");
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        report(1.0, "Ready");
    }

    /// Shows `mesh` wherever the scene uses `path`, without reading a file. A model that is
    /// still growing is replaced many times, so only the `last` one gets simplified levels.
    pub fn replace_mesh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
        mesh: crate::gltf_import::ImportedMesh,
        last: bool,
    ) {
        self.cascades.invalidate_cache();
        if last {
            // Everything that remembers the shape looks again.
            self.asset_epoch = self.asset_epoch.wrapping_add(1);
        }
        self.upload_mesh(device, queue, path, Ok(mesh), last);
    }

    fn install_mesh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
        imported: Result<crate::gltf_import::ImportedMesh>,
    ) {
        self.upload_mesh(device, queue, path, imported, true);
    }

    fn upload_mesh(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
        imported: Result<crate::gltf_import::ImportedMesh>,
        levels: bool,
    ) {
        let loaded = match imported {
            Ok(mesh) if !mesh.vertices.is_empty() && !mesh.indices.is_empty() => {
                let max_size = device.limits().max_texture_dimension_2d;
                if mesh
                    .images
                    .values()
                    .any(|image| image.width().max(image.height()) > max_size)
                {
                    log::warn!(
                        "glTF '{path}' exceeds the device texture size limit of {max_size}px"
                    );
                    self.mesh_cache.insert(path.to_owned(), None);
                    return;
                }
                for warning in &mesh.warnings {
                    log::warn!("{path}: {warning}");
                }
                let mut snow_usage = wgpu::BufferUsages::VERTEX;
                if crate::cairn_physics::paths().iter().any(|p| p == path) {
                    snow_usage |= wgpu::BufferUsages::STORAGE;
                } else if path.starts_with("snow:") {
                    snow_usage |= wgpu::BufferUsages::COPY_DST;
                }
                let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Cairn glTF Vertex Buffer"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    usage: snow_usage,
                });
                let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Cairn glTF Index Buffer"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                let data: Vec<_> = mesh
                    .uvs
                    .iter()
                    .zip(&mesh.tangents)
                    .map(|(&[u, v], &[x, y, z, w])| [u, v, x, y, z, w])
                    .collect();
                let uv = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("glTF UV and tangent"),
                    contents: bytemuck::cast_slice(&data),
                    usage: snow_usage,
                });
                let loaded = GpuMesh {
                    lod: None,
                    snapshot: self
                        .snapshot_enabled
                        .then(|| crate::scene_transport_bridge::ModelSnapshot::from_import(&mesh)),
                    bounds: mesh.bounds(),
                    // A growing model changes its pictures, and streams keep the first ones.
                    bindings: if levels
                        && let Some(s) = &mut self.texture_streams
                        && s.register(device, path, &mesh)
                    {
                        s.groups(device, &self.materials, path, &mesh.parts)
                    } else {
                        self.materials.upload(device, queue, &mesh)
                    },
                    uv,
                    vertex_buffer,
                    index_buffer,
                    parts: mesh.parts.clone(),
                    centers: mesh.part_centers(),
                };
                // An oversized import or a full queue keeps full detail, never blocks rendering.
                if levels && (900..=3_000_000).contains(&mesh.indices.len()) {
                    if self.lod_worker.is_none() {
                        self.lod_worker = crate::scene_lods::Cook::new();
                    }
                    if let Some(w) = &self.lod_worker {
                        w.submit(path, self.lod_epoch, mesh);
                    }
                }
                Some(loaded)
            }
            Ok(_) => {
                log::warn!("glTF '{path}' has no triangles");
                None
            }
            Err(err) => {
                log::warn!("glTF '{path}' failed to load: {err:#}");
                None
            }
        };
        self.mesh_cache.insert(path.to_string(), loaded);
    }

    /// Lets moving objects and the player press into the snow.
    fn press_snow(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        camera: &FlyCamera,
        scene: &Scene,
        covered: &mut Scene,
    ) {
        use crate::{cairn_physics as physics, snow_caps};
        if scene.snow.is_none_or(|s| !s.physical) {
            self.snow_physics = None;
            return;
        }
        let Some(caps) = self.snow_caps.take() else {
            return;
        };
        let mut snow = self.snow_physics.take().unwrap_or_default();
        let grounds: Vec<u64> = caps.grounds().map(|(id, _)| id).collect();
        let visible = |id| scene.is_effectively_visible(id);
        let mut bodies: Vec<physics::Body> =
            crate::cover::solids(scene, visible, |id| scene.world_matrix(id))
                .into_iter()
                .filter(|s| !grounds.contains(&s.id))
                .filter_map(|s| {
                    let half = (glam::Vec3::splat(-0.5), glam::Vec3::splat(0.5));
                    let bounds = match &s.path {
                        Some(path) => self.model_bounds(path)?,
                        None => half,
                    };
                    Some(physics::Body {
                        id: s.id,
                        world: s.world,
                        bounds,
                        eyes: false,
                    })
                })
                .collect();
        let player = scene
            .entities
            .iter()
            .find(|e| e.camera_component.as_ref().is_some_and(|c| c.is_main));
        bodies.extend(player.map(|e| physics::Body {
            id: e.id,
            world: glam::Mat4::from_translation(scene.world_position(e.id)),
            bounds: (glam::Vec3::splat(-0.1), glam::Vec3::splat(0.1)),
            eyes: true,
        }));
        let (eye, ahead) = (camera.position, camera.forward());
        let outcome = snow.step(
            device,
            queue,
            encoder,
            caps.grounds(),
            &bodies,
            eye,
            ahead,
            |device, queue| {
                physics::paths().map(|path| {
                    self.upload_mesh(device, queue, &path, Ok(physics::blank()), false);
                    let mesh = self.mesh_cache[&path]
                        .as_ref()
                        .expect("a grid has triangles");
                    [mesh.vertex_buffer.clone(), mesh.uv.clone()]
                })
            },
        );
        for (id, vertices) in &outcome.grounds {
            if let Some(Some(mesh)) = self.mesh_cache.get(&snow_caps::path(*id))
                && mesh.vertex_buffer.size() == size_of_val(vertices.as_slice()) as u64
            {
                queue.write_buffer(&mesh.vertex_buffer, 0, bytemuck::cast_slice(vertices));
                self.cascades.invalidate_cache();
            }
        }
        if let Some(bounds) = outcome.bounds {
            for (path, b) in physics::paths().iter().zip(bounds) {
                if let Some(Some(mesh)) = self.mesh_cache.get_mut(path) {
                    mesh.bounds = Some(b);
                }
            }
        }
        if outcome.active {
            for id in [snow_caps::NEAR_ID, snow_caps::MID_ID] {
                covered
                    .entities
                    .push(snow_caps::piece(id, id, glam::Vec3::ZERO));
            }
        }
        self.snow_caps = Some(caps);
        self.snow_physics = Some(snow);
    }

    /// Controls whether the infinite anti-aliased editor grid is rendered
    /// (both in the main camera pass and in mirror reflections).
    pub fn set_show_grid(&mut self, show: bool) {
        self.show_grid = show;
    }

    /// Returns whether the infinite editor grid is currently enabled.
    pub fn show_grid(&self) -> bool {
        self.show_grid
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_to_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        camera: &FlyCamera,
        scene: &Scene,
    ) {
        self.render_to_view_with_mode(
            device,
            queue,
            encoder,
            color_view,
            depth_view,
            width,
            height,
            camera,
            scene,
            ShadingMode::Shaded,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_to_view_with_mode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        camera: &FlyCamera,
        scene: &Scene,
        mut shading_mode: ShadingMode,
    ) {
        if scene.snow.is_none_or(|s| s.bounded().amount == 0.0) {
            self.snow_caps = None;
            self.snow_physics = None;
        } else if !self.snow_frame {
            let caps = self.snow_caps.get_or_insert_with(Default::default);
            let (root, epoch) = (&self.project_root, self.asset_epoch);
            let (meshes, mut covered) = caps.update(scene, root, epoch, self.offline_probes);
            if !meshes.is_empty() {
                self.cascades.invalidate_cache();
            }
            for (path, mesh) in meshes {
                self.upload_mesh(device, queue, &path, Ok(mesh), true);
            }
            self.press_snow(device, queue, encoder, camera, scene, &mut covered);
            self.snow_frame = true;
            self.render_to_view_with_mode(
                device,
                queue,
                encoder,
                color_view,
                depth_view,
                width,
                height,
                camera,
                &covered,
                shading_mode,
            );
            self.snow_frame = false;
            return;
        }
        if shading_mode == ShadingMode::PathTraced {
            self.path_idle = 0;
            shading_mode = ShadingMode::Shaded;
            let size = [width, height];
            let wait = self.offline_probes;
            if let Some(stage) = self.trace_paths(device, queue, encoder, size, camera, scene, wait)
            {
                self.path_frame = true;
                self.render_to_view_with_mode(
                    device,
                    queue,
                    encoder,
                    color_view,
                    depth_view,
                    width,
                    height,
                    camera,
                    &stage,
                    ShadingMode::Shaded,
                );
                self.path_frame = false;
                return;
            }
        } else if !self.path_frame && self.path_tracer.is_some() {
            // Keep the scene for a quick return, but not its memory forever.
            self.path_idle += 1;
            if self.path_idle > 600 {
                self.path_tracer = None;
            }
        }
        // Acquire the persistent scene cache before doing any view work. A
        // full comparison against public entity fields catches script edits,
        // reparenting, scene reload, Play/Stop and Undo without an epoch API.
        let mut frame_cache = std::mem::take(&mut self.scene_frame_cache);
        let frame_valid = frame_cache.refresh(scene).is_ok();
        let frame_visible = |id| {
            if frame_valid {
                frame_cache.is_visible(id).unwrap_or(false)
            } else {
                scene.is_effectively_visible(id)
            }
        };
        let frame_world = |id| {
            if frame_valid {
                frame_cache.world_matrix(id).unwrap_or(glam::Mat4::IDENTITY)
            } else {
                scene.world_matrix(id)
            }
        };
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let contacts = self.contact_enabled
            && !matches!(shading_mode, ShadingMode::Unlit | ShadingMode::Normals);
        let direct_contacts = matches!(
            shading_mode,
            ShadingMode::Shaded | ShadingMode::ShadedWire | ShadingMode::SunVisibility
        ) && device.limits().max_color_attachment_bytes_per_sample >= 8
            && self.direct_contact_override.unwrap_or_else(|| {
                scene.entities.iter().any(|e| {
                    frame_visible(e.id)
                        && ((!e.has_mesh_renderer
                            && e.tag.eq_ignore_ascii_case("SunContactShadows"))
                            || e.extra_components
                                .iter()
                                .any(|c| c.eq_ignore_ascii_case("Sun Contact Shadows")))
                })
            });
        let mut cam_uniform = CameraUniform::from_camera_and_scene_with_options(
            camera,
            scene,
            aspect,
            shading_mode,
            self.show_grid,
        );
        if self.tiled_lights.update(
            device,
            queue,
            scene,
            &mut cam_uniform,
            frame_visible,
            frame_world,
        ) {
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&self.shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: crate::next_05_cascade_shadow::BINDING,
                    resource: self.cascades.receiver.as_entire_binding(),
                },
                self.tiled_lights.entry(),
            ];
            if let Some(t) = &self.transport {
                entries.push(t.binding());
            }
            if let Some(p) = &self.paged {
                entries.push(p.entry());
            }
            if let Some(l) = &self.local_shadows {
                entries.extend(l.entries());
            }
            if let Some(a) = &self.dummy_atlas {
                entries.extend(a.entries());
            }
            self.shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Expanded forward lights"),
                layout: &self.world_layout,
                entries: &entries,
            });
            self.probe_group = None;
        }
        let legacy_bloom = self.bloom_settings.or_else(|| {
            scene
                .entities
                .iter()
                .any(|e| {
                    !e.has_mesh_renderer
                        && e.tag.eq_ignore_ascii_case("Bloom")
                        && frame_visible(e.id)
                })
                .then(Default::default)
        });
        let post_volume = if shading_mode == ShadingMode::Shaded && self.volume_post_enabled {
            scene.camera_post_process(
                camera.position,
                cairn_components::comp_post_process::PostProcessSettings {
                    exposure: self.exposure_ev,
                    bloom_intensity: legacy_bloom.map_or(0.0, |b| b.intensity),
                    bloom_threshold: legacy_bloom.map_or(1.0, |b| b.threshold),
                    bloom_scatter: legacy_bloom.map_or(0.7, |b| b.scatter),
                    ..Default::default()
                },
            )
        } else {
            None
        };
        // Unused alpha of the ambient radiance uniform; never change its RGB radiance.
        // Zero disables contact occlusion; 0.5 to 1 blends it from invisible to full.
        cam_uniform.ambient_color[3] = if contacts {
            0.5 + 0.5 * post_volume.map_or(1.0, |v| v.ao_blend)
        } else {
            0.0
        };
        // Negative unused sun alpha explicitly opts into B-channel SSCS. Ordinary
        // cameras use positive alpha, and auxiliary captures reset it separately.
        cam_uniform.sun_color[3] = if direct_contacts { -1.0 } else { 1.0 };
        cam_uniform.sun_dir[3] = self.sun_angular_radius;
        let bounce_light = scene
            .bounce_light
            .filter(|v| v.is_finite())
            .map_or(self.transport_strength, |v| v.clamp(0.0, 1.0));
        let has_volume = bounce_light > 0.0
            && self.transport.is_some()
            && scene
                .entities
                .iter()
                .any(|e| e.tag.eq_ignore_ascii_case("IrradianceVolume") && frame_visible(e.id));
        let has_pages = !has_volume
            && bounce_light > 0.0
            && self.paged.is_some()
            && scene.entities.iter().any(|e| {
                !e.has_mesh_renderer
                    && e.tag.eq_ignore_ascii_case("StreamedIrradiance")
                    && frame_visible(e.id)
            });
        if (has_volume || has_pages) && !self.snapshot_enabled {
            // Models may have been prepared to frame the camera before a scene was rendered.
            // Reimport once so their CPU triangle snapshots agree with what the GPU draws.
            self.reload_project_models();
        }
        self.snapshot_enabled = has_volume || has_pages;

        // An explicitly tagged marker owns a finite, horizontal optical surface.
        // Old scenes without one stay dry. Keep this pass to one body per view.
        let authored_water = scene
            .entities
            .iter()
            .find(|e| e.tag.eq_ignore_ascii_case("water") && frame_visible(e.id))
            .map(|e| frame_world(e.id))
            .filter(|m| m.is_finite());
        let water_marker = authored_water.or_else(|| {
            let vp = glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj);
            let bank_visible = || {
                crate::instancing::CullingFrustum::from_view_proj(vp)
                    .intersects_aabb(glam::vec3(25., -10.5, -163.), glam::vec3(79., -9.5, 163.))
            };
            scene
                .forest
                .filter(|f| f.has_river() && bank_visible())
                .map(|_| {
                    glam::Mat4::from_scale_rotation_translation(
                        glam::Vec3::new(54., 1., 326.),
                        glam::Quat::IDENTITY,
                        glam::Vec3::new(
                            cairn_scene::forest::RIVER_AXIS_X,
                            cairn_scene::forest::RIVER_LEVEL,
                            0.,
                        ),
                    )
                })
        });
        let streaming = scene.entities.iter().any(|e| {
            !e.has_mesh_renderer
                && e.tag.eq_ignore_ascii_case("TextureStreaming")
                && frame_visible(e.id)
        });
        if streaming != self.texture_streams.is_some() {
            self.reload_project_models();
            self.texture_streams = streaming.then(Default::default);
        }
        let fol_ids: std::collections::HashSet<_> = scene
            .entities
            .iter()
            .filter(|e| {
                e.has_mesh_renderer && e.tag.eq_ignore_ascii_case("Foliage") && frame_visible(e.id)
            })
            .map(|e| e.id)
            .collect();
        let mut skin_ids = std::collections::HashSet::new();
        let terr_ids: std::collections::HashSet<_> = scene
            .entities
            .iter()
            .filter(|e| {
                e.has_mesh_renderer
                    && e.tag.eq_ignore_ascii_case("TerrainLayers")
                    && frame_visible(e.id)
            })
            .map(|e| e.id)
            .collect();
        if !terr_ids.is_empty()
            && let Some(t) = &mut self.terrain_material
        {
            t.prepare(device, queue, &self.project_root);
        }
        let raining = scene.forest.is_some_and(|f| f.bounded().rain > 0.0);
        let caps = self.snow_caps.as_ref();
        let snow_flags = |e: &cairn_scene::Entity| caps.map_or(0.0, |c| c.flags(e));
        type MeshBucket = (Option<String>, Vec<(u64, InstanceRaw)>);
        let mut grouped: Vec<MeshBucket> = Vec::new();
        for entity in scene.entities.iter().filter(|e| {
            e.has_mesh_renderer
                && !e.tag.eq_ignore_ascii_case("water")
                && !e.tag.eq_ignore_ascii_case("IrradianceVolume")
                && !crate::scene_transport_bridge::is_proxy(e)
                && frame_visible(e.id)
        }) {
            let key = entity
                .mesh_path
                .as_ref()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(|p| p.to_string());
            if entity.tag.eq_ignore_ascii_case("Skinned") && key.is_some() {
                skin_ids.insert(entity.id);
            }
            // Foliage and terrain have their own opaque pipelines.
            let opacity = if self.blend_pipeline.is_none()
                || fol_ids.contains(&entity.id)
                || terr_ids.contains(&entity.id)
            {
                1.0
            } else {
                entity.opacity.clamp(0.0, 1.0)
            };
            if opacity == 0.0 {
                continue;
            }
            let instance = InstanceRaw {
                model: frame_world(entity.id).to_cols_array_2d(),
                color: [entity.color[0], entity.color[1], entity.color[2], opacity],
                pbr: [
                    entity.roughness.clamp(0.04, 1.0),
                    entity.metallic.clamp(0.0, 1.0),
                    entity.ao.clamp(0.0, 1.0),
                    snow_flags(entity)
                        + crate::natural_route::rain_flags(
                            crate::natural_route::instance_flags(
                                &entity.tag,
                                entity.normal_map,
                                key.is_some(),
                            ),
                            raining
                                || entity
                                    .extra_components
                                    .iter()
                                    .any(|c| c.eq_ignore_ascii_case("Wet Surface")),
                            key.is_some(),
                        ),
                ],
            };
            if let Some((_, bucket)) = grouped.iter_mut().find(|(k, b)| {
                k == &key
                    && b.first().is_some_and(|(id, _)| {
                        terr_ids.contains(id) == terr_ids.contains(&entity.id)
                            && fol_ids.contains(id) == fol_ids.contains(&entity.id)
                    })
            }) {
                bucket.push((entity.id, instance));
            } else {
                grouped.push((key, vec![(entity.id, instance)]));
            }
        }

        for (key, _) in &grouped {
            if let Some(path) = key {
                self.ensure_mesh(device, queue, path);
            }
        }
        if self.snapshot_enabled {
            for e in &scene.entities {
                if let Some(path) = e.mesh_path.as_deref()
                    && crate::scene_transport_bridge::is_proxy(e)
                {
                    self.ensure_mesh(device, queue, path.trim());
                }
            }
        }

        if let Some(s) = &mut self.texture_streams {
            let mut demand = HashMap::<String, f32>::new();
            let frustum = crate::gpu_culling::Frustum::from_view_proj(
                glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj),
            );
            for (key, bucket) in &grouped {
                let Some(path) = key else { continue };
                let Some(Some(mesh)) = self.mesh_cache.get(path) else {
                    continue;
                };
                let Some((lo, hi)) = mesh.bounds else {
                    continue;
                };
                let local = crate::gpu_culling::Aabb::from_min_max(lo, hi);
                for (_, raw) in bucket {
                    let model = glam::Mat4::from_cols_array_2d(&raw.model);
                    let bounds = crate::gpu_culling::Aabb::new(
                        model.transform_point3(local.center),
                        model.x_axis.truncate().abs() * local.extents.x
                            + model.y_axis.truncate().abs() * local.extents.y
                            + model.z_axis.truncate().abs() * local.extents.z,
                    );
                    if !frustum.intersects_aabb(&bounds) {
                        continue;
                    }
                    let radius = bounds.extents.length().max(0.001);
                    let dist = (camera.position.distance(bounds.center) - radius).max(0.01);
                    let px = (height as f32 * radius
                        / (dist * (camera.fov_y_radians * 0.5).tan().max(0.15)))
                    .clamp(1., 8192.);
                    demand
                        .entry(path.clone())
                        .and_modify(|p| *p = p.max(px))
                        .or_insert(px);
                }
            }
            // A requested still has no subsequent interactive frames to retire transfers.
            // Let its visible mip tails converge under the same byte/overlap budget.
            // The ordinary Player and editor always execute exactly one nonblocking step.
            for _ in 0..if self.offline_probes { 32 } else { 1 } {
                s.frame(
                    device,
                    queue,
                    &self.materials,
                    &mut self.mesh_cache,
                    &demand,
                );
                let stats = s.stats();
                if !self.offline_probes || stats.in_flight == 0 {
                    break;
                }
                if device.poll(wgpu::PollType::wait_indefinitely()).is_err() {
                    break;
                }
            }
        }
        for (path, bucket) in &grouped {
            let Some(path) = path else { continue };
            if !bucket.iter().any(|(id, _)| skin_ids.contains(id)) || self.skins.contains_key(path)
            {
                continue;
            }
            let Some(Some(mesh)) = self.mesh_cache.get(path) else {
                continue;
            };
            if self.skin_pipeline.is_none() {
                self.skin_pipeline = crate::next_23_gpu_skin::SkinPipeline::new(device).ok();
            }
            let asset =
                self.skin_pipeline.as_ref().and_then(
                    |gpu| match crate::scene_skin::SceneSkin::load(
                        device,
                        gpu,
                        &self.project_root.join(path),
                        mesh.parts.len(),
                    ) {
                        Ok(a) => Some(a),
                        Err(e) => {
                            log::warn!("Skin {path}: {e:#}; displaying static asset");
                            None
                        }
                    },
                );
            self.skins.insert(path.clone(), asset);
        }
        for skin in self.skins.values_mut().flatten() {
            skin.remove_stale(&skin_ids);
        }
        let pose_time = self.pose_time.unwrap_or_else(|| {
            if self.offline_probes {
                0.0
            } else {
                self.water_started.elapsed().as_secs_f64()
            }
        });
        cam_uniform.sky_color[3] = 0.0;
        let mut light_settled = true;
        cam_uniform.weather[0] = (pose_time % 3600.0) as f32;
        if let Some(runtime) = self.transport.as_mut().filter(|_| has_volume) {
            let mode = if self.offline_probes {
                crate::scene_transport_runtime::TransportBakeMode::FullForScreenshot
            } else {
                crate::scene_transport_runtime::TransportBakeMode::Incremental
            };
            let cache = &self.mesh_cache;
            let update = runtime.update(
                queue,
                scene,
                self.asset_epoch,
                self.sun_angular_radius,
                |path| cache.get(path)?.as_ref()?.snapshot.as_ref(),
                mode,
            );
            if update.active {
                cam_uniform.sky_color[3] = bounce_light;
                light_settled = update.remaining == 0;
            }
        }
        if has_pages && let Some(p) = &mut self.paged {
            let cache = &self.mesh_cache;
            if p.update(
                queue,
                scene,
                (camera.position, self.offline_probes),
                self.asset_epoch,
                self.sun_angular_radius,
                |path| cache.get(path)?.as_ref()?.snapshot.as_ref(),
            ) {
                cam_uniform.sky_color[3] = -bounce_light;
            }
        }
        self.last_irradiance_weight = cam_uniform.sky_color[3];
        if let Some(settings) = scene.forest.map(|f| f.bounded()) {
            let forest = self.forest.get_or_insert_with(|| {
                crate::forest::Forest::new(
                    device,
                    queue,
                    &self.camera_buffer,
                    &self.cascades,
                    &self.shadow_view,
                    &self.shadow_sampler,
                    &self.world_layout,
                    self.local_shadows.is_some(),
                    self.ssr.is_some(),
                    settings,
                )
            });
            forest.leaf_shadows = self.forest_leaf_shadows;
            forest.performance = self.forest_performance;
            forest.lamp_transmission = self.forest_lamp_transmission;
            forest.local_lights = cam_uniform.debug_flags[1] > 0.;
            forest.update(device, queue, settings, camera, pose_time as f32);
        } else {
            self.forest = None;
        }
        if !fol_ids.is_empty() && self.stands.is_none() {
            let src = crate::forward_source::runtime_source(
                self.transport.is_some(),
                self.local_shadows.is_some(),
            );
            let src = if let Some(p) = &self.paged {
                p.shader(src)
            } else {
                src
            };
            let src = if self.probe_supported {
                crate::next_52_reflection_probes::forward_variant(&src)
                    .expect("foliage optical ABI")
            } else {
                src
            };
            let src = format!("{}\n{}", src, crate::next_12_foliage_instances::WGSL);
            let module = |s: String| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Cairn native foliage geometry"),
                    source: wgpu::ShaderSource::Wgsl(s.into()),
                })
            };
            let mrt = if self.ssr.is_some() {
                crate::next_07_screen_reflect::opaque_variant(&src)
                    .ok()
                    .map(module)
            } else {
                None
            };
            let targets = crate::next_07_screen_reflect::color_targets(false);
            let single = module(src);
            let pipe = crate::next_12_foliage_instances::FoliageRenderer::new_with_mrt(
                device,
                &single,
                &self.camera_buffer,
                [
                    &self.world_layout,
                    &self.materials.layout,
                    &self.contact.output,
                ],
                crate::experimental_postfx::SCENE_FORMAT,
                mrt.as_ref().map(|m| (m, &targets[..])),
            );
            self.stands = Some(scene_stands::Stands::new(device, pipe, &self.cascades));
        }
        if let Some(f) = &mut self.stands {
            f.refresh(device, scene, &self.mesh_cache, self.asset_epoch);
            if !f.authored.is_empty() {
                f.pipe.update(queue, &Default::default(), pose_time as f32);
            }
        }
        // Diffuse GI diagnostics need the same projected cloud shadows as
        // the shaded forest, with no sky composed over the diagnostic.
        let project_only = shading_mode == ShadingMode::IndirectDiffuse
            && self.forest.is_some()
            && self.forest_bounce;
        let draw_clouds = (shading_mode == ShadingMode::Shaded || project_only)
            && self.cloud_quality != crate::next_04_cloud_volume::CloudQuality::Off
            && scene
                .forest
                .and_then(|f| f.bounded().cloud_cover)
                .map_or_else(
                    || {
                        scene.entities.iter().any(|e| {
                            !e.has_mesh_renderer
                                && e.tag.eq_ignore_ascii_case("CloudLayer")
                                && frame_visible(e.id)
                        })
                    },
                    |cover| cover > 0.,
                );
        let use_temporal = self.temporal_enabled
            && !self.path_frame
            && shading_mode == ShadingMode::Shaded
            && !self.offline_probes
            && self.spatial_aa > 0.0;
        // Surfaces that move without motion vectors, or that are drawn over the opaque scene.
        let soft_temporal = self.forest.is_some()
            || !fol_ids.is_empty()
            || !skin_ids.is_empty()
            || water_marker.is_some()
            || draw_clouds;
        let emitters = if shading_mode == ShadingMode::Shaded {
            crate::falling_leaves::emitters(scene, frame_visible, frame_world)
        } else {
            Vec::new()
        };
        let raining = scene.forest.is_some_and(|f| f.bounded().rain > 0.0);
        let solids = if raining || !emitters.is_empty() {
            crate::cover::solids(scene, frame_visible, frame_world)
        } else {
            self.covers.clear();
            Vec::new()
        };
        if emitters.is_empty() {
            self.falling_leaves = None;
            self.leaf_ground.clear();
        } else {
            let time = cam_uniform.weather[0];
            self.prepare_falling_leaves(device, queue, scene, &emitters, &solids, time);
        }
        if raining {
            self.prepare_rain_cover(queue, &solids, camera.position);
        }
        let mut temporal_frame = if use_temporal {
            let temporal = self.temporal.get_or_insert_with(|| {
                crate::next_08_temporal_aa::TemporalAa::new(device, Default::default())
            });
            let eye = (camera.position, camera.forward());
            let cut = self.previous_eye.is_some_and(|(pos, fwd)| {
                pos.distance_squared(eye.0) > 9.0 || fwd.dot(eye.1) < 0.866
            }) || self.previous_scene != scene.name;
            if cut {
                temporal.reset();
                self.previous_scene.clone_from(&scene.name);
            }
            self.previous_eye = Some(eye);
            temporal.begin(
                device,
                width,
                height,
                camera.view_matrix(),
                camera.projection_matrix(aspect),
            )
        } else {
            if let Some(t) = &mut self.temporal {
                t.reset();
            }
            self.previous_eye = None;
            None
        };
        // The editor grid is drawn after the antialiasing and must not shake with the camera.
        queue.write_buffer(&self.steady_camera.0, 0, bytemuck::bytes_of(&cam_uniform));
        if let Some(f) = &mut temporal_frame {
            f.apply_camera(&mut cam_uniform);
            if soft_temporal {
                f.soften();
            }
            self.temporal_phase = (self.temporal_phase + 1) % 1024;
            // Golden ratio steps spread the patterns of fading details evenly over time.
            cam_uniform.bounce_color[1][3] = (self.temporal_phase as f32 * 0.618_034).fract();
        }
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&cam_uniform));

        struct PreparedDraw {
            foliage: bool,
            /// Snow that the physics shapes. It lies flat, so its shadow is not worth drawing.
            trodden: bool,
            terrain: bool,
            /// Depth passes test the alpha of the material.
            cutout: bool,
            local_bounds: Option<crate::gpu_culling::Aabb>,
            uv: wgpu::Buffer,
            bindings: wgpu::BindGroup,
            vertices: wgpu::Buffer,
            indices: wgpu::Buffer,
            range: std::ops::Range<u32>,
            // Optional cluster subset applies only to the camera's opaque pass.
            visible_clusters: Option<Vec<std::ops::Range<u32>>>,
            format: wgpu::IndexFormat,
            start: u32,
            count: u32,
        }
        /// Kept apart from `prepared`, so shadow, contact, reflection, culling and motion
        /// passes see only solid geometry.
        struct BlendedDraw {
            depth: f32,
            instance: InstanceRaw,
            draw: PreparedDraw,
        }
        fn record_blended(
            encoder: &mut wgpu::CommandEncoder,
            (view, depth): (&wgpu::TextureView, &wgpu::TextureView),
            pipeline: &wgpu::RenderPipeline,
            [camera, world, contact]: &[wgpu::BindGroup; 3],
            instances: &wgpu::Buffer,
            draws: &[BlendedDraw],
        ) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn alpha-blended surfaces"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, camera, &[]);
            pass.set_bind_group(1, world, &[]);
            pass.set_bind_group(3, contact, &[]);
            pass.set_vertex_buffer(1, instances.slice(..));
            for BlendedDraw { draw, .. } in draws {
                pass.set_bind_group(2, &draw.bindings, &[]);
                pass.set_vertex_buffer(0, draw.vertices.slice(..));
                pass.set_vertex_buffer(2, draw.uv.slice(..));
                pass.set_index_buffer(draw.indices.slice(..), draw.format);
                pass.draw_indexed(draw.range.clone(), 0, draw.start..draw.start + draw.count);
            }
        }
        let view_depth = |model: [[f32; 4]; 4], center: glam::Vec3| {
            let world = glam::Mat4::from_cols_array_2d(&model).transform_point3(center);
            (world - camera.position).dot(camera.forward())
        };
        let can_blend = self.blend_pipeline.is_some();
        let mut blended: Vec<BlendedDraw> = Vec::new();
        let mut lod_fading = false;
        let mut instances = Vec::new();
        let mut packed_ids = Vec::new();
        // One accepted upload per frame. Original index ranges are an exact prefix.
        if let Some((path, rev, cooked)) = self.lod_worker.as_ref().and_then(|w| w.pop())
            && rev == self.lod_epoch
            && let Some(Some(mesh)) = self.mesh_cache.get_mut(&path)
            && let Ok((buf, ranges)) = cooked.upload(device)
        {
            mesh.index_buffer = buf;
            mesh.lod = Some(ranges);
        }
        let stable_objects: std::collections::BTreeSet<_> = scene
            .entities
            .iter()
            .filter(|e| e.is_static && e.has_mesh_renderer)
            .map(|e| e.id)
            .collect();
        let now = std::time::Instant::now();
        let dt = now
            .duration_since(self.lod_clock)
            .as_secs_f32()
            .clamp(0., 0.1);
        self.lod_clock = now;
        let mut lod_frame =
            self.lod_view
                .begin_frame(self.asset_epoch, camera, [width, height], dt);
        let mut prepared = Vec::new();
        // Bounded per-frame CPU cost independently of the scene's entity count.
        let mut cluster_queries_left = 32;
        let cluster_view_proj = glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj);
        for (path, bucket) in grouped {
            let foliage = bucket.first().is_some_and(|(id, _)| {
                self.stands
                    .as_ref()
                    .is_some_and(|f| f.authored.contains(id))
            });
            let terrain = bucket.first().is_some_and(|(id, _)| terr_ids.contains(id));
            if let Some(path) = path {
                let mut bucket = bucket;
                let Some(Some(mesh)) = self.mesh_cache.get(&path) else {
                    continue;
                };
                if let Some(Some(skin)) = self.skins.get_mut(&path) {
                    bucket.retain(|(id, raw)| {
                        if !skin_ids.contains(id) {
                            return true;
                        }
                        let Ok((vertices, uv, mesh_world)) =
                            skin.sample(queue, encoder, *id, pose_time)
                        else {
                            return true;
                        };
                        let mut raw = *raw;
                        raw.model = (glam::Mat4::from_cols_array_2d(&raw.model) * mesh_world)
                            .to_cols_array_2d();
                        let opacity = raw.color[3];
                        for (pi, ((part, binding), range)) in mesh
                            .parts
                            .iter()
                            .zip(&mesh.bindings)
                            .zip(&skin.ranges)
                            .enumerate()
                        {
                            raw.color = part.material.base_color_factor;
                            raw.pbr[0] = part.material.roughness_factor;
                            raw.pbr[1] = part.material.metallic_factor;
                            let start = instances.len() as u32;
                            let draw = PreparedDraw {
                                foliage: false,
                                trodden: false,
                                terrain: false,
                                cutout: part.cutoff > 0.0,
                                local_bounds: None,
                                uv: uv.clone(),
                                bindings: binding.clone(),
                                vertices: vertices.clone(),
                                indices: skin.indices.clone(),
                                range: range.clone(),
                                visible_clusters: None,
                                format: wgpu::IndexFormat::Uint32,
                                start,
                                count: 1,
                            };
                            if can_blend && (part.blend || opacity < 1.0) {
                                raw.color[3] = crate::scene_blend::instance_alpha(
                                    opacity,
                                    raw.color[3],
                                    part.blend,
                                );
                                blended.push(BlendedDraw {
                                    depth: view_depth(raw.model, mesh.centers[pi]),
                                    instance: raw,
                                    draw,
                                });
                                continue;
                            }
                            packed_ids.push(*id);
                            instances.push(raw);
                            prepared.push(draw);
                        }
                        false
                    });
                }
                let count = bucket.len() as u32;
                if count == 0 {
                    continue;
                }
                let mut levels: [Vec<(u64, InstanceRaw)>; 3] = Default::default();
                for (id, raw) in bucket {
                    let choice = if stable_objects.contains(&id)
                        && !self.offline_probes
                        && let (Some(b), Some(r)) = (mesh.bounds, &mesh.lod)
                    {
                        lod_frame.select(
                            id,
                            self.asset_epoch,
                            r,
                            glam::Mat4::from_cols_array_2d(&raw.model),
                            b,
                        )
                    } else {
                        crate::next_02_mesh_lod::LodChoice::FULL
                    };
                    // Foliage, terrain and panes have pipelines that do not fade.
                    if foliage || terrain || raw.color[3] < 1.0 {
                        levels[choice.dominant().min(2) as usize].push((id, raw));
                        continue;
                    }
                    for draw in choice.draws() {
                        let mut raw = raw;
                        if draw.coverage != [0, 256] {
                            lod_fading = true;
                            raw.color[3] =
                                draw.coverage[0] as f32 + 1000.0 * draw.coverage[1] as f32;
                        }
                        levels[draw.level.min(2) as usize].push((id, raw));
                    }
                }
                for (pi, (part, binding)) in mesh.parts.iter().zip(&mesh.bindings).enumerate() {
                    for (level, bucket) in levels.iter().enumerate() {
                        let level_range = mesh
                            .lod
                            .as_ref()
                            .and_then(|r| r.range(pi, level as u8))
                            .unwrap_or_else(|| part.indices.clone());
                        let blends = |raw: &InstanceRaw| {
                            can_blend && !foliage && !terrain && (part.blend || raw.color[3] < 1.0)
                        };
                        for (_, raw) in bucket.iter().filter(|(_, raw)| blends(raw)) {
                            let mut instance = *raw;
                            instance.color = part.material.base_color_factor;
                            instance.color[3] = crate::scene_blend::instance_alpha(
                                raw.color[3],
                                instance.color[3],
                                part.blend,
                            );
                            instance.pbr[0] = part.material.roughness_factor;
                            instance.pbr[1] = part.material.metallic_factor;
                            blended.push(BlendedDraw {
                                depth: view_depth(raw.model, mesh.centers[pi]),
                                instance,
                                draw: PreparedDraw {
                                    foliage: false,
                                    trodden: false,
                                    terrain: false,
                                    cutout: part.cutoff > 0.0,
                                    local_bounds: None,
                                    uv: mesh.uv.clone(),
                                    bindings: binding.clone(),
                                    vertices: mesh.vertex_buffer.clone(),
                                    indices: mesh.index_buffer.clone(),
                                    range: level_range.clone(),
                                    visible_clusters: None,
                                    format: wgpu::IndexFormat::Uint32,
                                    start: 0,
                                    count: 1,
                                },
                            });
                        }
                        let bucket: Vec<_> = bucket
                            .iter()
                            .filter(|(_, raw)| !blends(raw))
                            .copied()
                            .collect();
                        if bucket.is_empty() {
                            continue;
                        }
                        let count = bucket.len() as u32;
                        let start = instances.len() as u32;
                        packed_ids.extend(bucket.iter().map(|(id, _)| *id));
                        instances.extend(bucket.iter().copied().map(|(_, mut instance)| {
                            let coverage = instance.color[3];
                            instance.color = part.material.base_color_factor;
                            instance.color[3] = coverage;
                            instance.pbr[0] = part.material.roughness_factor;
                            instance.pbr[1] = part.material.metallic_factor;
                            instance
                        }));
                        let visible_clusters = if count == 1
                            && cluster_queries_left > 0
                            && shading_mode == ShadingMode::Shaded
                            && !self.offline_probes
                            && !foliage
                            && !terrain
                            && stable_objects.contains(&bucket[0].0)
                            && let Some(lods) = mesh.lod.as_ref()
                            && lods.has_clusters()
                        {
                            cluster_queries_left -= 1;
                            lods.visible_cluster_ranges(
                                pi,
                                level as u8,
                                cluster_view_proj,
                                glam::Mat4::from_cols_array_2d(&bucket[0].1.model),
                            )
                        } else {
                            None
                        };
                        prepared.push(PreparedDraw {
                            foliage,
                            trodden: bucket[0].1.pbr[3] >= 192.0,
                            terrain,
                            cutout: part.cutoff > 0.0,
                            local_bounds: mesh
                                .bounds
                                .map(|(a, b)| crate::gpu_culling::Aabb::from_min_max(a, b)),
                            uv: mesh.uv.clone(),
                            bindings: binding.clone(),
                            vertices: mesh.vertex_buffer.clone(),
                            indices: mesh.index_buffer.clone(),
                            range: level_range,
                            visible_clusters,
                            format: wgpu::IndexFormat::Uint32,
                            start,
                            count,
                        });
                    }
                }
            } else {
                let (bucket, see_through): (Vec<_>, Vec<_>) =
                    bucket.into_iter().partition(|(_, raw)| raw.color[3] >= 1.0);
                blended.extend(see_through.into_iter().map(|(_, instance)| BlendedDraw {
                    depth: view_depth(instance.model, glam::Vec3::ZERO),
                    instance,
                    draw: PreparedDraw {
                        foliage: false,
                        trodden: false,
                        terrain: false,
                        cutout: false,
                        local_bounds: None,
                        uv: self.cube_uv.clone(),
                        bindings: self.materials.plain.clone(),
                        vertices: self.vertex_buffer.clone(),
                        indices: self.index_buffer.clone(),
                        range: 0..self.index_count,
                        visible_clusters: None,
                        format: wgpu::IndexFormat::Uint16,
                        start: 0,
                        count: 1,
                    },
                }));
                let count = bucket.len() as u32;
                if count == 0 {
                    continue;
                }
                prepared.push(PreparedDraw {
                    foliage,
                    trodden: false,
                    terrain,
                    cutout: false,
                    local_bounds: Some(crate::gpu_culling::Aabb::new(
                        glam::Vec3::ZERO,
                        glam::Vec3::splat(0.5),
                    )),
                    uv: self.cube_uv.clone(),
                    bindings: self.materials.plain.clone(),
                    vertices: self.vertex_buffer.clone(),
                    indices: self.index_buffer.clone(),
                    range: 0..self.index_count,
                    visible_clusters: None,
                    format: wgpu::IndexFormat::Uint16,
                    start: instances.len() as u32,
                    count,
                });
                packed_ids.extend(bucket.iter().map(|(id, _)| *id));
                instances.extend(bucket.into_iter().map(|(_, instance)| instance));
            }
        }

        // Farthest first; equal depths keep scene order. They follow all solid instances.
        blended.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        let solid_count = instances.len();
        for b in &mut blended {
            b.draw.start = instances.len() as u32;
            instances.push(b.instance);
        }

        if instances.len() > self.instance_capacity {
            let new_capacity = instances.len().next_power_of_two().max(64);
            self.instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Cairn Instance Buffer"),
                size: (new_capacity * std::mem::size_of::<InstanceRaw>()) as u64,
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_capacity;
            self.gpu_cull = None;
        }

        if !instances.is_empty() {
            queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&instances));
        }

        let instance_buffer = self.instance_buffer.clone();
        instances.truncate(solid_count);

        if direct_contacts || (contacts && !prepared.is_empty()) {
            let neural = self
                .neural_occlusion
                .unwrap_or_else(|| post_volume.is_some_and(|v| v.neural_ao));
            self.contact.set_neural(device, queue, neural && contacts);
            self.contact.resize(device, width, height, direct_contacts);
            self.contact.record_with(
                encoder,
                &self.camera_bind_group,
                &instance_buffer,
                prepared.iter().filter(|d| !d.foliage).map(|d| {
                    (
                        &d.vertices,
                        &d.indices,
                        d.format,
                        d.range.clone(),
                        d.start..d.start + d.count,
                        d.cutout.then_some((&d.uv, &d.bindings)),
                    )
                }),
                |p| {
                    if let Some(f) = &self.stands
                        && !f.authored.is_empty()
                    {
                        f.draw(
                            p,
                            crate::next_12_foliage_instances::FoliagePass::Contact,
                            glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj),
                            &self.mesh_cache,
                        );
                    }
                },
            );
        } else {
            self.contact.release_direct(device);
        }

        if let Some(local) = self.local_shadows.as_mut() {
            use crate::next_51_local_light_shadow as ls;
            let mut lights = ls::scene_lights(scene, 0);
            if !lights.is_empty() {
                let revision = ls::caster_revision(
                    &instances,
                    prepared.iter().map(|d| {
                        (
                            &d.vertices,
                            &d.indices,
                            d.format,
                            d.range.clone(),
                            d.start,
                            d.count,
                        )
                    }),
                    self.asset_epoch
                        ^ if skin_ids.is_empty() {
                            0
                        } else {
                            pose_time.to_bits()
                        },
                );
                for l in &mut lights {
                    l.caster_revisions = [revision; 6];
                    if !self.local_shadow_maps_enabled {
                        l.resolution = 0;
                    }
                }
            }
            // Still exports are a complete snapshot of the optical state. Live views amortize work.
            let budget = if self.offline_probes {
                ls::Budget {
                    max_tiles: 24,
                    max_texels: 2048 * 2048,
                }
            } else {
                Default::default()
            };
            local.record(queue, encoder, &lights, budget, |pass, _key, _clip| {
                pass.set_vertex_buffer(1, instance_buffer.slice(..));
                for d in prepared.iter().filter(|d| !d.trodden) {
                    pass.set_vertex_buffer(0, d.vertices.slice(..));
                    pass.set_index_buffer(d.indices.slice(..), d.format);
                    pass.draw_indexed(d.range.clone(), 0, d.start..d.start + d.count);
                }
            });
        }
        let cascade_count =
            self.cascades
                .update(queue, camera, aspect, scene.sun_direction, &cam_uniform);
        // Only immutable vertex/index streams belonging to static, rigid
        // casters can reuse the atlas. Any uncertainty fails open to a fresh
        // CSM draw. Keep the receiver uniform update above even on a hit.
        let cacheable_csm = cascade_count > 0
            && self.forest.is_none()
            && frame_valid
            && shading_mode == ShadingMode::Shaded
            && !self.offline_probes
            && skin_ids.is_empty()
            && fol_ids.is_empty()
            && terr_ids.is_empty()
            && self.stands.as_ref().is_none_or(|f| f.authored.is_empty())
            && packed_ids.iter().all(|id| stable_objects.contains(id))
            && prepared.iter().filter(|d| !d.trodden).all(|d| {
                // Lying snow changes too, and then the atlas is dropped on purpose.
                let still = d.vertices.usage() - wgpu::BufferUsages::COPY_DST;
                !d.foliage
                    && !d.terrain
                    && still == wgpu::BufferUsages::VERTEX
                    && d.indices.usage() == wgpu::BufferUsages::INDEX
            });
        let reuse_csm = if cacheable_csm {
            self.cascades.reuse_static_atlas(
                camera,
                aspect,
                scene.sun_direction,
                self.asset_epoch,
                &instances,
                prepared.iter().filter(|d| !d.trodden).map(|d| {
                    crate::scene_cascades::StaticDrawStamp {
                        vertex: d.vertices.clone(),
                        index: d.indices.clone(),
                        index_width: if d.format == wgpu::IndexFormat::Uint16 {
                            16
                        } else {
                            32
                        },
                        range: d.range.clone(),
                        start: d.start,
                        count: d.count,
                    }
                }),
            )
        } else {
            self.cascades.invalidate_cache();
            false
        };
        let mut profile = self
            .profiler
            .get_or_insert_with(|| {
                crate::next_47_gpu_timestamps::GpuPassProfiler::new(device, queue)
            })
            .begin_frame(self.profile_index, encoder);
        self.profile_index = self.profile_index.wrapping_add(1);
        // 1. Directional Sun Shadow Pass (unless an acknowledged static atlas is identical).
        if !reuse_csm {
            let mut shadow_pass = profile.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn Sun Shadow Pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            if !prepared.is_empty() || self.forest.is_some() {
                shadow_pass.set_pipeline(&self.shadow_pipeline);
                shadow_pass.set_vertex_buffer(1, instance_buffer.slice(..));
                for tile in 0..cascade_count.max(1) {
                    shadow_pass.set_pipeline(&self.shadow_pipeline);
                    shadow_pass.set_vertex_buffer(1, instance_buffer.slice(..));
                    if cascade_count > 0 {
                        let (rect, group) = self.cascades.tile(tile);
                        shadow_pass.set_viewport(
                            rect.x as f32,
                            rect.y as f32,
                            rect.size as f32,
                            rect.size as f32,
                            0.0,
                            1.0,
                        );
                        shadow_pass.set_scissor_rect(rect.x, rect.y, rect.size, rect.size);
                        shadow_pass.set_bind_group(0, group, &[]);
                    } else {
                        shadow_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                    }
                    let mut cutouts = false;
                    for draw in prepared.iter().filter(|d| !d.foliage && !d.trodden) {
                        if cutouts != draw.cutout {
                            cutouts = draw.cutout;
                            shadow_pass.set_pipeline(if cutouts {
                                &self.cutout_shadow_pipeline
                            } else {
                                &self.shadow_pipeline
                            });
                        }
                        if cutouts {
                            shadow_pass.set_vertex_buffer(2, draw.uv.slice(..));
                            shadow_pass.set_bind_group(2, &draw.bindings, &[]);
                        }
                        shadow_pass.set_vertex_buffer(0, draw.vertices.slice(..));
                        shadow_pass.set_index_buffer(draw.indices.slice(..), draw.format);
                        shadow_pass.draw_indexed(
                            draw.range.clone(),
                            0,
                            draw.start..draw.start + draw.count,
                        );
                    }
                    if let Some(f) = &self.stands
                        && !f.authored.is_empty()
                    {
                        let (kind, vp) = if cascade_count > 0 {
                            (
                                crate::next_12_foliage_instances::FoliagePass::SunTile(
                                    &f.tile_groups[tile],
                                ),
                                self.cascades.view_proj(tile),
                            )
                        } else {
                            (
                                crate::next_12_foliage_instances::FoliagePass::Shadow,
                                glam::Mat4::from_cols_array_2d(&cam_uniform.light_view_proj),
                            )
                        };
                        f.draw(&mut shadow_pass, kind, vp, &self.mesh_cache);
                    }
                    if let Some(f) = &self.forest {
                        let (vp, group) = if cascade_count > 0 {
                            (self.cascades.view_proj(tile), 1 + tile)
                        } else {
                            (
                                glam::Mat4::from_cols_array_2d(&cam_uniform.light_view_proj),
                                0,
                            )
                        };
                        f.draw(
                            &mut shadow_pass,
                            vp,
                            group,
                            None,
                            false,
                            self.cascades.texel_size_world[tile],
                        );
                    }
                }
            }
        }

        let cloud_frame = if draw_clouds {
            use crate::next_04_cloud_volume::{CloudFrame, CloudVolumePass};
            let time = self
                .water_time_override
                .unwrap_or_else(|| self.water_started.elapsed().as_secs_f64());
            let frame = match scene.forest {
                Some(f) => CloudFrame::woodland(self.cloud_quality, time, f),
                None => CloudFrame::new(
                    &crate::cloud_layer::CloudLayerParams::scattered_cumulus(),
                    self.cloud_quality,
                    time,
                ),
            };
            if let Some(frame) = &frame {
                let clouds = self.clouds.get_or_insert_with(|| {
                    CloudVolumePass::new(device, profile.encoder(), &self.camera_buffer)
                });
                clouds.upload(queue, frame);
                if let Some(forest) = &self.forest {
                    clouds.project(device, &mut profile, forest.sunlight());
                }
            }
            frame
        } else {
            self.clouds = None;
            None
        };
        if let Some(forest) = &self.forest {
            let enabled = shading_mode == ShadingMode::Shaded && cascade_count > 0 && !camera.is_2d;
            forest.scatter(
                &mut profile,
                queue,
                width,
                height,
                enabled,
                cloud_frame.is_some(),
            );
            let diffuse = self.forest_bounce
                && cascade_count > 0
                && !camera.is_2d
                && matches!(
                    shading_mode,
                    ShadingMode::Shaded | ShadingMode::IndirectDiffuse
                );
            forest.diffuse(&mut profile, queue, diffuse, self.forest_leaf_transmission);
        }

        let mut mirrored_vp = None;
        let mut reflected_rows = None;
        let reflection_marked = shading_mode == ShadingMode::Shaded
            && self.probes_enabled
            && self.probe_supported
            && scene.entities.iter().any(|e| {
                !e.has_mesh_renderer
                    && e.tag.eq_ignore_ascii_case("ReflectionProbe")
                    && frame_visible(e.id)
            });
        let authored = if reflection_marked {
            // Capture at once, and again when the walls have their final light.
            crate::scene_reflections::authored(scene, self.asset_epoch).map(|mut a| {
                a.revision = a.revision.rotate_left(1) ^ light_settled as u64;
                a
            })
        } else {
            None
        };
        let water_y = water_marker
            .filter(|_| self.planar_enabled && shading_mode == ShadingMode::Shaded)
            .map(|w| w.w_axis.y)
            .filter(|y| camera.position.y > *y + 0.02);
        let mirror = if self.planar_enabled && shading_mode == ShadingMode::Shaded {
            crate::scene_mirror::authored(scene, camera.position)
                .filter(|m| water_y.is_none_or(|y| (m.y - y).abs() < 0.01))
        } else {
            None
        };
        // Keep authored surfaces, mirror selection and temporal policy intact.
        // The procedural surface still supplies the exact wave phase to rain.
        let hidden_river = water_marker.is_some()
            && authored_water.is_none()
            && mirror.is_none()
            && shading_mode == ShadingMode::Shaded
            && !camera.is_2d
            && self
                .forest
                .as_ref()
                .is_some_and(|forest| forest.river_hidden(camera.position, cluster_view_proj));
        let water_y = water_y.filter(|_| !hidden_river);
        let optical_y = water_y.or_else(|| mirror.as_ref().map(|m| m.y));
        if authored.is_none() {
            self.probe_group = None;
        }
        let recapture = authored.as_ref().is_some_and(|a| {
            !self
                .probe_group
                .as_ref()
                .is_some_and(|(k, _)| *k == a.revision)
        });
        if optical_y.is_none() && self.planar_surface.take().is_some() {
            self.water = None;
        }
        if recapture || optical_y.is_some() {
            use crate::scene_reflections::{MirroredDraw, View};
            let orbit = View {
                device,
                queue,
                forest: self.forest.as_ref(),
                layout: &self.capture_layout,
                sky: &self.sky_pipeline,
                native_sky: self.native_sky,
                mesh: &self.capture_mesh,
                world: &self.shadow_bind_group,
                contact: self.contact.binding(),
                instance_buffer: &instance_buffer,
                main: &cam_uniform,
            };
            if recapture && let Some(a) = &authored {
                let mut draws = Vec::new();
                for d in &prepared {
                    for i in d.start..d.start + d.count {
                        if a.static_ids.contains(&packed_ids[i as usize]) {
                            draws.push(MirroredDraw {
                                vertices: &d.vertices,
                                indices: &d.indices,
                                uv: &d.uv,
                                format: d.format,
                                range: d.range.clone(),
                                instances: i..i + 1,
                                material: &d.bindings,
                            });
                        }
                    }
                }
                self.probe_group = None;
                if let Some(atlas) = orbit.bake(&mut profile, &a.set, &draws) {
                    let mut e = vec![
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&self.shadow_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: crate::next_05_cascade_shadow::BINDING,
                            resource: self.cascades.receiver.as_entire_binding(),
                        },
                    ];
                    if let Some(runtime) = &self.transport {
                        e.push(runtime.binding());
                    }
                    if let Some(p) = &self.paged {
                        e.push(p.entry());
                    }
                    if let Some(local) = &self.local_shadows {
                        e.extend(local.entries());
                    }
                    e.push(self.tiled_lights.entry());
                    e.extend(atlas.entries());
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Cairn captured reflection world"),
                        layout: &self.world_layout,
                        entries: &e,
                    });
                    self.probe_group = Some((a.revision, group));
                }
            }
            if let Some(y) = optical_y {
                let scale = if mirror.is_some() {
                    1.0f32.min(1280. / width.max(height).max(1) as f32)
                } else {
                    (0.5f32).min(768. / width.max(height).max(1) as f32)
                };
                let dim = (
                    (width as f32 * scale).round().max(1.) as u32,
                    (height as f32 * scale).round().max(1.) as u32,
                );
                if self.planar_surface.as_ref().is_none_or(|s| s.size != dim) {
                    self.water = None;
                    self.planar_surface =
                        Some(crate::scene_reflections::Surface::new(device, dim.0, dim.1));
                }
                // Seen from below, the wet ground itself would cover the whole reflection.
                let above = |d: &PreparedDraw| {
                    let Some(b) = &d.local_bounds else {
                        return true;
                    };
                    instances[d.start as usize..(d.start + d.count) as usize]
                        .iter()
                        .any(|i| {
                            let m = glam::Mat4::from_cols_array_2d(&i.model);
                            let half = m.x_axis.y.abs() * b.extents.x
                                + m.y_axis.y.abs() * b.extents.y
                                + m.z_axis.y.abs() * b.extents.z;
                            m.transform_point3(b.center).y + half > y + 0.14
                        })
                };
                let wet = mirror.as_ref().is_some_and(|m| m.wet);
                let draws: Vec<_> = prepared
                    .iter()
                    .filter(|d| !wet || above(d))
                    .map(|d| MirroredDraw {
                        vertices: &d.vertices,
                        indices: &d.indices,
                        uv: &d.uv,
                        format: d.format,
                        range: d.range.clone(),
                        instances: d.start..d.start + d.count,
                        material: &d.bindings,
                    })
                    .collect();
                let (vp, rows) = orbit.planar(
                    &mut profile,
                    self.planar_surface.as_ref().unwrap(),
                    y,
                    &draws,
                    authored_water.is_none() && mirror.is_none(),
                );
                mirrored_vp = Some(vp);
                reflected_rows = Some(rows);
            }
        }
        if let Some(clouds) = &mut self.clouds {
            if let (Some(_), Some(forest), Some(surface), Some(rows)) = (
                &cloud_frame,
                &self.forest,
                &self.planar_surface,
                reflected_rows.clone(),
            ) {
                clouds.compose(
                    device,
                    profile.encoder(),
                    &surface.color,
                    &surface.depth,
                    Some((&forest.mirror_camera, rows)),
                );
            } else {
                clouds.clear_mirror();
            }
        }
        let settings = if shading_mode == ShadingMode::Shaded {
            crate::experimental_postfx::Settings {
                aa: if temporal_frame.is_some() {
                    0.0
                } else {
                    self.spatial_aa
                },
                ..crate::experimental_postfx::Settings::filmic(
                    post_volume.map_or(self.exposure_ev, |v| v.exposure),
                )
            }
        } else {
            crate::experimental_postfx::Settings::BYPASS
        };
        let culled = if instances.len() >= 128
            && prepared.len() <= crate::next_01_gpu_cull::MAX_DRAWS as usize
            && self.instance_capacity <= crate::next_01_gpu_cull::MAX_INSTANCES as usize
        {
            if self.gpu_cull.is_none()
                && let Some(a) = &self.adapter
            {
                self.gpu_cull = crate::next_01_gpu_cull::GpuCull::new(
                    device,
                    a.get_downlevel_capabilities().flags,
                    &instance_buffer,
                    crate::next_01_gpu_cull::MAX_DRAWS.min(self.instance_capacity as u32),
                )
                .ok();
            }
            let f = crate::gpu_culling::Frustum::from_view_proj(glam::Mat4::from_cols_array_2d(
                &cam_uniform.view_proj,
            ));
            self.gpu_cull.as_mut().and_then(|c| {
                c.record(
                    queue,
                    profile.encoder(),
                    &f,
                    instances.len(),
                    prepared.iter().map(|d| crate::next_01_gpu_cull::Draw {
                        instances: d.start..d.start + d.count,
                        indices: d.range.clone(),
                        base_vertex: 0,
                        local_bounds: d.local_bounds,
                    }),
                )
                .ok()
            })
        } else {
            None
        };
        let use_decals = shading_mode == ShadingMode::Shaded
            && self
                .decals
                .as_mut()
                .is_some_and(|d| d.prepare(device, queue, self.contact.signal(), scene));
        let sharpen = if shading_mode == ShadingMode::Shaded {
            self.contrast_sharpen_override.unwrap_or_else(|| {
                if scene.entities.iter().any(|e| {
                    frame_visible(e.id)
                        && ((!e.has_mesh_renderer && e.tag.eq_ignore_ascii_case("ContrastSharpen"))
                            || e.extra_components
                                .iter()
                                .any(|c| c.eq_ignore_ascii_case("Contrast Sharpen")))
                }) {
                    0.35
                } else {
                    0.0
                }
            })
        } else {
            0.0
        };
        // Explicit renderer overrides win; otherwise markers and volumes both can enable it.
        let sharpen = match post_volume {
            Some(v) if self.contrast_sharpen_override.is_none() => sharpen.max(v.sharpen),
            _ => sharpen,
        };
        // Give back the fine contrast that averaging over frames takes from foliage.
        let sharpen = if soft_temporal && temporal_frame.is_some() {
            sharpen.max(0.3)
        } else {
            sharpen
        };
        self.post_fx.set_contrast_sharpen(sharpen);
        // Stills stay reproducible: no moving grain and no camera motion.
        self.grain_frame = if self.offline_probes {
            0
        } else {
            (self.grain_frame + 1) % 1024
        };
        let grain_seed = self.grain_frame as f32;
        self.post_fx.set_scene_grade(
            device,
            post_volume
                .and_then(|v| crate::experimental_postfx::Grade::from_volume(&v, grain_seed)),
            self.forest.is_some() && shading_mode == ShadingMode::Shaded,
        );
        let previous_view = if self.offline_probes {
            None
        } else {
            self.lens_history.advance(camera, aspect)
        };
        let lens_frame = post_volume
            .map(|v| crate::lens_post::Frame::plan(&v, camera, [width, height], previous_view));
        use crate::experimental_postfx::SpatialAaMode;
        let spatial_mode = self.spatial_aa_mode_override.unwrap_or_else(|| {
            if self.path_frame {
                // Its samples are spread over the pixel already.
                SpatialAaMode::Off
            } else if scene.entities.iter().any(|e| {
                frame_visible(e.id)
                    && ((!e.has_mesh_renderer && e.tag.eq_ignore_ascii_case("FastApproximateAA"))
                        || e.extra_components
                            .iter()
                            .any(|c| c.eq_ignore_ascii_case("Fast Approximate AA")))
            }) {
                SpatialAaMode::FastApproximate
            } else {
                SpatialAaMode::Tangent
            }
        });
        self.post_fx.set_spatial_aa_mode(spatial_mode);
        let scene_view = self.post_fx.prepare(device, width, height, settings);
        let opaque_view = temporal_frame
            .as_ref()
            .map_or(scene_view, |f| f.scene_view());
        let clear = if shading_mode.is_surface_debug() {
            wgpu::Color::BLACK
        } else {
            wgpu::Color {
                r: scene.sky_color[0] as f64,
                g: scene.sky_color[1] as f64,
                b: scene.sky_color[2] as f64,
                a: 1.0,
            }
        };
        // Bounced light reads eight probes per pixel, far more than drawing depth twice costs.
        let depth_first = cam_uniform.sky_color[3] != 0.0
            && shading_mode == ShadingMode::Shaded
            && !use_decals
            // The depth of a fading model is not known before its pattern.
            && !lod_fading
            && !prepared.is_empty()
            && !prepared.iter().any(|d| d.terrain);
        let plain_mesh = if depth_first {
            &self.known_depth_pipeline
        } else {
            &self.pipeline
        };
        let (reflection_frame, sky_pipeline, mesh_pipeline) = if let Some((ssr, sky, mesh, known)) =
            self.ssr
                .as_mut()
                .filter(|_| shading_mode == ShadingMode::Shaded && self.ssr_settings.enabled)
        {
            let frame = ssr.prepare(
                device,
                &self.camera_buffer,
                depth_view,
                opaque_view,
                &self.ssr_settings,
            );
            if frame.is_some() {
                (frame, &*sky, if depth_first { &*known } else { &*mesh })
            } else {
                (None, &self.sky_pipeline, plain_mesh)
            }
        } else {
            (None, &self.sky_pipeline, plain_mesh)
        };
        let single = [Some(wgpu::RenderPassColorAttachment {
            view: opaque_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })];
        let mrt = reflection_frame
            .as_ref()
            .map(|frame| frame.color_attachments(clear));
        let color_attachments: &[_] = mrt.as_ref().map_or(&single[..], |v| &v[..]);
        let issue = |pass: &mut wgpu::RenderPass<'_>, ordinal: usize, draw: &PreparedDraw| {
            if let Some(ranges) = &draw.visible_clusters {
                // CPU-tested single-instance subset. Existing indirect draws bind
                // a compacted instance slice, so restore the full source stream.
                if !ranges.is_empty() {
                    pass.set_vertex_buffer(1, instance_buffer.slice(..));
                    for range in ranges {
                        pass.draw_indexed(range.clone(), 0, draw.start..draw.start + draw.count);
                    }
                }
            } else if let Some(c) = &culled {
                c.draw_indexed(pass, ordinal)
            } else {
                pass.draw_indexed(draw.range.clone(), 0, draw.start..draw.start + draw.count);
            }
        };
        if depth_first {
            let mut pass = profile.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn scene depth"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_vertex_buffer(1, instance_buffer.slice(..));
            for (ordinal, draw) in prepared.iter().enumerate().filter(|(_, d)| !d.foliage) {
                pass.set_pipeline(&self.depth_pipelines[draw.cutout as usize]);
                if draw.cutout {
                    pass.set_bind_group(2, &draw.bindings, &[]);
                }
                pass.set_vertex_buffer(0, draw.vertices.slice(..));
                pass.set_vertex_buffer(2, draw.uv.slice(..));
                pass.set_index_buffer(draw.indices.slice(..), draw.format);
                issue(&mut pass, ordinal, draw);
            }
        }
        let mut pass = profile.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn 3D Scene Pass"),
            color_attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: if depth_first {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(1.0)
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });

        let draw_sky = !shading_mode.is_surface_debug();
        let sky_last = self.native_sky && self.forest.is_some();
        if draw_sky && !sky_last {
            pass.set_pipeline(sky_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        if !prepared.is_empty() {
            let stamp = self.decals.as_ref().filter(|_| use_decals).and_then(|d| {
                let p = if reflection_frame.is_some() {
                    d.mrt.as_ref()?
                } else {
                    &d.color
                };
                Some((p, &d.binding.as_ref()?.2.group))
            });
            pass.set_pipeline(stamp.map_or(mesh_pipeline, |x| x.0));
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(
                1,
                self.probe_group
                    .as_ref()
                    .map_or(&self.shadow_bind_group, |(_, g)| g),
                &[],
            );
            pass.set_bind_group(3, stamp.map_or(self.contact.binding(), |x| x.1), &[]);
            pass.set_vertex_buffer(1, instance_buffer.slice(..));
            let terrain = self.terrain_material.as_ref().and_then(|t| {
                Some((
                    if reflection_frame.is_some() {
                        t.mrt.as_ref()?
                    } else {
                        &t.single
                    },
                    t.group.as_ref()?,
                ))
            });
            let mut was_terrain = false;
            for (ordinal, draw) in prepared.iter().enumerate() {
                if draw.foliage {
                    continue;
                }
                let use_terrain = draw.terrain && terrain.is_some();
                if was_terrain != use_terrain {
                    let p = if use_terrain {
                        terrain.unwrap().0
                    } else {
                        stamp.map_or(mesh_pipeline, |x| x.0)
                    };
                    pass.set_pipeline(p);
                    pass.set_bind_group(
                        3,
                        if use_terrain {
                            self.contact.binding()
                        } else {
                            stamp.map_or(self.contact.binding(), |x| x.1)
                        },
                        &[],
                    );
                    was_terrain = use_terrain;
                }
                pass.set_bind_group(
                    2,
                    if use_terrain {
                        terrain.unwrap().1
                    } else {
                        &draw.bindings
                    },
                    &[],
                );
                pass.set_vertex_buffer(2, draw.uv.slice(..));
                pass.set_vertex_buffer(0, draw.vertices.slice(..));
                pass.set_index_buffer(draw.indices.slice(..), draw.format);
                issue(&mut pass, ordinal, draw);
            }
        }

        if let Some(f) = &mut self.forest {
            let world = self
                .probe_group
                .as_ref()
                .map_or(&self.shadow_bind_group, |(_, g)| g);
            f.stats = f.draw(
                &mut pass,
                glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj),
                0,
                Some(world),
                reflection_frame.is_some(),
                0.,
            );
        }
        if let Some(f) = &self.stands
            && !f.authored.is_empty()
        {
            let shadows = self
                .probe_group
                .as_ref()
                .map_or(&self.shadow_bind_group, |(_, g)| g);
            let contacts = self.contact.binding();
            let kind = if reflection_frame.is_some() {
                crate::next_12_foliage_instances::FoliagePass::Mrt { shadows, contacts }
            } else {
                crate::next_12_foliage_instances::FoliagePass::Scene { shadows, contacts }
            };
            f.draw(
                &mut pass,
                kind,
                glam::Mat4::from_cols_array_2d(&cam_uniform.view_proj),
                &self.mesh_cache,
            );
        }
        if draw_sky && sky_last {
            pass.set_pipeline(sky_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        drop(pass);
        profile.finish();
        if let Some(frame) = reflection_frame {
            frame.encode(encoder);
        }
        let blend_groups = [
            self.camera_bind_group.clone(),
            self.probe_group
                .as_ref()
                .map_or(&self.shadow_bind_group, |(_, g)| g)
                .clone(),
            self.contact.binding().clone(),
        ];
        let blend_pipeline = self.blend_pipeline.clone().filter(|_| !blended.is_empty());
        // With temporal AA the camera is jittered, so blend before its resolve. Clouds and
        // water exclude temporal AA; then blend after them, as they ignore blended depth.
        let blend_late = temporal_frame.is_none();
        let blend = |encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView| {
            if let Some(pipeline) = &blend_pipeline {
                let views = (view, depth_view);
                record_blended(
                    encoder,
                    views,
                    pipeline,
                    &blend_groups,
                    &instance_buffer,
                    &blended,
                );
            }
        };
        if !blend_late {
            blend(encoder, opaque_view);
        }
        // Clouds, water and mist belong to the picture that is antialiased, if it is soft.
        let mut resolve = temporal_frame;
        let composed = match &resolve {
            Some(f) if soft_temporal => f.scene_view().clone(),
            _ => scene_view.clone(),
        };
        let composed = &composed;
        let mut antialias = |encoder: &mut wgpu::CommandEncoder| {
            let Some(f) = resolve.take() else { return };
            let draws: Vec<_> = prepared
                .iter()
                .map(|d| crate::next_08_temporal_aa::MotionDraw {
                    vertices: &d.vertices,
                    indices: &d.indices,
                    format: d.format,
                    range: d.range.clone(),
                    instances: d.start..d.start + d.count,
                })
                .collect();
            f.resolve(
                encoder,
                scene_view,
                depth_view,
                Some(crate::next_08_temporal_aa::RigidScene {
                    instance_buffer: &instance_buffer,
                    instances: &instances,
                    ids: &packed_ids,
                    draws: &draws,
                }),
            );
        };
        if !soft_temporal {
            antialias(encoder);
        }
        if !project_only && let (Some(frame), Some(clouds)) = (&cloud_frame, &mut self.clouds) {
            if frame.distant(camera, aspect) {
                clouds.distant_sky(device, encoder, composed, depth_view);
            } else {
                clouds.compose(device, encoder, composed, depth_view, None);
            }
        }
        if let (Some(m), Some(vp), Some(s)) = (
            mirror.as_ref().filter(|m| m.wet),
            mirrored_vp,
            &self.planar_surface,
        ) {
            self.plane_mirror
                .get_or_insert_with(|| crate::scene_mirror::Mirror::new(device))
                .record(
                    (device, queue),
                    encoder,
                    [composed, depth_view, &s.color],
                    &cam_uniform,
                    vp,
                    m,
                );
        }
        if let Some(leaves) = &self.falling_leaves {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn falling leaves"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: composed,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            leaves.draw(&mut pass, &self.camera_bind_group, &self.shadow_bind_group);
        }
        let local_mist = self.volume_enabled
            || scene.entities.iter().any(|e| {
                !e.has_mesh_renderer
                    && e.tag.eq_ignore_ascii_case("VolumetricLights")
                    && frame_visible(e.id)
            });
        if local_mist && shading_mode == ShadingMode::Shaded {
            use crate::next_53_volumetric_lights as vl;
            let budget = vl::Budget {
                max_steps: 8,
                max_samples: 6_000_000,
                ..Default::default()
            };
            if let Some(frame) = vl::Frame::plan(
                &cam_uniform,
                vl::scene_shapes(scene),
                [width, height],
                budget,
            )
            .map(|f| {
                let fog = scene
                    .forest
                    .map_or(0.0, |s| s.bounded().rain * s.bounded().mist);
                f.with_density(1.0 + 1.5 * fog)
            }) {
                if self.volume_lights.is_none() {
                    self.volume_lights = if let Some(local) = &self.local_shadows {
                        let mut e = local.entries().to_vec();
                        e.push(wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.shadow_sampler),
                        });
                        vl::VolumePass::new_with_visibility(
                            device,
                            None,
                            Some((crate::next_51_local_light_shadow::RECEIVER_WGSL, &e)),
                        )
                    } else {
                        vl::VolumePass::new(device, None)
                    };
                }
                if let Some(v) = &mut self.volume_lights {
                    let _ = v.record(device, queue, encoder, composed, depth_view, &frame);
                }
            }
        } else {
            self.volume_lights = None;
        }
        let mut rain_surface = None;
        // Warm the river variant even if the opening camera faces away.
        // Culling can then release frame resources without recompiling
        // shaders when the river enters the frustum again.
        if (water_marker.is_none() || hidden_river)
            && shading_mode == ShadingMode::Shaded
            && scene.forest.is_some_and(|f| f.has_river())
        {
            self.water_pipelines.prepare_river(
                device,
                composed.texture().format(),
                self.planar_enabled && camera.position.y > cairn_scene::forest::RIVER_LEVEL + 0.02,
            );
        }
        if let Some(marker) = water_marker.filter(|_| shading_mode == ShadingMode::Shaded) {
            // Axis-aligned authored footprint in world space. Parent scale/translation are respected.
            let extent = [
                marker.x_axis.x.abs() + marker.z_axis.x.abs(),
                marker.x_axis.z.abs() + marker.z_axis.z.abs(),
            ];
            let (mut surface, mut settings) = crate::experimental_water::authored_patch(
                marker.w_axis.y,
                [marker.w_axis.x, marker.w_axis.z],
                extent,
            );
            if authored_water.is_none() {
                // The river occupies only a narrow channel within the water patch.
                for wave in &mut surface.waves {
                    wave.amplitude *= 0.26;
                }
                let f = scene.forest.unwrap().bounded();
                settings.shore_foam = 0.018;
                settings.shore_width = 0.075;
                settings.scatter = [0.048, 0.085, 0.078];
                settings.extinction = [0.51, 0.29, 0.23];
                settings.ripple_strength = 0.22 + 0.36 * f.wind + 0.21 * f.rain;
                settings.roughness = 0.19 + 0.09 * f.rain;
            }
            let time = self
                .water_time_override
                .unwrap_or_else(|| self.water_started.elapsed().as_secs_f64());
            if let Some(vp) = mirrored_vp {
                settings.reflection_view_proj = vp.to_cols_array_2d();
            }
            let mut water_uniform =
                crate::experimental_water::WaterUniform::new(&surface, &settings, time);
            if let Some(f) = scene.forest {
                water_uniform.set_rain(f.rain, time);
                if authored_water.is_none() {
                    water_uniform.set_river(time, self.river_wakes);
                    if self.river_parallax
                        && let Some(rows) = reflected_rows
                    {
                        water_uniform.set_mirror_rows(rows);
                    }
                    if self.river_current {
                        water_uniform.set_current(time);
                    }
                }
            }
            rain_surface = Some(water_uniform);
        }
        if let Some(water_uniform) = rain_surface.as_ref().filter(|_| !hidden_river) {
            let hdr = composed.texture();
            // An authored marker can replace the river on the same attachments.
            // Drop the bindings to the previous forest on that transition.
            let river = authored_water.is_none();
            let lighting = self.forest.as_ref().filter(|_| river).map(|forest| {
                forest.river_lighting(&self.cascades, &self.shadow_view, &self.shadow_sampler)
            });
            if !self.water.as_ref().is_some_and(|(source, depth, pass)| {
                source == hdr && depth == depth_view && pass.is_river() == river
            }) {
                let water = crate::experimental_water::WaterPass::with_lighting(
                    device,
                    &self.camera_buffer,
                    depth_view,
                    crate::experimental_water::WaterInput::Scene {
                        color: hdr,
                        planar: self.planar_surface.as_ref().map(|s| &s.color),
                    },
                    lighting,
                    self.planar_surface.as_ref().map(|s| &s.depth),
                    &mut self.water_pipelines,
                );
                self.water = Some((hdr.clone(), depth_view.clone(), water));
            } else if let (Some((_, _, pass)), Some(light)) = (&mut self.water, lighting) {
                pass.refresh_river(device, light);
            }
            let pass = &self.water.as_ref().expect("water pass initialized").2;
            pass.update(queue, water_uniform);
            pass.record(encoder, composed);
        } else {
            // Release snapshot and old depth view outside authored water scenes.
            self.water = None;
        }
        if blend_late {
            blend(encoder, composed);
        }
        if soft_temporal {
            antialias(encoder);
        }
        if let Some(forest) = &self.forest
            && shading_mode == ShadingMode::Shaded
            && self.rain_particles
        {
            let spray = self.river_spray
                && authored_water.is_none()
                && (camera.position.y - cairn_scene::forest::RIVER_LEVEL).abs() < 12.
                && cairn_scene::forest::bank(camera.position.x, camera.position.z) < 23.;
            forest.rain(
                queue,
                encoder,
                scene_view,
                depth_view,
                rain_surface.as_ref(),
                spray,
            );
        }
        // Effects are authored rather than injecting spray/motes in every scene. Sim once per view-frame.
        let mut emit: Vec<_> = scene
            .entities
            .iter()
            .filter(|e| {
                !e.has_mesh_renderer
                    && e.tag.eq_ignore_ascii_case("SeaSpray")
                    && frame_visible(e.id)
            })
            .take(8)
            .collect();
        emit.sort_by_key(|e| e.id);
        if let Some(adapter) = self
            .adapter
            .as_ref()
            .filter(|_| shading_mode == ShadingMode::Shaded && !emit.is_empty())
        {
            use crate::next_10_gpu_particles::{Budget, Emitter, GpuParticles, Gradient};
            let ids = emit.iter().map(|e| e.id).collect::<Vec<_>>();
            let reset = self.particle_ids != ids || self.particles.is_none();
            if reset {
                self.particles = GpuParticles::new(
                    adapter,
                    device,
                    &self.camera_buffer,
                    emit.len(),
                    Budget {
                        capacity: 4096,
                        max_spawns_per_step: 256,
                    },
                )
                .ok();
                self.particle_ids = ids;
                self.particle_time = None;
            }
            if let Some(p) = &mut self.particles {
                let now = self
                    .water_time_override
                    .unwrap_or_else(|| self.water_started.elapsed().as_secs_f64());
                let dt = self
                    .particle_time
                    .map_or(1. / 60., |x| (now - x).clamp(0., 0.06) as f32);
                self.particle_time = Some(now);
                let mut emitters: Vec<_> = emit
                    .iter()
                    .map(|e| {
                        let col = glam::Vec3::from_array(e.color);
                        Emitter {
                            origin: frame_world(e.id).transform_point3(glam::Vec3::ZERO),
                            emission_rate: 30.,
                            max_particles: 192,
                            min_lifetime: 0.3,
                            max_lifetime: 0.9,
                            min_speed: 0.35,
                            max_speed: 1.5,
                            direction: glam::Vec3::Y,
                            spread_radians: 0.8,
                            gravity: glam::Vec3::new(0., -2.8, 0.),
                            drag: 0.22,
                            start_size: 0.012,
                            end_size: 0.050,
                            fade_out: true,
                            gradient: Gradient::new([
                                (0., col.extend(0.44)),
                                (1., col.extend(0.0)),
                            ])
                            .unwrap_or_default(),
                            seed: e.id,
                            emitting: true,
                            spawn_half_extents: glam::Vec3::new(0.25, 0.025, 0.12),
                            burst: if reset { 12 } else { 0 },
                            ..Default::default()
                        }
                    })
                    .collect();
                if dt > 0. {
                    let _ = p.step(encoder, dt, &mut emitters);
                }
                let mut fx = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Cairn GPU sea spray"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                p.draw(&mut fx);
            }
        } else {
            self.particles = None;
            self.particle_ids.clear();
            self.particle_time = None;
        }
        if mirror.as_ref().is_some_and(|m| m.wet) {
            // Already composed below the fallen leaves.
        } else if let (Some(m), Some(vp), Some(s)) = (&mirror, mirrored_vp, &self.planar_surface) {
            self.plane_mirror
                .get_or_insert_with(|| crate::scene_mirror::Mirror::new(device))
                .record(
                    (device, queue),
                    encoder,
                    [scene_view, depth_view, &s.color],
                    &cam_uniform,
                    vp,
                    m,
                );
        } else {
            self.plane_mirror = None;
        }
        if self.path_frame
            && let Some(tracer) = &self.path_tracer
        {
            tracer.compose(encoder, scene_view, depth_view);
        }
        let lens_scene_view = scene_view.clone();
        let optical_hdr = scene_view.texture().clone();
        let on = shading_mode == ShadingMode::Shaded
            && device.limits().max_storage_buffers_per_shader_stage >= 3
            && (self.meter_enabled
                || post_volume.is_some_and(|v| v.auto_exposure)
                || scene.entities.iter().any(|e| {
                    !e.has_mesh_renderer
                        && e.tag.eq_ignore_ascii_case("AutoExposure")
                        && frame_visible(e.id)
                }));
        let now = std::time::Instant::now();
        let dt = (now - self.meter_clock).as_secs_f32();
        self.meter_clock = now;
        let metered = if on {
            let cut = self.offline_probes
                || self.meter_key.as_ref().is_none_or(|(name, pos, fw)| {
                    name != &scene.name
                        || pos.distance_squared(camera.position) > 9.
                        || fw.dot(camera.forward()) < 0.866
                });
            let meter = self.meter.get_or_insert_with(|| {
                crate::next_09_auto_exposure::AutoExposure::new(
                    device,
                    self.post_fx.resolve_pipeline(),
                )
            });
            if cut {
                meter.reset(encoder);
            }
            self.meter_key = Some((scene.name.clone(), camera.position, camera.forward()));
            self.post_fx.meter_input().and_then(|(v, p)| {
                meter
                    .record(device, queue, encoder, v, p, dt.min(0.25))
                    .cloned()
            })
        } else {
            self.meter_key = None;
            None
        };
        // Observe the actual directional source before bloom alters its radiance.
        // Metering deliberately precedes this optical artifact to avoid feedback.
        let lens = if shading_mode == ShadingMode::Shaded {
            self.lens_flare_settings
                .or_else(|| {
                    scene
                        .entities
                        .iter()
                        .any(|e| {
                            frame_visible(e.id)
                                && ((!e.has_mesh_renderer
                                    && e.tag.eq_ignore_ascii_case("LensFlare"))
                                    || e.extra_components
                                        .iter()
                                        .any(|c| c.eq_ignore_ascii_case("Lens Flare")))
                        })
                        .then(Default::default)
                })
                .or_else(|| {
                    let intensity = post_volume?.lens_flare;
                    (intensity > 0.0).then(|| crate::lens_flare::Settings {
                        intensity,
                        ..Default::default()
                    })
                })
                .and_then(|s| {
                    crate::lens_flare::Frame::plan(camera, &cam_uniform, [width, height], s)
                })
        } else {
            None
        };
        let lens = if let Some(frame) = lens {
            if self.lens_flare.is_none() {
                self.lens_flare = crate::lens_flare::LensFlarePass::new(device);
            }
            self.lens_flare
                .as_ref()
                .and_then(|pass| pass.measure(device, encoder, &lens_scene_view, depth_view, frame))
        } else {
            None
        };
        let lens_frame = lens_frame.filter(|f| {
            f.active() && crate::lens_post::LensPost::supported(&optical_hdr, depth_view)
        });
        if let Some(frame) = &lens_frame {
            // Out-of-focus highlights bloom like any other light.
            use crate::lens_post::Effect::{DepthOfField, MotionBlur};
            self.lens_post
                .get_or_insert_with(|| crate::lens_post::LensPost::new(device))
                .record(
                    device,
                    encoder,
                    &optical_hdr,
                    depth_view,
                    frame,
                    &[DepthOfField, MotionBlur],
                );
        } else {
            self.lens_post = None;
        }
        let bloom = if let Some(v) = post_volume {
            Some(
                crate::next_55_hdr_bloom::Settings {
                    intensity: v.bloom_intensity,
                    threshold: v.bloom_threshold,
                    scatter: v.bloom_scatter,
                    ..legacy_bloom.unwrap_or_default()
                }
                .sanitized(),
            )
        } else {
            legacy_bloom
        };
        if let Some(b) = bloom.filter(|b| b.intensity > 0. && shading_mode == ShadingMode::Shaded) {
            if self.bloom.is_none() {
                self.bloom = crate::next_55_hdr_bloom::HdrBloom::new(device).ok();
            }
            if let Some(pass) = &mut self.bloom {
                let _ = pass.record(encoder, &optical_hdr, settings, b, Default::default());
            }
        } else {
            self.bloom = None;
        }
        if let (Some(pass), Some(frame)) = (&self.lens_flare, lens) {
            pass.composite(encoder, &lens_scene_view, frame);
        }
        if let (Some(pass), Some(frame)) = (&mut self.lens_post, &lens_frame) {
            pass.record(
                device,
                encoder,
                &optical_hdr,
                depth_view,
                frame,
                &[crate::lens_post::Effect::Geometry],
            );
        }
        self.post_fx.resolve(encoder, color_view, metered.as_ref());
        // Already resolved display color: only an active authored vignette adds this pass.
        // post_volume exists only for Shaded mode, so diagnostic views remain untouched.
        if let Some(v) = post_volume.filter(|v| v.vignette_intensity > 0.0) {
            let format = color_view.texture().format();
            if crate::volume_vignette::VignettePass::supported(format) {
                if self
                    .volume_vignette
                    .as_ref()
                    .is_none_or(|pass| pass.format() != format)
                {
                    self.volume_vignette =
                        Some(crate::volume_vignette::VignettePass::new(device, format));
                }
                if let Some(pass) = &mut self.volume_vignette {
                    pass.record(
                        device,
                        encoder,
                        color_view,
                        v.vignette_intensity,
                        v.vignette_smoothness,
                    );
                }
            }
        }

        if self.show_grid && !shading_mode.is_surface_debug() {
            // The editor overlay is already authored in display-linear color space. Do not
            // expose/antialias it as world lighting; retain scene depth for proper occlusion.
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Cairn Display Grid"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.grid_pipeline);
            pass.set_bind_group(0, &self.steady_camera.1, &[]);
            pass.draw(0..3, 0..1);
        }
        self.scene_frame_cache = frame_cache;
    }

    /// Renders a single frame to an offscreen `Rgba8UnormSrgb` texture, reads it back to CPU, and saves PNG.
    #[allow(clippy::too_many_arguments)]
    pub fn render_to_png(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        camera: &FlyCamera,
        scene: &Scene,
        shading_mode: ShadingMode,
        output_path: &Path,
    ) -> Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        use crate::next_56_transient_resources::{Budget, Scope, TransientResources, Viewport};
        let extent = Viewport {
            width: w,
            height: h,
        };
        // At least one full capture fits; the pool never exceeds its explicit byte budget.
        let cap = (w as u64 * h as u64 * 4).max(64 << 20);
        let mut pool = match self.capture_pool.take() {
            Some(mut p) => {
                p.resize(extent)?;
                p.set_budget(Budget::shared(cap))?;
                p
            }
            None => TransientResources::new(device, queue, extent, Budget::shared(cap))?,
        };
        let mut frame = pool.begin_frame()?;
        let key = frame.acquire_texture(
            crate::transient_pool::TransientImageDesc {
                width: w,
                height: h,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            }
            .into(),
            Scope::Viewport,
            "Cairn pooled capture",
        )?;
        let view = frame.view(&key)?;
        let depth = DepthTexture::new(device, w, h, "Cairn capture depth");
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Cairn Headless Render Encoder"),
        });
        // A still is a reproducible snapshot; live player time remains untouched.
        let live_probes = self.offline_probes;
        self.offline_probes = true;
        let live_phase = self.water_time_override;
        self.water_time_override = Some(live_phase.unwrap_or(0.0));
        let traced = match shading_mode {
            ShadingMode::PathTraced => self.trace_still(device, queue, [w, h], camera, scene),
            _ => Ok(()),
        };
        self.render_to_view_with_mode(
            device,
            queue,
            &mut encoder,
            view,
            &depth.view,
            w,
            h,
            camera,
            scene,
            shading_mode,
        );
        self.water_time_override = live_phase;
        self.offline_probes = live_probes;
        traced?;
        let copy = crate::capture_readback::Copy::encode(device, &mut encoder, view.texture());
        frame.submit([encoder.finish()]);
        self.capture_pool = Some(pool);
        let rgba = copy.finish(device)?;
        if let Some(parent) = output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        image::save_buffer(output_path, &rgba, w, h, image::ColorType::Rgba8)?;
        Ok(())
    }
}

/// Convenience helper to render a single headless frame using a `GpuContext` (`new_headless`) to PNG.
pub fn render_headless_frame_to_png(
    gpu: &crate::context::GpuContext,
    camera: &FlyCamera,
    scene: &Scene,
    width: u32,
    height: u32,
    output_path: &Path,
) -> Result<()> {
    let mut renderer = SceneRenderer::new(&gpu.device, wgpu::TextureFormat::Rgba8UnormSrgb);
    renderer.render_to_png(
        &gpu.device,
        &gpu.queue,
        width,
        height,
        camera,
        scene,
        ShadingMode::Shaded,
        output_path,
    )
}
