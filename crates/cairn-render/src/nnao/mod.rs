//! Optional neural network ambient occlusion. See README.md for its origin and license.
use wgpu::util::DeviceExt;

pub(crate) const SHADER: &str = include_str!("nnao.wgsl");
const BLUR: &str = include_str!("blur.wgsl");
const SIDE: u32 = 32;
const FILTERS: [&[u8]; 4] = [
    include_bytes!("nnao_f0.tga"),
    include_bytes!("nnao_f1.tga"),
    include_bytes!("nnao_f2.tga"),
    include_bytes!("nnao_f3.tga"),
];

/// Uncompressed 32-bit TGA with its first row at the bottom, as the network expects.
fn rgba(tga: &[u8]) -> Vec<u8> {
    let pixels = &tga[18..18 + (SIDE * SIDE * 4) as usize];
    let (texels, _) = pixels.as_chunks::<4>();
    texels
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect()
}

pub(crate) struct NeuralOcclusion {
    pub filters: wgpu::BindGroup,
    evaluate: [wgpu::RenderPipeline; 2],
    blur: [wgpu::RenderPipeline; 2],
}

impl NeuralOcclusion {
    /// `formats` are the plain signal and the one that also carries sun contact shadows.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: &wgpu::BindGroupLayout,
        geometry: &wgpu::BindGroupLayout,
        signal: &wgpu::BindGroupLayout,
        contact_source: &str,
        formats: [wgpu::TextureFormat; 2],
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("NNAO filters"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let data: Vec<u8> = FILTERS.iter().flat_map(|tga| rgba(tga)).collect();
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("NNAO filters"),
                size: wgpu::Extent3d {
                    width: SIDE,
                    height: SIDE,
                    depth_or_array_layers: FILTERS.len() as u32,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        );
        let filters = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("NNAO filters"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&texture.create_view(
                    &wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    },
                )),
            }],
        });
        let pipeline =
            |source: String, entry, groups: &[Option<&wgpu::BindGroupLayout>], format| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(entry),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
                let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(entry),
                    bind_group_layouts: groups,
                    immediate_size: 0,
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("full_vs"),
                        compilation_options: Default::default(),
                        buffers: &[],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::TextureFormat::into(format))],
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let source = format!("{contact_source}\n{SHADER}");
        let groups = [Some(camera), Some(geometry), Some(&layout)];
        Self {
            filters,
            evaluate: [
                pipeline(source.clone(), "neural_fs", &groups, formats[0]),
                pipeline(source, "neural_direct_fs", &groups, formats[1]),
            ],
            blur: formats.map(|f| pipeline(BLUR.to_owned(), "blur_fs", &[Some(signal)], f)),
        }
    }

    pub fn evaluate(&self, direct: bool) -> &wgpu::RenderPipeline {
        &self.evaluate[usize::from(direct)]
    }

    pub fn blur(&self, direct: bool) -> &wgpu::RenderPipeline {
        &self.blur[usize::from(direct)]
    }
}

#[cfg(test)]
mod tests;
