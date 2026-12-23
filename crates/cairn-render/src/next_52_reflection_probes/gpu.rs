use super::{MAPS_BINDING, PARAMS_BINDING, PREFILTER_WGSL, Params, ProbeSet, SAMPLER_BINDING};
use anyhow::{Result, ensure};
use wgpu::util::DeviceExt;

/// Extend scene group 1 at 10 through 12. Cascades own 3, local lights own 8 and 9.
/// The optional diffuse transport buffer stays at 2.
pub fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    [
        entry(
            PARAMS_BINDING,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size_of::<Params>() as u64),
            },
        ),
        entry(
            MAPS_BINDING,
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::CubeArray,
                multisampled: false,
            },
        ),
        entry(
            SAMPLER_BINDING,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
    ]
}

fn validate(set: &ProbeSet, texture: &wgpu::Texture) -> Result<()> {
    ensure!(
        !set.is_empty(),
        "use the original forward variant for an empty set"
    );
    ensure!(
        texture.dimension() == wgpu::TextureDimension::D2
            && texture.width() == texture.height()
            && texture.depth_or_array_layers() == 6 * set.len() as u32
            && texture.sample_count() == 1
            && texture
                .usage()
                .contains(wgpu::TextureUsages::TEXTURE_BINDING),
        "expected six square, sampleable, single-sample layers per probe"
    );
    ensure!(
        matches!(
            texture.format(),
            wgpu::TextureFormat::Rgba16Float
                | wgpu::TextureFormat::Rgba8Unorm
                | wgpu::TextureFormat::Rgba8UnormSrgb
        ),
        "unsupported reflection capture format"
    );
    ensure!(
        set.0.counts[1] <= texture.width().ilog2() + 1,
        "more probe mip levels than the face size allows"
    );
    Ok(())
}

fn cube_view(texture: &wgpu::Texture, levels: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Local reflections"),
        dimension: Some(wgpu::TextureViewDimension::CubeArray),
        usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
        mip_level_count: Some(levels),
        ..Default::default()
    })
}

/// Immutable resources for one set of stationary probes. Reuse over many frames.
pub struct ProbeAtlas {
    params: wgpu::Buffer,
    maps: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

impl ProbeAtlas {
    /// Use an already GGX-filtered texture. Mip k of probe i must correspond to
    /// perceptual roughness k/(mip_count[i]-1), or 0 for a single level.
    pub fn from_prefiltered(
        device: &wgpu::Device,
        set: &ProbeSet,
        maps: &wgpu::Texture,
    ) -> Result<Self> {
        validate(set, maps)?;
        ensure!(
            maps.mip_level_count() >= set.0.counts[1],
            "incomplete probe mip chain"
        );
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Local reflection volumes"),
            usage: wgpu::BufferUsages::UNIFORM,
            contents: bytemuck::bytes_of(&set.0),
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Filtered local reflections"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            params,
            sampler,
            maps: cube_view(maps, set.0.counts[1]),
        })
    }

    /// Encode a one-time GGX bake from mip 0 of unfiltered cubemaps. Submit
    /// this encoder before sampling. The caller owns capture and invalidation.
    pub fn bake(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        set: &ProbeSet,
        captures: &wgpu::Texture,
    ) -> Result<Self> {
        validate(set, captures)?;
        let limits = device.limits();
        ensure!(
            limits.max_compute_invocations_per_workgroup >= 64
                && limits.max_compute_workgroup_size_x >= 8
                && limits.max_compute_workgroup_size_y >= 8
                && limits.max_storage_textures_per_shader_stage >= 1
                && limits.max_compute_workgroups_per_dimension
                    >= captures
                        .width()
                        .div_ceil(8)
                        .max(captures.depth_or_array_layers()),
            "insufficient compute limits for reflection bake"
        );
        let maps = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("GGX local reflection maps"),
            dimension: wgpu::TextureDimension::D2,
            size: captures.size(),
            format: wgpu::TextureFormat::Rgba16Float,
            mip_level_count: set.0.counts[1],
            sample_count: 1,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let atlas = Self::from_prefiltered(device, set, &maps)?;
        let source = cube_view(captures, 1);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Local reflection prefilter"),
            source: wgpu::ShaderSource::Wgsl(PREFILTER_WGSL.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Local reflection prefilter"),
            layout: None,
            module: &shader,
            entry_point: Some("rp52_prefilter"),
            compilation_options: Default::default(),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Bake local reflection maps"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        for level in 0..maps.mip_level_count() {
            let dest = maps.create_view(&wgpu::TextureViewDescriptor {
                label: Some("Local reflection mip"),
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Local reflection bake"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&atlas.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&dest),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: atlas.params.as_entire_binding(),
                    },
                ],
            });
            pass.set_bind_group(0, &group, &[]);
            let groups = (maps.width() >> level).div_ceil(8);
            pass.dispatch_workgroups(groups, groups, maps.depth_or_array_layers());
        }
        Ok(atlas)
    }

    pub fn entries(&self) -> [wgpu::BindGroupEntry<'_>; 3] {
        [
            wgpu::BindGroupEntry {
                binding: PARAMS_BINDING,
                resource: self.params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: MAPS_BINDING,
                resource: wgpu::BindingResource::TextureView(&self.maps),
            },
            wgpu::BindGroupEntry {
                binding: SAMPLER_BINDING,
                resource: wgpu::BindingResource::Sampler(&self.sampler),
            },
        ]
    }
}
