use anyhow::Result;
use cairn_scene::{FlyCamera, Scene};

use std::collections::HashMap;
use std::path::Path;
use wgpu::util::DeviceExt;

use crate::camera_uniform::{CameraUniform, ShadingMode};
use crate::depth::DepthTexture;
use crate::gltf_import::import_gltf_file;
use crate::mesh::{InstanceRaw, Vertex, unit_cube_geometry};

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

/// Forward 3D scene renderer capable of targeting either a swapchain surface or an offscreen texture.
pub struct SceneRenderer {
    sky_pipeline: wgpu::RenderPipeline,
    shadow_pipeline: wgpu::RenderPipeline,
    pipeline: wgpu::RenderPipeline,
    grid_pipeline: wgpu::RenderPipeline,
    show_grid: bool,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    shadow_bind_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    materials: crate::gltf_textures::Materials,
    cube_uv: wgpu::Buffer,
    project_root: std::path::PathBuf,
    mesh_cache: HashMap<String, Option<GpuMesh>>,
}

struct GpuMesh {
    bounds: Option<(glam::Vec3, glam::Vec3)>,
    uv: wgpu::Buffer,
    bindings: Vec<wgpu::BindGroup>,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    parts: Vec<crate::gltf_import::MeshPart>,
}

impl SceneRenderer {
    /// Creates a `SceneRenderer` configured for `Rgba8UnormSrgb` headless offscreen rendering.
    pub fn new_headless(device: &wgpu::Device) -> Self {
        Self::new(device, wgpu::TextureFormat::Rgba8UnormSrgb)
    }

    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn 3D Scene Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn Sky Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("sky.wgsl").into()),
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

        let shadow_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Cairn Shadow Bind Group Layout"),
                entries: &[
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
                ],
            });

        let shadow_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn Shadow Bind Group"),
            layout: &shadow_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let materials = crate::gltf_textures::Materials::new(device);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Cairn 3D Pipeline Layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                Some(&shadow_bind_group_layout),
                Some(&materials.layout),
            ],
            immediate_size: 0,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn Sky Pipeline"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs_sky"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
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
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn Sun Shadow Pipeline"),
            layout: Some(&sky_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Some(Vertex::layout()), Some(InstanceRaw::layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: None,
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
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn 3D Render Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[
                    Some(Vertex::layout()),
                    Some(InstanceRaw::layout()),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 24,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![8=>Float32x2,9=>Float32x4],
                    }),
                ],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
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
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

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

        let initial_capacity = 64;
        let instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn Instance Buffer"),
            size: (initial_capacity * std::mem::size_of::<InstanceRaw>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            sky_pipeline,
            shadow_pipeline,
            pipeline,
            grid_pipeline,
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
    pub fn reload_project_models(&mut self) {
        self.mesh_cache.clear();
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
        let loaded = match import_gltf_file(&self.project_root.join(path)) {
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
                let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Cairn glTF Vertex Buffer"),
                    contents: bytemuck::cast_slice(&mesh.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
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
                    usage: wgpu::BufferUsages::VERTEX,
                });
                Some(GpuMesh {
                    bounds: mesh.bounds(),
                    bindings: self.materials.upload(device, queue, &mesh),
                    uv,
                    vertex_buffer,
                    index_buffer,
                    parts: mesh.parts,
                })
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
        shading_mode: ShadingMode,
    ) {
        let aspect = width.max(1) as f32 / height.max(1) as f32;
        let cam_uniform = CameraUniform::from_camera_and_scene_with_options(
            camera,
            scene,
            aspect,
            shading_mode,
            self.show_grid,
        );
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&cam_uniform));

        let mut grouped: Vec<(Option<String>, Vec<InstanceRaw>)> = Vec::new();
        for entity in scene
            .entities
            .iter()
            .filter(|e| e.has_mesh_renderer && scene.is_effectively_visible(e.id))
        {
            let key = entity
                .mesh_path
                .as_ref()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .map(|p| p.to_string());
            let instance = InstanceRaw {
                model: scene.world_matrix(entity.id).to_cols_array_2d(),
                color: [entity.color[0], entity.color[1], entity.color[2], 1.0],
                pbr: [
                    entity.roughness.clamp(0.04, 1.0),
                    entity.metallic.clamp(0.0, 1.0),
                    entity.ao.clamp(0.0, 1.0),
                    if entity.normal_map { 1.0 } else { 0.0 },
                ],
            };
            if let Some((_, bucket)) = grouped.iter_mut().find(|(k, _)| k == &key) {
                bucket.push(instance);
            } else {
                grouped.push((key, vec![instance]));
            }
        }

        for (key, _) in &grouped {
            if let Some(path) = key {
                self.ensure_mesh(device, queue, path);
            }
        }

        struct PreparedDraw {
            uv: wgpu::Buffer,
            bindings: wgpu::BindGroup,
            vertices: wgpu::Buffer,
            indices: wgpu::Buffer,
            range: std::ops::Range<u32>,
            format: wgpu::IndexFormat,
            start: u32,
            count: u32,
        }
        let mut instances = Vec::new();
        let mut prepared = Vec::new();
        for (path, bucket) in grouped {
            let count = bucket.len() as u32;
            if let Some(path) = path {
                let Some(Some(mesh)) = self.mesh_cache.get(&path) else {
                    continue;
                };
                for (part, binding) in mesh.parts.iter().zip(&mesh.bindings) {
                    let start = instances.len() as u32;
                    instances.extend(bucket.iter().copied().map(|mut instance| {
                        instance.color = part.material.base_color_factor;
                        instance.pbr[0] = part.material.roughness_factor;
                        instance.pbr[1] = part.material.metallic_factor;
                        instance
                    }));
                    prepared.push(PreparedDraw {
                        uv: mesh.uv.clone(),
                        bindings: binding.clone(),
                        vertices: mesh.vertex_buffer.clone(),
                        indices: mesh.index_buffer.clone(),
                        range: part.indices.clone(),
                        format: wgpu::IndexFormat::Uint32,
                        start,
                        count,
                    });
                }
            } else {
                prepared.push(PreparedDraw {
                    uv: self.cube_uv.clone(),
                    bindings: self.materials.plain.clone(),
                    vertices: self.vertex_buffer.clone(),
                    indices: self.index_buffer.clone(),
                    range: 0..self.index_count,
                    format: wgpu::IndexFormat::Uint16,
                    start: instances.len() as u32,
                    count,
                });
                instances.extend(bucket);
            }
        }

        if instances.len() > self.instance_capacity {
            let new_capacity = instances.len().next_power_of_two().max(64);
            self.instance_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Cairn Instance Buffer"),
                size: (new_capacity * std::mem::size_of::<InstanceRaw>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_capacity;
        }

        if !instances.is_empty() {
            queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&instances));
        }

        let instance_buffer = self.instance_buffer.clone();

        // 1. Directional Sun Shadow Pass
        {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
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
            if !prepared.is_empty() {
                shadow_pass.set_pipeline(&self.shadow_pipeline);
                shadow_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                shadow_pass.set_vertex_buffer(1, instance_buffer.slice(..));
                for draw in &prepared {
                    shadow_pass.set_vertex_buffer(0, draw.vertices.slice(..));
                    shadow_pass.set_index_buffer(draw.indices.slice(..), draw.format);
                    shadow_pass.draw_indexed(
                        draw.range.clone(),
                        0,
                        draw.start..draw.start + draw.count,
                    );
                }
            }
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn 3D Scene Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: scene.sky_color[0] as f64,
                        g: scene.sky_color[1] as f64,
                        b: scene.sky_color[2] as f64,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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

        pass.set_pipeline(&self.sky_pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.draw(0..3, 0..1);

        if !prepared.is_empty() {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.shadow_bind_group, &[]);
            pass.set_vertex_buffer(1, instance_buffer.slice(..));
            for draw in &prepared {
                pass.set_bind_group(2, &draw.bindings, &[]);
                pass.set_vertex_buffer(2, draw.uv.slice(..));
                pass.set_vertex_buffer(0, draw.vertices.slice(..));
                pass.set_index_buffer(draw.indices.slice(..), draw.format);
                pass.draw_indexed(draw.range.clone(), 0, draw.start..draw.start + draw.count);
            }
        }

        if self.show_grid {
            pass.set_pipeline(&self.grid_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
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
        let target = OffscreenTarget::new(device, w, h, wgpu::TextureFormat::Rgba8UnormSrgb);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Cairn Headless Render Encoder"),
        });
        self.render_to_view_with_mode(
            device,
            queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            w,
            h,
            camera,
            scene,
            shading_mode,
        );
        queue.submit(Some(encoder.finish()));

        let rgba = target.readback_bytes(device, queue);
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
