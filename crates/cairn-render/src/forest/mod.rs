//! Procedural woodland. Geometry and placements stay resident until settings change.
mod atlas;
mod bank;
mod bounce;
mod canopy;
mod coverage;
mod current;
pub(crate) use current::RiverCurrent;
mod geometry;
mod horizon;
mod mist;
mod occlusion;
pub(crate) mod rain;
mod wake;
use crate::{instancing::CullingFrustum, scene_cascades::SceneCascades};
use bytemuck::{Pod, Zeroable};
use cairn_scene::ForestSettings;
use geometry::Mesh;
use glam::{Mat4, Vec3};
use std::ops::Range;
use wgpu::util::DeviceExt;

/// Shared by the lighting panel and the Alder Vale capture driver.
pub mod sun_shower {
    use super::*;

    pub const SUN: [f32; 3] = [3.38, 2.71, 1.57];
    pub const AMBIENT: [f32; 3] = [0.157, 0.168, 0.174];
    pub const SKY: [f32; 3] = [0.71, 0.73, 0.75];

    pub fn direction() -> Vec3 {
        Vec3::new(0.44, -0.46, 0.89).normalize()
    }

    pub fn weather(forest: &mut ForestSettings) {
        forest.rain = 0.78;
        forest.cloud_cover = Some(0.48);
    }

    /// Camera stop used by the Golden bend preview and the still capture.
    pub const GOLDEN_BEND: f32 = 0.31;

    /// Rise above the river. Returns eye, target and vertical field of view in degrees.
    pub fn river_flight(t: f32) -> ([f32; 3], [f32; 3], f32) {
        let t = t.clamp(0., 1.);
        let a = t * t * (3. - 2. * t);
        let z = 72. - 32. * t;
        let x = cairn_scene::forest::river_center(z);
        let eye = [x + 7. * a, -2.5 + 46. * a, z];
        let aim = [55. - 65. * a, -8. + 20. * a, -5. - 149. * a];
        (eye, aim, 49. - 12. * a)
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct ForestStats {
    pub trees: u32,
    pub visible_trees: u32,
    /// Subset of visible trees drawn with the two-triangle silhouette.
    pub outline_trees: u32,
    /// Visible backdrop sectors, already included in draws.
    pub hill_draws: u32,
    pub visible_thickets: u32,
    pub visible_shrubs: u32,
    pub visible_ferns: u32,
    pub detailed_ferns: u32,
    pub visible_brambles: u32,
    pub detailed_brambles: u32,
    /// Submitted ground patches grouped by increasing detail, from
    /// distant folded strips to nearby blades with fallen leaves.
    pub grass_patches: [u32; 5],
    /// Of the outer band, patches using only the four distant folds.
    pub distant_grass_patches: u32,
    pub cells: u32,
    pub draws: u32,
    pub triangles: u64,
    pub full_detail_triangles: u64,
    pub resident_bytes: u64,
    pub river_contact_bytes: u64,
    pub river_contacts: u32,
}
struct Field {
    settings: ForestSettings,
    mesh: Mesh,
    backdrop: Option<horizon::Horizon>,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    instances: wgpu::Buffer,
    contacts: Option<wgpu::Buffer>,
    current: Option<RiverCurrent>,
    contact_count: u32,
}
impl Field {
    fn build(
        d: &wgpu::Device,
        q: &wgpu::Queue,
        f: ForestSettings,
        columns: &wgpu::Texture,
        roots: &wgpu::Texture,
        [bank_shade, hill_shade]: [&wgpu::Texture; 2],
        bounce: &bounce::Bounce,
    ) -> Self {
        let mut mesh = Mesh::build(f);
        canopy::upload(q, columns, roots, &mesh);
        bank::upload(q, bank_shade, &mesh);
        bounce.upload(q, &mesh.ground);
        let upload = |contents: &[u8], usage| {
            d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Forest resident geometry"),
                contents,
                usage,
            })
        };
        let vb = upload(
            bytemuck::cast_slice(&mesh.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let ib = upload(
            bytemuck::cast_slice(&mesh.indices),
            wgpu::BufferUsages::INDEX,
        );
        let instances = upload(
            bytemuck::cast_slice(&mesh.instances),
            wgpu::BufferUsages::VERTEX,
        );
        let contact_count = mesh.contacts.len() as u32;
        let contacts = f.river.then(|| wake::upload(d, &mesh.contacts));
        let current = f.river.then(|| {
            RiverCurrent::new(d, q, f, mesh.contacts.iter().map(|r| (r.center, r.radius)))
        });
        mesh.release_upload_data();
        Self {
            contacts,
            current,
            contact_count,
            settings: f,
            backdrop: f
                .horizon
                .then(|| horizon::Horizon::new(d, q, hill_shade, f)),
            mesh,
            vb,
            ib,
            instances,
        }
    }
}
pub(crate) struct Forest {
    field: Field,
    columns: wgpu::Texture,
    roots: wgpu::Texture,
    bank_shade: wgpu::Texture,
    hill_shade: wgpu::Texture,
    mist: mist::CanopyMist,
    bounce: bounce::Bounce,
    groups: Vec<wgpu::BindGroup>,
    params: wgpu::Buffer,
    scene: wgpu::RenderPipeline,
    near_trees: wgpu::RenderPipeline,
    sun_scene: wgpu::RenderPipeline,
    sun_trees: wgpu::RenderPipeline,
    sun_grass: wgpu::RenderPipeline,
    sun_land: wgpu::RenderPipeline,
    grass: wgpu::RenderPipeline,
    brambles: wgpu::RenderPipeline,
    land: wgpu::RenderPipeline,
    sun_bough: wgpu::RenderPipeline,
    sun_stand: wgpu::RenderPipeline,
    local_bough: wgpu::RenderPipeline,
    local_stand: wgpu::RenderPipeline,
    pub local_lights: bool,
    pub lamp_transmission: bool,
    reflection: wgpu::RenderPipeline,
    mirror_land: wgpu::RenderPipeline,
    mirror_trees: wgpu::RenderPipeline,
    mirror_stand: wgpu::RenderPipeline,
    ridge: wgpu::RenderPipeline,
    ridge_mirror: wgpu::RenderPipeline,
    ridge_mrt: Option<wgpu::RenderPipeline>,
    pub(crate) mirror_camera: wgpu::Buffer,
    mrt: Option<wgpu::RenderPipeline>,
    shadow: wgpu::RenderPipeline,
    leaf_shadow: wgpu::RenderPipeline,
    solid_shadow: wgpu::RenderPipeline,
    pub leaf_shadows: bool,
    pub performance: bool,
    rain: rain::Rain,
    eye: Vec3,
    tree_zoom: f32,
    pub stats: ForestStats,
}
// Only the main view draws two representations in these intervals. Pass
// the same endpoints to the shader so CPU culling cannot leave a gap.
const TREE_FADE: [(f32, f32); 2] = [(32., 44.), (86., 110.)];
// Ends of the fine and the medium grass in the main view. Shadows and mirrors stay cheaper.
const GRASS_FINE: (f32, f32) = (20., 14.5);
const GRASS_MEDIUM: (f32, f32) = (42., 31.);
const SHOOT_FADE: (f32, f32) = (8., 14.);
const SHRUB_FADE: (f32, f32) = (5., 9.);
const TREE_SHADE: (f32, f32) = (5., 9.);
const SHRUB_SHADE: (f32, f32) = (3., 5.);
const MAX_LEAF_PITCH: f32 = 0.032;
const THICKET_END: f32 = 44.;
const SHRUB_END: f32 = 76.;
fn source(local: bool) -> String {
    let cone = if local {
        "local_shadow_factor(slot, ray, normal, shadow_sampler)"
    } else {
        "1.0"
    };
    format!(
        "{}\n{}\nfn forest_lamp_cone(slot:u32,ray:vec3f,normal:vec3f)->f32{{return {cone};}}\nconst THICKET_END:f32={THICKET_END:?};\nconst SHRUB_END:f32={SHRUB_END:?};\nconst FOREST_RIVER_LEVEL:f32={:?};\nconst TREE_FADE=vec2f({:?},{:?});\nconst SHOOT_FADE=vec4f({:?},{:?},{:?},{:?});\nconst SHADE_FADE=vec4f({:?},{:?},{:?},{:?});\nconst GRASS_ENDS=vec4f({:?},{:?},{:?},{:?});\n{}",
        crate::forward_source::runtime_source(false, local),
        crate::next_07_screen_reflect::FORWARD_WGSL,
        cairn_scene::forest::RIVER_LEVEL,
        TREE_FADE[0].0,
        TREE_FADE[0].1,
        SHOOT_FADE.0,
        SHOOT_FADE.1,
        SHRUB_FADE.0,
        SHRUB_FADE.1,
        TREE_SHADE.0,
        TREE_SHADE.1,
        SHRUB_SHADE.0,
        SHRUB_SHADE.1,
        GRASS_FINE.0,
        GRASS_FINE.1,
        GRASS_MEDIUM.0,
        GRASS_MEDIUM.1,
        concat!(
            include_str!("forest.wgsl"),
            "\n",
            include_str!("stand.wgsl"),
            "\n",
            include_str!("light.wgsl"),
            "\n",
            include_str!("mist.wgsl"),
            "\n",
            include_str!("bounce.wgsl"),
            "\n",
            include_str!("horizon.wgsl"),
            "\n",
            include_str!("../experimental_water/rain_grid.wgsl"),
            "\n",
            include_str!("rain.wgsl")
        )
    )
}
impl Forest {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        d: &wgpu::Device,
        q: &wgpu::Queue,
        camera: &wgpu::Buffer,
        cascades: &SceneCascades,
        shadow_view: &wgpu::TextureView,
        comparison: &wgpu::Sampler,
        world: &wgpu::BindGroupLayout,
        local: bool,
        ssr: bool,
        settings: ForestSettings,
    ) -> Self {
        let atlas = atlas::create(d, q);
        let surfaces = atlas::surfaces(d, q);
        let lichen = atlas::lichen(d, q);
        let ranks = coverage::upload(d, q);
        let columns = canopy::texture(d);
        let crowns = columns.create_view(&Default::default());
        let roots = canopy::root_texture(d);
        let root_view = roots.create_view(&Default::default());
        let bank_shade = bank::texture(d);
        let bank_view = bank_shade.create_view(&Default::default());
        let hill_shade = horizon::shade::texture(d);
        let hill_view = hill_shade.create_view(&Default::default());
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let shadow_sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Leaf shadow coverage"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let params = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Forest weather and tree detail"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            ty,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Woodland camera"),
            entries: &[
                entry(0, uniform),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(3, uniform),
                entry(
                    4,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                entry(
                    5,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                ),
                entry(6, uniform),
                entry(11, uniform),
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ..entry(
                        19,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    )
                },
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ..entry(
                        16,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    )
                },
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ..entry(
                        17,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                    )
                },
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::VERTEX,
                    ..entry(
                        12,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    )
                },
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ..entry(
                        15,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                    )
                },
                // Irradiance is sampled only by vertices. Keep the fragment
                // texture count unchanged when adding distant crown cover.
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::VERTEX,
                    ..entry(
                        14,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D3,
                            multisampled: false,
                        },
                    )
                },
                wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ..entry(
                        20,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    )
                },
                entry(
                    10,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                ),
                entry(
                    9,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    8,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
            ],
        });
        // A distinct camera prevents the reflected view from overwriting the
        // main view or re-uploading the vegetation each frame.
        let mirror_camera = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Woodland mirror camera"),
            size: std::mem::size_of::<crate::CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Forest"),
            source: wgpu::ShaderSource::Wgsl(source(local).into()),
        });
        let mist = mist::CanopyMist::new(
            d,
            &module,
            camera,
            &params,
            &cascades.receiver,
            (shadow_view, comparison),
            &shadow_sampler,
        );
        let bounce = bounce::Bounce::new(
            d,
            &module,
            camera,
            &cascades.receiver,
            (shadow_view, comparison),
            &shadow_sampler,
            &crowns,
            &atlas,
            &mist,
        );
        let groups = std::iter::once(camera)
            .chain(cascades.cameras())
            .chain(std::iter::once(&mirror_camera))
            .map(|b| {
                d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Woodland view"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: b.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&atlas),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: params.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(&mist.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: mist.frame.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: wgpu::BindingResource::TextureView(&mist.sunlight),
                        },
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: wgpu::BindingResource::TextureView(&crowns),
                        },
                        wgpu::BindGroupEntry {
                            binding: 11,
                            resource: bounce.origin.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 12,
                            resource: wgpu::BindingResource::TextureView(&bounce.ground_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 16,
                            resource: wgpu::BindingResource::TextureView(&root_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 17,
                            resource: wgpu::BindingResource::TextureView(&bank_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 20,
                            resource: wgpu::BindingResource::TextureView(&hill_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 14,
                            resource: wgpu::BindingResource::TextureView(&bounce.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 15,
                            resource: wgpu::BindingResource::TextureView(&lichen),
                        },
                        wgpu::BindGroupEntry {
                            binding: 19,
                            resource: wgpu::BindingResource::TextureView(&ranks),
                        },
                        wgpu::BindGroupEntry {
                            binding: 10,
                            resource: wgpu::BindingResource::TextureView(&surfaces),
                        },
                    ],
                })
            })
            .collect();
        let make = |fs: &str, shadow: bool, targets: &[Option<wgpu::ColorTargetState>]| {
            let hills = fs.starts_with("ridge_");
            let layouts = [Some(&layout), Some(world)];
            let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(fs),
                bind_group_layouts: &layouts[..if shadow { 1 } else { 2 }],
                immediate_size: 0,
            });
            let vertices = wgpu::VertexBufferLayout {
                array_stride: 48,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32x3],
            };
            let instances = wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![4=>Float32x4,5=>Float32x4],
            };
            let terrain = [Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0=>Sint16x2,1=>Sint16x2,2=>Unorm8x4],
            })];
            let foliage = [Some(vertices), Some(instances)];
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(if hills {
                        "ridge_vs"
                    } else if fs == "solid_shadow_vs" {
                        "solid_shadow_vs"
                    } else if fs == "forest_leaf_shadow" {
                        "forest_leaf_shadow_vs"
                    } else if shadow {
                        "forest_shadow_vs"
                    } else if fs == "mirror_tree_fs" {
                        "mirror_tree_vs"
                    } else if fs == "forest_reflected" {
                        "forest_mirror_vs"
                    } else if matches!(
                        fs,
                        "near_tree_fs" | "sun_tree_fs" | "sun_bough_fs" | "local_bough_fs"
                    ) {
                        "near_tree_vs"
                    } else if fs == "mirror_stand_fs" {
                        "mirror_stand_vs"
                    } else if matches!(fs, "sun_stand_fs" | "local_stand_fs") {
                        "sun_stand_vs"
                    } else if matches!(fs, "sun_land_fs" | "land_fs" | "mirror_land_fs") {
                        "land_vs"
                    } else if fs == "bramble_fs" {
                        "bramble_vs"
                    } else if matches!(fs, "sun_grass_fs" | "grass_fs") {
                        "grass_vs"
                    } else {
                        "forest_vs"
                    }),
                    compilation_options: Default::default(),
                    buffers: if hills { &terrain } else { &foliage },
                },
                fragment: (fs != "solid_shadow_vs").then_some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets,
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: crate::DepthTexture::FORMAT,
                    depth_write_enabled: Some(true),
                    // The hills all write the same biased depth, just
                    // ahead of clear sky. The first covered sample wins.
                    // Alpha holes leave the next tree or ridge visible.
                    depth_compare: Some(if hills {
                        wgpu::CompareFunction::Less
                    } else {
                        wgpu::CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: if hills {
                        wgpu::DepthBiasState {
                            constant: -1,
                            ..Default::default()
                        }
                    } else if shadow {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 1.6,
                            clamp: 0.,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let targets = crate::next_07_screen_reflect::color_targets(false);
        let scene = make("forest_fs", false, &targets[..1]);
        let near_trees = make("near_tree_fs", false, &targets[..1]);
        let sun_scene = make("sun_forest_fs", false, &targets[..1]);
        let sun_trees = make("sun_tree_fs", false, &targets[..1]);
        let sun_bough = make("sun_bough_fs", false, &targets[..1]);
        let sun_stand = make("sun_stand_fs", false, &targets[..1]);
        let sun_grass = make("sun_grass_fs", false, &targets[..1]);
        let sun_land = make("sun_land_fs", false, &targets[..1]);
        let grass = make("grass_fs", false, &targets[..1]);
        let brambles = make("bramble_fs", false, &targets[..1]);
        let land = make("land_fs", false, &targets[..1]);
        let reflection = make("forest_reflected", false, &targets[..1]);
        let shadow = make("forest_shadow", true, &[]);
        let leaf_shadow = make("forest_leaf_shadow", true, &[]);
        let mrt = ssr.then(|| make("forest_mrt", false, &targets));
        let ridge = make("ridge_fs", false, &targets[..1]);
        let ridge_mirror = make("ridge_mirror", false, &targets[..1]);
        let ridge_mrt = ssr.then(|| make("ridge_mrt", false, &targets));
        let rain = rain::Rain::new(
            d,
            &module,
            &layout,
            shadow_view,
            comparison,
            &cascades.receiver,
        );
        Self {
            field: Field::build(
                d,
                q,
                settings,
                &columns,
                &roots,
                [&bank_shade, &hill_shade],
                &bounce,
            ),
            bank_shade,
            hill_shade,
            roots,
            bounce,
            columns,
            mist,
            groups,
            params,
            scene,
            near_trees,
            sun_scene,
            sun_trees,
            sun_grass,
            sun_land,
            grass,
            brambles,
            land,
            sun_bough,
            sun_stand,
            local_bough: make("local_bough_fs", false, &targets[..1]),
            local_stand: make("local_stand_fs", false, &targets[..1]),
            local_lights: true,
            lamp_transmission: true,
            reflection,
            mirror_land: make("mirror_land_fs", false, &targets[..1]),
            mirror_trees: make("mirror_tree_fs", false, &targets[..1]),
            mirror_stand: make("mirror_stand_fs", false, &targets[..1]),
            ridge,
            ridge_mirror,
            ridge_mrt,
            mirror_camera,
            shadow,
            leaf_shadow,
            solid_shadow: make("solid_shadow_vs", true, &[]),
            leaf_shadows: true,
            performance: true,
            mrt,
            rain,
            eye: Vec3::ZERO,
            tree_zoom: 1.,
            stats: Default::default(),
        }
    }
    pub(crate) fn river_hidden(&self, eye: Vec3, vp: Mat4) -> bool {
        self.field
            .mesh
            .occluders
            .as_ref()
            .is_some_and(|land| land.hidden(eye, vp))
    }
    pub(crate) fn river_lighting<'a>(
        &'a self,
        cascades: &'a SceneCascades,
        shadow: &'a wgpu::TextureView,
        comparison: &'a wgpu::Sampler,
    ) -> crate::experimental_water::RiverLighting<'a> {
        crate::experimental_water::RiverLighting {
            shadow,
            comparison,
            cascades: &cascades.receiver,
            frame: &self.mist.frame,
            sunlight: &self.mist.sunlight,
            air: &self.mist.view,
            contacts: self.field.contacts.as_ref().expect("generated river field"),
            current: self.field.current.as_ref().expect("generated river field"),
        }
    }
    pub fn diffuse(
        &self,
        profile: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
        queue: &wgpu::Queue,
        enabled: bool,
        transmission: bool,
    ) {
        self.bounce
            .dispatch(profile, queue, self.eye, enabled, transmission);
    }

    pub fn sunlight(&self) -> &wgpu::TextureView {
        &self.mist.sunlight
    }
    pub fn scatter(
        &self,
        profile: &mut crate::next_47_gpu_timestamps::ProfiledFrame<'_>,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        enabled: bool,
        clouds: bool,
    ) {
        let strength = if enabled {
            self.field.settings.mist
        } else {
            0.
        };
        if self.mist.prepare(queue, width, height, strength, clouds) {
            let mut pass = profile.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Canopy scattering"),
                timestamp_writes: None,
            });
            self.mist.dispatch(&mut pass);
        }
    }

    /// The map of objects that stop the rain.
    pub fn rain_cover(&mut self) -> &mut rain::Rain {
        &mut self.rain
    }

    pub fn rain(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        water: Option<&crate::experimental_water::WaterUniform>,
        spray: bool,
    ) {
        self.rain.draw(
            queue,
            encoder,
            color,
            depth,
            &self.groups[0],
            self.field.settings.rain,
            water,
            spray,
        );
    }
    pub fn update(
        &mut self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        f: ForestSettings,
        camera: &cairn_scene::FlyCamera,
        time: f32,
    ) {
        let old = self.field.settings;
        if old
            != (ForestSettings {
                wind: old.wind,
                horizon: old.horizon,
                rain: old.rain,
                mist: old.mist,
                cloud_cover: old.cloud_cover,
                view_distance: old.view_distance,
                ..f
            })
        {
            self.field = Field::build(
                d,
                q,
                f,
                &self.columns,
                &self.roots,
                [&self.bank_shade, &self.hill_shade],
                &self.bounce,
            );
        }
        if f.horizon && self.field.backdrop.is_none() {
            self.field.backdrop = Some(horizon::Horizon::new(d, q, &self.hill_shade, f));
        }
        self.field.settings = f;
        self.eye = camera.position;
        // The mirrored pass uses the same tree geometry. Scissoring the
        // mirror frustum must not select a different silhouette.
        self.tree_zoom = TreeRange::zoom(camera);
        let range = TreeRange {
            zoom: self.tree_zoom,
            distance: f.view_distance,
            horizon: f.horizon,
            performance: self.performance,
        };
        let (start, end) = range.transition();
        q.write_buffer(
            &self.params,
            0,
            bytemuck::cast_slice(&[
                time,
                f.wind,
                f.view_distance,
                f.rain,
                start,
                end,
                range.flat(),
                u32::from(f.horizon) as f32,
                u32::from(self.lamp_transmission) as f32,
                range.meadow(),
                if self.performance {
                    78. * range.zoom
                } else {
                    0.
                },
                u32::from(f.landform == cairn_scene::Landform::Highland) as f32,
            ]),
        );
    }
    pub fn reflect(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        camera: &crate::CameraUniform,
        world: &wgpu::BindGroup,
        culling_vp: Mat4,
    ) {
        queue.write_buffer(&self.mirror_camera, 0, bytemuck::bytes_of(camera));
        self.draw(
            pass,
            culling_vp,
            self.groups.len() - 1,
            Some(world),
            false,
            0.,
        );
    }
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        vp: Mat4,
        group: usize,
        world: Option<&wgpu::BindGroup>,
        mrt: bool,
        shadow_pitch: f32,
    ) -> ForestStats {
        let field = &self.field;
        let shadow = world.is_none();
        let reflected = group == self.groups.len() - 1;
        let primary = !shadow && !reflected && !mrt;
        let bough = if self.local_lights {
            &self.local_bough
        } else {
            &self.sun_bough
        };
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Batch {
            Trees,
            Plants,
            Grass,
            Brambles,
            Land,
        }
        let mut batch = if primary { Batch::Trees } else { Batch::Plants };
        let grass_indices = field.mesh.fern.start..field.mesh.shore_grass[4].end;
        let detailed = shadow && self.leaf_shadows && leaf_tile(group, shadow_pitch);
        // Precompile both lighting variants. Mirror geometry has its own
        // clipping plane and vertex path. Only fully opaque terrain and
        // stones can bypass the fragment shader when casting shadows.
        let (trees, scene, grass, land) = if shadow {
            let caster = if detailed {
                &self.leaf_shadow
            } else {
                &self.shadow
            };
            (caster, caster, caster, &self.solid_shadow)
        } else if reflected {
            (
                &self.mirror_trees,
                &self.reflection,
                &self.reflection,
                &self.mirror_land,
            )
        } else if self.local_lights {
            (&self.near_trees, &self.scene, &self.grass, &self.land)
        } else {
            (
                &self.sun_trees,
                &self.sun_scene,
                &self.sun_grass,
                &self.sun_land,
            )
        };
        pass.set_pipeline(if mrt {
            self.mrt.as_ref().unwrap()
        } else if primary {
            trees
        } else {
            scene
        });
        if let Some(world) = world {
            pass.set_bind_group(1, world, &[]);
        }
        pass.set_bind_group(0, &self.groups[group], &[]);
        pass.set_vertex_buffer(0, field.vb.slice(..));
        pass.set_vertex_buffer(1, field.instances.slice(..));
        pass.set_index_buffer(field.ib.slice(..), wgpu::IndexFormat::Uint32);
        if detailed {
            leaf_casters(&field.mesh, self.eye, vp, |indices, roots| {
                pass.draw_indexed(indices, 0, roots);
            });
        }
        let mut split_draws = 0;
        // Hold the conservative far runs until terrain has filled depth.
        // Preserve the planner's front-to-back order within this one pass.
        let mut stands = Vec::new();
        let range = TreeRange {
            zoom: self.tree_zoom,
            distance: if reflected && !field.settings.horizon {
                field.settings.view_distance.min(220.)
            } else {
                field.settings.view_distance
            },
            horizon: field.settings.horizon && !shadow,
            performance: self.performance,
        };
        let mut stats = plan_view(
            &field.mesh,
            self.eye,
            vp,
            range,
            shadow || reflected,
            shadow_pitch,
            |idx, inst| {
                // Stay in root order. Splitting locally keeps the next trunk
                // behind the foliage of the previous tree in the depth buffer.
                if batch == Batch::Trees
                    && primary
                    && let Some(mid) = field.mesh.families.iter().find_map(|f| f.bough_start(&idx))
                {
                    pass.draw_indexed(idx.start..mid, 0, inst.clone());
                    pass.set_pipeline(bough);
                    pass.draw_indexed(mid..idx.end, 0, inst);
                    pass.set_pipeline(trees);
                    split_draws += 1;
                    return;
                }
                if (primary || reflected) && (idx == field.mesh.far || idx == field.mesh.outline) {
                    stands.push((idx, inst));
                    return;
                }
                if !mrt {
                    // Index ranges are stable across the interleaved cells in
                    // all three views. Keep cutouts grouped for shadow draws.
                    let next = if idx.start >= grass_indices.end {
                        Batch::Land
                    } else if shadow {
                        Batch::Plants
                    } else if idx.start < field.mesh.sedge.start {
                        Batch::Trees
                    } else if primary && grass_indices.contains(&idx.start) {
                        if idx == field.mesh.bramble || idx == field.mesh.bramble_fine {
                            Batch::Brambles
                        } else {
                            Batch::Grass
                        }
                    } else {
                        Batch::Plants
                    };
                    if next != batch {
                        pass.set_pipeline(match next {
                            Batch::Trees => trees,
                            Batch::Plants => scene,
                            Batch::Grass => grass,
                            Batch::Brambles => &self.brambles,
                            Batch::Land => land,
                        });
                        batch = next;
                    }
                }
                pass.draw_indexed(idx, 0, inst);
            },
        );
        if !stands.is_empty() {
            pass.set_pipeline(if reflected {
                &self.mirror_stand
            } else if self.local_lights {
                &self.local_stand
            } else {
                &self.sun_stand
            });
            for (indices, roots) in stands {
                pass.draw_indexed(indices, 0, roots);
            }
        }
        stats.draws += split_draws;
        stats.resident_bytes = field.vb.size() + field.ib.size() + field.instances.size();
        stats.river_contacts = field.contact_count;
        stats.river_contact_bytes = field.contacts.as_ref().map_or(0, wgpu::Buffer::size);
        if let Some(hills) = &field.backdrop {
            stats.resident_bytes += hills.size();
            if field.settings.horizon && !shadow {
                let pipeline = if reflected {
                    &self.ridge_mirror
                } else if mrt {
                    self.ridge_mrt.as_ref().unwrap()
                } else {
                    &self.ridge
                };
                let before = stats.draws;
                hills.draw(pass, pipeline, self.eye, vp, &mut stats);
                stats.hill_draws = stats.draws - before;
            }
        }
        stats
    }
}
/// Clip individual plants in expensive nearby batches. Contiguous roots
/// still share a draw, with no CPU repacking or GPU buffer updates.
fn filtered_runs(
    range: Range<u32>,
    mut keep: impl FnMut(u32) -> bool,
    mut emit: impl FnMut(Range<u32>),
) {
    let end = range.end;
    let mut first = None;
    for id in range {
        if keep(id) {
            first.get_or_insert(id);
        } else if let Some(begin) = first.take() {
            emit(begin..id);
        }
    }
    if let Some(begin) = first {
        emit(begin..end);
    }
}
// The first cascade uses camera bind group 1. The single sun map and
// the main camera share group 0, even when the map has a fine pitch.
fn leaf_tile(group: usize, pitch: f32) -> bool {
    group == 1 && pitch > 0. && pitch < MAX_LEAF_PITCH
}

// Use the light's frustum, including branches outside the main image.
// The matching cluster remains in the normal batch and is clipped per
// bud in forest_leaf_shadow_vs. Do not duplicate the woody base meshes.
fn leaf_casters(mesh: &Mesh, eye: Vec3, vp: Mat4, mut draw: impl FnMut(Range<u32>, Range<u32>)) {
    let frustum = CullingFrustum::from_view_proj(vp);
    let eye = glam::vec2(eye.x, eye.z);
    for cell in &mesh.cells {
        let center = (cell.min + cell.max) * 0.5;
        if eye.distance_squared(glam::vec2(center.x, center.z)) >= (TREE_SHADE.1 + 23.).powi(2)
            || !frustum.intersects_aabb(cell.min, cell.max)
        {
            continue;
        }
        for (i, bound) in cell.tree_bounds.iter().enumerate() {
            if eye.distance_squared(bound.root) < TREE_SHADE.1.powi(2) && bound.visible(&frustum) {
                let id = cell.trees.start + i as u32;
                let family = &mesh.families[cell.tree_ends.partition_point(|end| *end <= id)];
                let range = family.visible_sprigs(&cell.tree_pose[i], *bound, &frustum);
                draw(range, id..id + 1);
            }
        }
        for (bounds, range, idx) in [
            (&cell.shrub_bounds, &cell.shrubs, &mesh.shoots),
            (&cell.thicket_bounds, &cell.thickets, &mesh.canes),
        ] {
            filtered_runs(
                range.clone(),
                |id| {
                    let b = bounds[(id - range.start) as usize];
                    b.root.distance_squared(eye) < SHRUB_SHADE.1.powi(2) && b.visible(&frustum)
                },
                |ids| draw(idx.clone(), ids),
            );
        }
    }
}
// Coarser sun tiles often contain trees close to the camera. Choose
// the finest useful caster for the actual light-space texel footprint.
fn tree_distances(auxiliary: bool, shadow_pitch: f32) -> (f32, f32) {
    if !auxiliary {
        (TREE_FADE[0].1, TREE_FADE[1].1)
    } else if shadow_pitch >= 0.17 {
        (0., 0.)
    } else if shadow_pitch >= 0.068 {
        (0., 54.)
    } else if shadow_pitch >= MAX_LEAF_PITCH {
        (0., 74.)
    } else {
        (27., 74.)
    }
}
/// The cell centre is sufficient outside a transition ring. Inside a ring
/// split at individual roots so an entire 32 m stand never pops together.
fn tree_runs(
    cell: &geometry::Cell,
    center: glam::Vec2,
    d: f32,
    distance: f32,
    (near, mid): (f32, f32),
    mut emit: impl FnMut(usize, Range<u32>),
) {
    let lod = |distance_sq: f32| {
        if distance_sq > distance * distance {
            3
        } else if distance_sq < near * near {
            0
        } else if distance_sq < mid * mid {
            1
        } else {
            2
        }
    };
    // The furthest possible distance from centre is sqrt(2)*16 m.
    let mut tier = lod((d - 23.).max(0.).powi(2));
    if tier == lod((d + 23.).powi(2)) {
        if tier != 3 && !cell.trees.is_empty() {
            emit(tier, cell.trees.clone());
        }
        return;
    }
    let mut begin = cell.trees.start;
    for (i, p) in cell.tree_bounds.iter().enumerate() {
        let next = lod(p.root.distance_squared(center));
        if next != tier {
            let id = cell.trees.start + i as u32;
            if tier != 3 && begin < id {
                emit(tier, begin..id);
            }
            tier = next;
            begin = id;
        }
    }
    if tier != 3 && begin < cell.trees.end {
        emit(tier, begin..cell.trees.end);
    }
}
// Only full-size patches have an extended band. Match forest_vertex:
// looking down, the overhead meadow maps take over at the old 56 m.
#[derive(Clone, Copy, Default)]
struct Swath {
    compact: bool,
    small_start: u32,
    end: f32,
}
impl Swath {
    fn contains(self, id: u32, d2: f32, height: f32) -> bool {
        id < self.small_start && d2 < self.end * self.end && height.abs() < 56.
    }
}
const SWATH: usize = 6;
// Ground detail levels are nested index prefixes. Merge adjacent patches
// with the same prefix into one draw, including all three bands up close.
fn patch_runs(
    bounds: &[glam::Vec4],
    offset: u32,
    eye: Vec3,
    frustum: &CullingFrustum,
    auxiliary: bool,
    swath: Swath,
    mut emit: impl FnMut(usize, Range<u32>),
) {
    let medium = if auxiliary {
        GRASS_MEDIUM.1
    } else {
        GRASS_MEDIUM.0
    };
    let mut previous = 0;
    let mut start = offset;
    for (i, bound) in bounds.iter().enumerate() {
        let p = bound.truncate();
        let delta = p - eye;
        let d2 = if auxiliary {
            delta.x * delta.x + delta.z * delta.z
        } else {
            delta.length_squared()
        };
        let mut tier = if !auxiliary && d2 < 8. * 8. {
            5
        } else if !auxiliary && d2 < 10.5 * 10.5 {
            4
        } else if !auxiliary && d2 < GRASS_FINE.0 * GRASS_FINE.0 {
            3
        } else if auxiliary
            && swath.compact
            && (12. * 12. ..GRASS_MEDIUM.1 * GRASS_MEDIUM.1).contains(&d2)
        {
            1
        } else if d2 < medium * medium {
            2
        } else if !auxiliary && d2 < 56. * 56. {
            1
        } else if !auxiliary && swath.contains(offset + i as u32, d2, delta.y) {
            SWATH
        } else {
            0
        };
        if tier != 0 && !frustum.intersects_sphere(p, bound.w) {
            tier = 0;
        }
        if tier != previous {
            let id = offset + i as u32;
            if previous != 0 {
                emit(previous, start..id);
            }
            start = id;
            previous = tier;
        }
    }
    if previous != 0 {
        emit(previous, start..offset + bounds.len() as u32);
    }
}
// The distance slider controls ordinary trees. Inside the horizon,
// leaves beyond it keep one silhouette per real root until the far clip.
#[derive(Clone, Copy)]
struct TreeRange {
    zoom: f32,
    distance: f32,
    horizon: bool,
    performance: bool,
}
impl TreeRange {
    fn zoom(camera: &cairn_scene::FlyCamera) -> f32 {
        if camera.is_2d {
            return 1.;
        }
        // Retain more relief below a 30-degree vertical field of view.
        (0.268 / (0.5 * camera.fov_y_radians).tan().max(0.001)).clamp(1., 1.5)
    }
    fn transition(self) -> (f32, f32) {
        let (start, end) = TREE_FADE[1];
        if !self.horizon {
            return (start, end);
        }
        let limit = self.distance.min(end);
        ((limit - (end - start)).max(TREE_FADE[0].1), limit)
    }
    fn meadow(self) -> f32 {
        (104. * self.zoom).min(self.distance)
    }
    fn flat(self) -> f32 {
        // Keep the entire 48..500 m slider useful. The last bend
        // starts beyond the middle tier even at the lowest setting.
        ((148. + 0.38 * (self.distance - 48.)) * self.zoom).min(400.)
    }
}

// Unit tests of the original limited mode also cover scenes without hills.
#[cfg(test)]
fn plan(
    m: &Mesh,
    eye: Vec3,
    vp: Mat4,
    distance: f32,
    auxiliary: bool,
    shadow_pitch: f32,
    submit: impl FnMut(Range<u32>, Range<u32>),
) -> ForestStats {
    plan_view(
        m,
        eye,
        vp,
        TreeRange {
            distance,
            zoom: 1.,
            horizon: false,
            performance: false,
        },
        auxiliary,
        shadow_pitch,
        submit,
    )
}
fn plan_view(
    m: &Mesh,
    eye: Vec3,
    vp: Mat4,
    range: TreeRange,
    auxiliary: bool,
    shadow_pitch: f32,
    mut submit: impl FnMut(Range<u32>, Range<u32>),
) -> ForestStats {
    let frustum = CullingFrustum::from_view_proj(vp);
    let mut stats = ForestStats::default();
    // Cover nearby fragments first. The depth test can then reject distant
    // canopies without shading every layer behind a hillside or dense stand.
    let mut visible = Vec::with_capacity(m.cells.len());
    for cell in &m.cells {
        stats.trees += cell.trees.len() as u32;
        if !frustum.intersects_aabb(cell.min, cell.max) {
            continue;
        }
        let offset = (cell.min + cell.max) * 0.5 - eye;
        visible.push((offset.x.hypot(offset.z), cell));
    }
    if shadow_pitch > 0. {
        // Minimize repeated depth writes in dense stands facing the sun.
        let z = vp.row(2).truncate();
        visible.sort_unstable_by(|(_, a), (_, b)| {
            z.dot(a.min + a.max).total_cmp(&z.dot(b.min + b.max))
        });
    } else {
        // Mirrored cameras benefit from early depth rejection too.
        visible.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    }
    let distance = range.distance;
    let compact = auxiliary && range.performance;
    let (near, mid) = if compact && shadow_pitch == 0. {
        // The river reflection is at most 40% of the main view at 1080p.
        // Preserve the silhouette of each planted root, even at the rim.
        (12. * range.zoom, 41. * range.zoom)
    } else if compact && shadow_pitch >= 0.065 {
        (0., 0.)
    } else if compact && shadow_pitch >= MAX_LEAF_PITCH {
        (0., 34.)
    } else if compact {
        (15., 56.)
    } else {
        tree_distances(auxiliary, shadow_pitch)
    };
    let (fade_start, fade_end) = range.transition();
    let distances = (near, mid.min(fade_end));
    let limit = if range.horizon {
        f32::INFINITY
    } else {
        distance
    };
    let mut draw = |idx: &Range<u32>, inst: &Range<u32>, full_indices: Option<usize>| {
        if inst.is_empty() {
            return;
        }
        stats.full_detail_triangles +=
            (full_indices.unwrap_or_else(|| idx.len() * inst.len()) / 3) as u64;
        stats.triangles += (idx.len() / 3 * inst.len()) as u64;
        stats.draws += 1;
        submit(idx.clone(), inst.clone());
    };
    if !auxiliary {
        // Cell centres can be 23 m away from the first leaves. Draw the
        // small number of nearby shoots across cell boundaries front to
        // back so that their opaque pixels shield the layers behind them.
        // Sort the first tier by individual roots too. A tree at the
        // far edge of the closest cell can obscure several nearer crowns
        // in another cell if its fragments reach the GPU first.
        let mut detail = Vec::new();
        let eye_xz = glam::vec2(eye.x, eye.z);
        for &(d, cell) in &visible {
            if d >= distances.0 + 23. {
                break;
            }
            for (i, bound) in cell.tree_bounds.iter().enumerate() {
                let d2 = bound.root.distance_squared(eye_xz);
                if d2 < distances.0.powi(2) && d2 <= distance.powi(2) && bound.visible(&frustum) {
                    let id = cell.trees.start + i as u32;
                    let family = &m.families[cell.tree_ends.partition_point(|end| *end <= id)];
                    stats.visible_trees += 1;
                    if d2 < SHOOT_FADE.1.powi(2) {
                        let sprigs = family.visible_sprigs(&cell.tree_pose[i], *bound, &frustum);
                        detail.push((d2, sprigs, id, Some(family.sprigs.len())));
                    }
                    let near = family.facing(eye_xz - bound.root, cell.tree_pose[i].yaw);
                    detail.push((d2, near.clone(), id, None));
                    if d2 >= TREE_FADE[0].0.powi(2) {
                        detail.push((d2, family.mid.clone(), id, Some(0)));
                    }
                }
            }
            if d < SHRUB_FADE.1 + 23. {
                for (bounds, first, mesh) in [
                    (&cell.shrub_bounds, cell.shrubs.start, &m.shoots),
                    (&cell.thicket_bounds, cell.thickets.start, &m.canes),
                ] {
                    for (i, bound) in bounds.iter().enumerate() {
                        let d2 = bound.root.distance_squared(eye_xz);
                        if d2 < SHRUB_FADE.1 * SHRUB_FADE.1 && bound.visible(&frustum) {
                            detail.push((d2, mesh.clone(), first + i as u32, None));
                        }
                    }
                }
            }
        }
        // Retain insertion order at a shared root: shoots precede the
        // near crown, which precedes its transition partner.
        detail.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, idx, id, full_indices) in detail {
            draw(&idx, &(id..id + 1), full_indices);
        }
    }
    for (d, cell) in visible {
        stats.cells += 1;
        let land = frustum.intersects_aabb(cell.land_min, cell.land_max);
        // On the nearest patches, draw grass before the multiple soil
        // and normal layers behind it. Keep the early terrain occluder
        // for distant hills, shadows, mirrors and vegetation cutoffs.
        let delay_land = land && !auxiliary && d < 36. && d <= distance + 24. && shadow_pitch == 0.;
        if land && !delay_land {
            draw(&cell.land, &(0..1), None);
        }
        if d > limit + 24. {
            continue;
        }
        // A cell can switch its entire far run after the last root is
        // planar. Use the main camera's threshold for mirrors as well.
        let flat = if compact {
            shadow_pitch > 0. || d >= 78. * range.zoom + 23.
        } else {
            range.horizon && d >= range.flat() + 23.
        };
        tree_runs(
            cell,
            glam::vec2(eye.x, eye.z),
            d,
            limit,
            distances,
            |tier, r| {
                if tier == 0 && !auxiliary {
                    return;
                }
                let batches = cell.batches(r.clone());
                if tier == 2 {
                    stats.visible_trees += r.len() as u32;
                    let full = batches
                        .iter()
                        .zip(&m.families)
                        .map(|(r, t)| r.len() * t.near.len())
                        .sum();
                    if flat {
                        stats.outline_trees += r.len() as u32;
                        draw(&m.outline, &r, Some(full));
                    } else {
                        draw(&m.far, &r, Some(full));
                    }
                    return;
                }
                for (range, family) in batches.into_iter().zip(&m.families) {
                    if range.is_empty() {
                        continue;
                    }
                    let geometry::TreeTemplate { near, mid, .. } = family;
                    filtered_runs(
                        range,
                        |id| cell.tree_bounds[(id - cell.trees.start) as usize].visible(&frustum),
                        |batch| {
                            stats.visible_trees += batch.len() as u32;
                            draw([near, mid][tier], &batch, Some(batch.len() * near.len()));
                            let start = if tier == 1 {
                                fade_start
                            } else {
                                TREE_FADE[0].0
                            };
                            if !auxiliary && d + 23. >= start {
                                // Count actual triangles, but only one full-detail
                                // equivalent and one visible root per tree.
                                filtered_runs(
                                    batch,
                                    |id| {
                                        let bound =
                                            cell.tree_bounds[(id - cell.trees.start) as usize];
                                        bound.root.distance_squared(glam::vec2(eye.x, eye.z))
                                            >= start * start
                                    },
                                    |r| draw([mid, &m.far][tier], &r, Some(0)),
                                );
                            }
                        },
                    );
                }
            },
        );
        if d > distance + 24. {
            continue;
        }
        // Keep only visible roots, including in the interior of a batch.
        // The same limits drive the shader's growth and soil imprint.
        for (roots, bounds, geometry, end, pitch, count) in [
            (
                &cell.thickets,
                &cell.thicket_bounds,
                &m.thicket,
                THICKET_END,
                0.08,
                &mut stats.visible_thickets,
            ),
            (
                &cell.shrubs,
                &cell.shrub_bounds,
                &m.shrub,
                SHRUB_END,
                0.17,
                &mut stats.visible_shrubs,
            ),
        ] {
            let outer = if compact { end.min(32.) } else { end }.min(distance);
            if d >= outer + 23. || shadow_pitch >= pitch || roots.is_empty() {
                continue;
            }
            let eye_xz = glam::vec2(eye.x, eye.z);
            let cutoff = outer * outer;
            filtered_runs(
                roots.clone(),
                |id| {
                    let b = bounds[(id - roots.start) as usize];
                    b.root.distance_squared(eye_xz) < cutoff && b.visible(&frustum)
                },
                |range| {
                    *count += range.len() as u32;
                    draw(geometry, &range, None);
                },
            );
        }
        // Very thin ground cover casts unstable subpixel shadows in the
        // coarse cascades. Keep sedge clumps for one additional level.
        let grass_end = if auxiliary {
            31.
        } else {
            range.meadow().max(56.)
        };
        if shadow_pitch < 0.08 && d < grass_end + 23. {
            if !cell.sedges.is_empty() {
                patch_runs(
                    &cell.sedge_bounds,
                    cell.sedges.start,
                    eye,
                    &frustum,
                    auxiliary,
                    Swath::default(),
                    |tier, r| {
                        let geometry = if tier >= 3 { &m.sedge } else { &m.sedge_mid };
                        draw(geometry, &r, None);
                    },
                );
            }
            if shadow_pitch >= 0.046 || (compact && shadow_pitch >= MAX_LEAF_PITCH) {
                continue;
            }
            // The close surfaces collapse onto their coarse geometry.
            // Submit each root once, including in the shadow and mirror views.
            if d < THICKET_END + 23. && (!compact || d < 40.) {
                for (roots, bounds, coarse, fine, visible, detailed) in [
                    (
                        &cell.ferns,
                        &cell.fern_bounds,
                        &m.fern,
                        &m.fern_fine,
                        &mut stats.visible_ferns,
                        &mut stats.detailed_ferns,
                    ),
                    (
                        &cell.brambles,
                        &cell.bramble_bounds,
                        &m.bramble,
                        &m.bramble_fine,
                        &mut stats.visible_brambles,
                        &mut stats.detailed_brambles,
                    ),
                ] {
                    if roots.is_empty() {
                        continue;
                    }
                    for detail in [true, false] {
                        if detail && (auxiliary || d > 8. + 23.) {
                            continue;
                        }
                        filtered_runs(
                            roots.clone(),
                            |id| {
                                let b = bounds[(id - roots.start) as usize];
                                let delta = b.truncate() - eye;
                                // Root shade and growth both use horizontal
                                // distance, even when the camera is overhead.
                                // The folded surface is only needed up close.
                                let horizontal_sq = delta.x * delta.x + delta.z * delta.z;
                                let reach = if compact { 17. } else { THICKET_END };
                                horizontal_sq < reach.min(distance).powi(2)
                                    && (delta.length_squared() < 8. * 8. && !auxiliary) == detail
                                    && frustum.intersects_sphere(b.truncate(), b.w)
                            },
                            |range| {
                                let n = range.len() as u32;
                                *visible += n;
                                if detail {
                                    *detailed += n;
                                }
                                draw(if detail { fine } else { coarse }, &range, None);
                            },
                        );
                    }
                }
            }
            patch_runs(
                &cell.herb_bounds,
                cell.herbs.start,
                eye,
                &frustum,
                auxiliary,
                Swath {
                    compact,
                    small_start: cell.small_start,
                    end: range.meadow(),
                },
                |tier, r| {
                    if tier == SWATH {
                        stats.grass_patches[0] += r.len() as u32;
                        stats.distant_grass_patches += r.len() as u32;
                        draw(&m.swath, &r, None);
                        return;
                    }
                    stats.grass_patches[tier - 1] += r.len() as u32;
                    let split = cell.small_start.clamp(r.start, r.end);
                    let shore = cell.shore_start.clamp(split, r.end);
                    let end = [
                        m.grass.end,
                        m.herb.end,
                        m.thin_end,
                        m.blades.end,
                        m.litter.end,
                    ][tier - 1];
                    let small_end = [
                        m.small_grass.end,
                        m.small_herb.end,
                        m.small_thin_end,
                        m.small_blades.end,
                        m.small_litter.end,
                    ][tier - 1];
                    let full = m.grass.start..end;
                    let geometry = if range.performance && range.zoom <= 1. && matches!(tier, 3 | 4)
                    {
                        &m.meadow_lod[tier - 3]
                    } else {
                        &full
                    };
                    draw(geometry, &(r.start..split), None);
                    draw(&(m.small_grass.start..small_end), &(split..shore), None);
                    draw(&m.shore_grass[tier - 1], &(shore..r.end), None);
                },
            );
        }
        if delay_land {
            draw(&cell.land, &(0..1), None);
        }
    }
    stats
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grass_culls_behind_the_camera_and_respects_height_and_auxiliary_views() {
        let frustum = CullingFrustum::from_view_proj(Mat4::perspective_rh(1.2, 1.8, 0.1, 100.));
        let bounds =
            [6., 8., -10., 10., 10.5, 22., 43., 55., 60.].map(|d| glam::vec4(0., 0., -d, 2.5));
        let collect = |eye, aux| {
            let mut runs = Vec::new();
            patch_runs(
                &bounds,
                7,
                eye,
                &frustum,
                aux,
                Swath::default(),
                |tier, r| runs.push((tier, r)),
            );
            runs
        };
        assert_eq!(
            collect(Vec3::ZERO, false),
            vec![
                (5, 7..8),
                (4, 8..9),
                (4, 10..11),
                (3, 11..12),
                (2, 12..13),
                (1, 13..15)
            ]
        );
        assert_eq!(collect(Vec3::ZERO, true), vec![(2, 7..9), (2, 10..13)]);
        assert_eq!(collect(Vec3::Y * 43., false), vec![(1, 7..9), (1, 10..13)]);
    }

    #[test]
    fn compact_grass_only_shortens_the_inner_auxiliary_band() {
        let frustum = CullingFrustum::from_view_proj(Mat4::perspective_rh(1.2, 1.8, 0.1, 100.));
        let bounds = [11.99, 12., 30.99, 31.].map(|d| glam::vec4(0., 0., -d, 2.5));
        let run = |auxiliary, compact| {
            let mut runs = Vec::new();
            patch_runs(
                &bounds,
                0,
                Vec3::ZERO,
                &frustum,
                auxiliary,
                Swath {
                    compact,
                    ..Swath::default()
                },
                |tier, r| runs.push((tier, r)),
            );
            runs
        };
        assert_eq!(run(false, false), run(false, true));
        assert_eq!(run(true, false), [(2, 0..3)]);
        assert_eq!(run(true, true), [(2, 0..1), (1, 1..3)]);
    }

    #[test]
    fn outer_meadow_excludes_river_tiles_overhead_and_auxiliary_views() {
        let frustum = CullingFrustum::from_view_proj(Mat4::perspective_rh(1.4, 1.8, 0.1, 200.));
        let bounds = [56., 103., 104., 150., 157., 65.].map(|d| glam::vec4(0., 0., -d, 2.5));
        let run = |zoom, distance, height, aux| {
            let end = TreeRange {
                zoom,
                distance,
                horizon: false,
                performance: false,
            }
            .meadow();
            let mut runs = Vec::new();
            patch_runs(
                &bounds,
                4,
                Vec3::Y * height,
                &frustum,
                aux,
                Swath {
                    compact: false,
                    small_start: 9,
                    end,
                },
                |tier, r| runs.push((tier, r)),
            );
            runs
        };
        assert_eq!(run(1., 430., 0., false), [(SWATH, 4..6)]);
        assert_eq!(run(1.5, 430., 0., false), [(SWATH, 4..8)]);
        assert_eq!(run(1.5, 60., 0., false), [(SWATH, 4..5)]);
        assert!(run(1.5, 430., 56., false).is_empty());
        assert!(run(1.5, 430., 0., true).is_empty());
    }

    #[test]
    fn near_details_merge_neighbors_and_flush_the_last_run() {
        let roots = [0., 0.4, 1.1, 0.2, 0.3, 1.0, 0.5].map(|x| glam::vec2(x, 0.));
        let mut draws = Vec::new();
        filtered_runs(
            11..18,
            |id| roots[(id - 11) as usize].length_squared() < 1.,
            |r| draws.push(r),
        );
        assert_eq!(draws, vec![11..13, 14..16, 17..18]);
    }

    #[test]
    fn short_tree_distance_preserves_the_ground_and_disabled_vegetation_is_empty() {
        let camera = cairn_scene::FlyCamera::default();
        let mesh = Mesh::build(ForestSettings {
            density: 0.,
            understory: 0.,
            river: false,
            ..Default::default()
        });
        let budget = |d| {
            plan(
                &mesh,
                camera.position,
                camera.view_projection_matrix(1.78),
                d,
                false,
                0.,
                |_, _| {},
            )
        };
        let near = budget(48.);
        let far = budget(500.);
        assert_eq!(near.triangles, far.triangles);
        assert!(near.triangles > 0);
        // The padded canopy bounds can reach into view above, behind
        // or beside terrain that lies completely outside the frustum.
        let frustum = CullingFrustum::from_view_proj(camera.view_projection_matrix(1.78));
        let visible = mesh
            .cells
            .iter()
            .filter(|cell| frustum.intersects_aabb(cell.land_min, cell.land_max))
            .count();
        assert_eq!(near.draws as usize, visible);
        assert!(near.draws < near.cells);
        assert_eq!(mesh.instances.len(), 1);
        assert_eq!(near.trees, 0);
    }

    #[test]
    fn leaf_shadow_batches_match_visible_roots_once_after_upload() {
        assert!(leaf_tile(1, 0.018));
        for (group, pitch) in [(0, 0.018), (2, 0.018), (1, 0.), (1, MAX_LEAF_PITCH)] {
            assert!(!leaf_tile(group, pitch));
        }
        let mut mesh = Mesh::build(Default::default());
        mesh.release_upload_data();
        let mut seen = [false; 3];
        for (x, z) in [
            (-31., -19.),
            (-18., -13.),
            (32., -32.),
            (-63., 63.),
            (1., -32.),
        ] {
            let eye = Vec3::new(x, 0., z);
            let vp = Mat4::orthographic_rh(-4., 4., -6., 6., 0.1, 150.)
                * Mat4::look_at_rh(eye + Vec3::Y * 75., eye, Vec3::NEG_Z);
            let frustum = CullingFrustum::from_view_proj(vp);
            let mut expected = Vec::new();
            for cell in &mesh.cells {
                for (kind, (range, bounds, radius)) in [
                    (&cell.trees, &cell.tree_bounds, TREE_SHADE.1),
                    (&cell.shrubs, &cell.shrub_bounds, SHRUB_SHADE.1),
                    (&cell.thickets, &cell.thicket_bounds, SHRUB_SHADE.1),
                ]
                .into_iter()
                .enumerate()
                {
                    for (id, bound) in range.clone().zip(bounds) {
                        if bound.visible(&frustum) && bound.root.distance(glam::vec2(x, z)) < radius
                        {
                            seen[kind] = true;
                            expected.push((kind, id));
                        }
                    }
                }
            }
            let mut actual = Vec::new();
            leaf_casters(&mesh, eye, vp, |idx, roots| {
                assert!(!idx.is_empty());
                let kind = if idx == mesh.shoots {
                    1
                } else if idx == mesh.canes {
                    2
                } else {
                    assert!(
                        mesh.families
                            .iter()
                            .any(|t| t.sprigs.start == idx.start && t.sprigs.end >= idx.end)
                    );
                    0
                };
                actual.extend(roots.map(|id| (kind, id)));
            });
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected);
        }
        assert_eq!(seen, [true; 3]);
    }

    #[test]
    fn shadow_resolution_changes_only_auxiliary_detail() {
        let camera = cairn_scene::FlyCamera::default();
        let vp = camera.view_projection_matrix(1.78);
        let mut mesh = Mesh::build(Default::default());
        mesh.release_upload_data();
        let budget = |pitch| plan(&mesh, camera.position, vp, 430., true, pitch, |_, _| {});
        let fine = budget(0.018);
        let mid = budget(0.05);
        let coarse = budget(0.23);
        assert!(fine.triangles > mid.triangles && mid.triangles > coarse.triangles);
        assert_eq!(fine.trees, coarse.trees);
        assert_eq!(fine.cells, coarse.cells);
        assert!(coarse.visible_trees > 0);
        assert_eq!(tree_distances(false, 0.25), tree_distances(false, 0.));
        assert_eq!(tree_distances(true, 0.), (27., 74.));
    }

    #[test]
    fn forest_shader_and_budget() {
        for local in [true, false] {
            crate::validate_wgsl_source(&source(local), "forest").unwrap();
        }
        let mut mesh = Mesh::build(Default::default());
        assert_eq!(mesh.grass.end, mesh.herb.start);
        assert_eq!(mesh.herb.end, mesh.blades.start);
        // Every transition cell has the same result as a per-tree distance
        // check, with no gaps, duplicates or clipped roots reintroduced.
        for cell in &mesh.cells {
            let c = (cell.min + cell.max) * 0.5;
            let center = glam::vec2(c.x, c.z);
            for (auxiliary, near, mid) in
                [(true, 27., 74.), (false, TREE_FADE[0].1, TREE_FADE[1].1)]
            {
                for d in [0., 27., 39., 65., 74., 106., 120., 151., 200.] {
                    let eye = center + glam::Vec2::X * d;
                    let mut actual = Vec::new();
                    tree_runs(
                        cell,
                        eye,
                        d,
                        151.,
                        tree_distances(auxiliary, 0.),
                        |tier, r| actual.extend(r.map(|id| (tier, id))),
                    );
                    let expected: Vec<_> = cell
                        .tree_bounds
                        .iter()
                        .zip(cell.trees.clone())
                        .filter_map(|(bound, id)| {
                            let r = bound.root.distance_squared(eye);
                            (r <= 151. * 151.).then_some((
                                if r < near * near {
                                    0
                                } else if r < mid * mid {
                                    1
                                } else {
                                    2
                                },
                                id,
                            ))
                        })
                        .collect();
                    assert_eq!(actual, expected);
                }
            }
        }
        assert!(
            mesh.indices
                .iter()
                .all(|&i| (i as usize) < mesh.vertices.len())
        );
        for family in &mesh.families {
            assert!(family.near.len() > family.mid.len() && family.mid.len() > mesh.far.len());
        }
        let camera = cairn_scene::FlyCamera::default();
        mesh.release_upload_data();
        let stats = plan(
            &mesh,
            camera.position,
            camera.view_projection_matrix(1.78),
            430.,
            false,
            0.,
            |_, _| {},
        );
        assert!(stats.trees > 8000 && stats.visible_trees < stats.trees / 2);
        assert!(stats.triangles * 2 < stats.full_detail_triangles);
    }
}
