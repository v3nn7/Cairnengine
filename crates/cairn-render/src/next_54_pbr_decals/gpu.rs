use super::{Batch, PbrDecal, stamps};
use anyhow::{Result, ensure};
use wgpu::util::{DeviceExt, TextureDataOrder};

/// Replacement group 3 for the decal-enabled variant. Binding 0 stays
/// compatible with the Rg16Float output of ContactPass.
pub fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    let texture = |view_dimension, filterable| wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable },
        view_dimension,
        multisampled: false,
    };
    let array = wgpu::TextureViewDimension::D2Array;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Contact visibility and PBR decals"),
        entries: &[
            entry(0, texture(wgpu::TextureViewDimension::D2, false)),
            entry(
                1,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<Batch>() as u64),
                },
            ),
            entry(2, texture(array, true)),
            entry(3, texture(array, true)),
            entry(4, texture(array, true)),
            entry(
                5,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ],
    })
}

/// The three arrays share a layer index, UVs, dimensions and mip count.
pub struct DecalMaps {
    views: [wgpu::TextureView; 3],
    size: wgpu::Extent3d,
}

const FORMATS: [wgpu::TextureFormat; 3] = [
    wgpu::TextureFormat::Rgba8UnormSrgb,
    wgpu::TextureFormat::Rgba8Unorm,
    wgpu::TextureFormat::Rgba8Unorm,
];

impl DecalMaps {
    pub fn new(color: &wgpu::Texture, normal: &wgpu::Texture, orm: &wgpu::Texture) -> Result<Self> {
        let textures = [color, normal, orm];
        for (i, (texture, format)) in textures.into_iter().zip(FORMATS).enumerate() {
            ensure!(
                texture.format() == format
                    && texture.size() == color.size()
                    && texture.mip_level_count() == color.mip_level_count()
                    && texture.sample_count() == 1
                    && texture.dimension() == wgpu::TextureDimension::D2
                    && texture
                        .usage()
                        .contains(wgpu::TextureUsages::TEXTURE_BINDING),
                "incompatible decal texture {i}, expected matching sampleable {format:?} D2 array"
            );
        }
        let views = textures.map(|t| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        });
        Ok(Self {
            views,
            size: color.size(),
        })
    }

    /// Three procedural materials with separate alpha-aware mip chains.
    /// Generate once per device, outside the per-frame path.
    pub fn built_in(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let [color, normal, orm] = stamps::generate();
        let upload = |index: usize, texels: &[[u8; 4]]| {
            device.create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("Cairn mud, boot, wear"),
                    size: wgpu::Extent3d {
                        width: stamps::SIDE,
                        height: stamps::SIDE,
                        depth_or_array_layers: 3,
                    },
                    mip_level_count: stamps::SIDE.ilog2() + 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMATS[index],
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(texels),
            )
        };
        Self::new(&upload(0, &color), &upload(1, &normal), &upload(2, &orm))
            .expect("built-in decal map format")
    }
}

pub struct DecalBinding {
    pub group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    size: wgpu::Extent3d,
}

impl DecalBinding {
    /// Recreate when the contact view or map views change. `contact` is
    /// the current half-resolution contact signal, not its bind group.
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        contact: &wgpu::TextureView,
        maps: &DecalMaps,
        decals: &[PbrDecal],
    ) -> Result<Self> {
        let data = Batch::pack(decals, maps.size)?;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("PBR decal projectors"),
            contents: bytemuck::bytes_of(&data),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("PBR decal trilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        use wgpu::BindingResource::{Sampler, TextureView};
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Contact and decal maps"),
            layout,
            entries: &[
                entry(0, TextureView(contact)),
                entry(1, buffer.as_entire_binding()),
                entry(2, TextureView(&maps.views[0])),
                entry(3, TextureView(&maps.views[1])),
                entry(4, TextureView(&maps.views[2])),
                entry(5, Sampler(&sampler)),
            ],
        });
        Ok(Self {
            group,
            buffer,
            size: maps.size,
        })
    }

    /// Validate the entire list before touching the last valid GPU buffer.
    /// Use separate bindings for distinct receiver sets in the same submission.
    pub fn update(&self, queue: &wgpu::Queue, decals: &[PbrDecal]) -> Result<()> {
        let data = Batch::pack(decals, self.size)?;
        let used = size_of_val(&data.header) + size_of_val(&data.items[..decals.len()]);
        queue.write_buffer(&self.buffer, 0, &bytemuck::bytes_of(&data)[..used]);
        Ok(())
    }
}
