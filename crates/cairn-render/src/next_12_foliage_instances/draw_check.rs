//! Standalone 32x32 headless test with the real terrain component and forward shader.
//! Match contact and scene normals pixel for pixel in the renderer's Normals debug mode.
use crate::depth::DepthTexture;
use crate::foliage_wind::FoliageWindConfig;
use crate::instancing::{BatchKey, CullingFrustum, RenderQueue};
use crate::mesh::{InstanceRaw, Vertex};
use crate::next_12_foliage_instances::*;
use crate::terrain::FoliageScatterComponent;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;
use wgpu::*;

fn bindings(
    device: &Device,
    pairs: &[(BindingType, BindingResource)],
) -> (BindGroupLayout, BindGroup) {
    let layout_entries: Vec<_> = pairs
        .iter()
        .enumerate()
        .map(|(i, (ty, _))| BindGroupLayoutEntry {
            binding: i as u32,
            ty: *ty,
            count: None,
            visibility: ShaderStages::FRAGMENT,
        })
        .collect();
    let entries: Vec<_> = pairs
        .iter()
        .enumerate()
        .map(|(i, (_, resource))| BindGroupEntry {
            binding: i as u32,
            resource: resource.clone(),
        })
        .collect();
    let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: None,
        entries: &layout_entries,
    });
    let group = device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &entries,
    });
    (layout, group)
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn scattered_plants_draw_in_all_three_passes() {
    let instance = Instance::new(InstanceDescriptor {
        backends: Backends::PRIMARY,
        ..InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let shader = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("Cairn forward foliage"),
        source: ShaderSource::Wgsl(
            format!("{}\n{WGSL}", crate::forward_source::source(false)).into(),
        ),
    });
    let buffer = |contents: &[u8], usage| {
        device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    let mut rows = [[0.0_f32; 4]; 128];
    for block in rows[..12].chunks_exact_mut(4) {
        block.copy_from_slice(&Mat4::IDENTITY.to_cols_array_2d());
    }
    rows[12] = [0.0, 0.2, 3.0, 1.0];
    rows[13] = [0.0, -1.0, 0.0, 0.0];
    rows[17][0] = 4.0;
    let camera = buffer(bytemuck::cast_slice(&rows), BufferUsages::UNIFORM);
    let extent = Extent3d {
        width: 32,
        height: 32,
        depth_or_array_layers: 1,
    };
    let color = || {
        device
            .create_texture(&TextureDescriptor {
                label: None,
                size: extent,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
                usage: TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::TEXTURE_BINDING
                    | TextureUsages::COPY_SRC,
            })
            .create_view(&Default::default())
    };
    let (contact, scene, dummy) = (color(), color(), color());
    let depth = DepthTexture::new(&device, 32, 32, "depth");
    let shadow = DepthTexture::new(&device, 32, 32, "shadow");
    let comparison = device.create_sampler(&SamplerDescriptor {
        compare: Some(CompareFunction::LessEqual),
        ..Default::default()
    });
    let sampler = device.create_sampler(&Default::default());
    let texture = |sample_type| BindingType::Texture {
        sample_type,
        view_dimension: TextureViewDimension::D2,
        multisampled: false,
    };
    let (shadows, shadow_group) = bindings(
        &device,
        &[
            (
                texture(TextureSampleType::Depth),
                BindingResource::TextureView(&shadow.view),
            ),
            (
                BindingType::Sampler(SamplerBindingType::Comparison),
                BindingResource::Sampler(&comparison),
            ),
        ],
    );
    let (contacts, contact_group) = bindings(
        &device,
        &[(
            texture(TextureSampleType::Float { filterable: false }),
            BindingResource::TextureView(&contact),
        )],
    );
    let map = (
        texture(TextureSampleType::Float { filterable: true }),
        BindingResource::TextureView(&dummy),
    );
    let sampling = (
        BindingType::Sampler(SamplerBindingType::Filtering),
        BindingResource::Sampler(&sampler),
    );
    let maps = buffer(&[0; 16], BufferUsages::UNIFORM);
    let (materials, material) = bindings(
        &device,
        &[
            map.clone(),
            map.clone(),
            map,
            sampling.clone(),
            sampling.clone(),
            sampling,
            (
                BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                maps.as_entire_binding(),
            ),
        ],
    );
    let mut renderer = FoliageRenderer::new(
        &device,
        &shader,
        &camera,
        &shadows,
        &materials,
        &contacts,
        TextureFormat::Rgba8Unorm,
    );
    renderer.update(&queue, &FoliageWindConfig::breeze(), 0.8);

    let layer = FoliageScatterComponent {
        density: 256.0,
        variant_count: 2,
        align_to_normal: true,
        ..Default::default()
    };
    let plants = layer.generate_chunk_instances(0, 0, 1.0, |_, _| Some((-0.5, Vec3::Y)));
    assert_eq!(plants.len(), 256);
    let chunk = FoliageChunk::upload(
        &device,
        plants.iter().map(|p| Placement {
            key: BatchKey::new(RenderQueue::Opaque, p.variant, 0, 0),
            instance: InstanceRaw {
                model: p.to_transform(layer.align_to_normal).to_cols_array_2d(),
                color: [0.3, 0.7, 0.15, 1.0],
                pbr: [0.7, 0.0, 1.0, 0.0],
            },
            min: Vec3::new(-0.05, 0.0, 0.0),
            max: Vec3::new(0.05, 0.6, 0.0),
            phase: p.color_tint,
            flexibility: 0.7,
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(chunk.batches().len(), 2);
    let triangle = [[-0.05, 0.0, 0.0], [0.05, 0.0, 0.0], [0.0, 0.6, 0.0]].map(|position| Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
    });
    let vertices = buffer(bytemuck::cast_slice(&triangle), BufferUsages::VERTEX);
    let indices = buffer(bytemuck::cast_slice(&[0_u32, 1, 2]), BufferUsages::INDEX);
    let uvs = buffer(&[0; 72], BufferUsages::VERTEX);
    let view = CullingFrustum::from_view_proj(Mat4::IDENTITY);
    let mut encoder = device.create_command_encoder(&Default::default());
    for (kind, target, depth_view) in [
        (FoliagePass::Shadow, None, &shadow.view),
        (FoliagePass::Contact, Some(&contact), &depth.view),
        (
            FoliagePass::Scene {
                shadows: &shadow_group,
                contacts: &contact_group,
            },
            Some(&scene),
            &depth.view,
        ),
    ] {
        let attachments = [target.map(|view| RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            },
        })];
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            color_attachments: if target.is_some() { &attachments } else { &[] },
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(Operations {
                    load: LoadOp::Clear(1.0),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let draws = renderer.draw(&mut pass, kind, &view, [&chunk], |_| {
            Some(FoliageMesh {
                vertices: &vertices,
                indices: &indices,
                index_format: IndexFormat::Uint32,
                range: 0..3,
                uv_tangents: &uvs,
                material: &material,
            })
        });
        assert_eq!(draws, 2);
    }
    const BYTES: usize = 256 * 32;
    let read = device.create_buffer(&BufferDescriptor {
        label: None,
        size: (2 * BYTES) as u64,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    for (i, view) in [contact, scene].iter().enumerate() {
        encoder.copy_texture_to_buffer(
            view.texture().as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &read,
                layout: TexelCopyBufferLayout {
                    offset: (i * BYTES) as u64,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(32),
                },
            },
            extent,
        );
    }
    queue.submit(Some(encoder.finish()));
    let slice = read.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let data = slice.get_mapped_range().unwrap();
    let (a, b) = data.split_at(BYTES);
    let mut covered = 0;
    for (left, right) in a.chunks_exact(256).zip(b.chunks_exact(256)) {
        for (l, r) in left[..128]
            .chunks_exact(4)
            .zip(right[..128].chunks_exact(4))
        {
            assert_eq!(l[3], r[3], "mismatched coverage");
            assert!(
                l[..3].iter().zip(r).all(|(x, y)| x.abs_diff(*y) <= 1),
                "contact {l:?} scene {r:?}"
            );
            covered += usize::from(l[3] != 0);
        }
    }
    assert!(covered > 0);
    println!("256 plants, 2 draws/pass, {covered} covered pixels with matching normals");
}
