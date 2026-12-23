use super::TerrainParams;
use wgpu::util::DeviceExt;

/// Material group 2 for the terrain pipeline. The scene shader still declares
/// glTF bindings 0..=6, but the terrain entry point must not reference them.
pub fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    let texture = |view_dimension| wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension,
        multisampled: false,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Cairn terrain material"),
        entries: &[
            entry(
                7,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<TerrainParams>() as u64),
                },
            ),
            entry(8, texture(wgpu::TextureViewDimension::D2Array)),
            entry(
                9,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
            entry(10, texture(wgpu::TextureViewDimension::D2)),
        ],
    })
}

/// Build once per material. Textures stay caller-owned and can be updated in
/// place. RGB is sRGB albedo, A is linear height. Paint is linear in all channels.
pub fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    params: &TerrainParams,
    layers: &wgpu::Texture,
    paint: Option<&wgpu::Texture>,
) -> Result<wgpu::BindGroup, &'static str> {
    let compatible = |t: &wgpu::Texture, count, format| {
        t.dimension() == wgpu::TextureDimension::D2
            && t.sample_count() == 1
            && t.depth_or_array_layers() == count
            && t.format() == format
            && t.usage().contains(wgpu::TextureUsages::TEXTURE_BINDING)
    };
    if !compatible(layers, 4, wgpu::TextureFormat::Rgba8UnormSrgb) {
        return Err("terrain requires a sampleable four-slice Rgba8UnormSrgb 2D array");
    }
    if let Some(t) = paint {
        if !compatible(t, 1, wgpu::TextureFormat::Rgba8Unorm) {
            return Err("terrain paint requires a sampleable linear Rgba8Unorm 2D texture");
        }
    } else if params.uniform()[4][3] != 0.0 {
        return Err("nonzero terrain paint opacity requires a paint texture");
    }

    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("TerrainParams"),
        contents: bytemuck::bytes_of(params.uniform()),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let array = layers.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    // With paint disabled its binding is unused at run time. A single slice
    // supplies a compatible D2 view without another texture allocation.
    let mask = paint
        .unwrap_or(layers)
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            array_layer_count: Some(1),
            mip_level_count: Some(1),
            ..Default::default()
        });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Terrain repeat"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    Ok(device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Cairn terrain material"),
        layout,
        entries: &[
            entry(7, uniform.as_entire_binding()),
            entry(8, wgpu::BindingResource::TextureView(&array)),
            entry(9, wgpu::BindingResource::Sampler(&sampler)),
            entry(10, wgpu::BindingResource::TextureView(&mask)),
        ],
    }))
}
