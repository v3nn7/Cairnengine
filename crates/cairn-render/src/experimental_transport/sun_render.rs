//! Opt-in A/B render using Cairn's actual mesh, vertex/fragment shader and
//! directional shadow pass. Only the map visibility call changes in memory.
use super::SUN_WGSL;
use super::fixture_mesh::{InstanceRaw, Vertex, unit_cube_geometry};
use glam::{Mat4, Quat, Vec3};
use wgpu::util::DeviceExt;

const W: u32 = 1024;
const H: u32 = 640;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const WIDTH: f32 = 6.4;
const HEIGHT: f32 = 4.0;

const CAMERA_ROWS: usize = size_of::<crate::CameraUniform>() / 16;

fn camera(eye_distance: f32) -> [[f32; 4]; CAMERA_ROWS] {
    // CameraUniform's three column-major matrices, six vectors and zeroed
    // point lights/reflection proxies. Disable contact AO for the comparison.
    let mut data = [[0.0; 4]; CAMERA_ROWS];
    let eye = Vec3::new(0.0, eye_distance, eye_distance);
    let sun = Vec3::new(1.0, -1.0, 0.0).normalize();
    let vp = Mat4::orthographic_rh(
        -WIDTH / 2.0,
        WIDTH / 2.0,
        -HEIGHT / 2.0,
        HEIGHT / 2.0,
        0.1,
        30.0,
    ) * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
    let light = Mat4::orthographic_rh(-14.0, 14.0, -14.0, 14.0, 1.0, 48.0)
        * Mat4::look_at_rh(-sun * 22.0, Vec3::ZERO, Vec3::Y);
    data[0..4].copy_from_slice(&vp.to_cols_array_2d());
    data[4..8].copy_from_slice(&vp.inverse().to_cols_array_2d());
    data[8..12].copy_from_slice(&light.to_cols_array_2d());
    data[12] = eye.extend(1.0).to_array();
    data[13] = sun.extend(0.0).to_array();
    data[14] = [3.8, 3.55, 3.25, 1.0];
    data[15] = [0.055, 0.065, 0.075, 0.0];
    data[16] = [0.08, 0.14, 0.22, 1.0];
    data[std::mem::offset_of!(crate::CameraUniform, weather) / 16][3] = 1.0; // daylight
    data
}

fn instances() -> [InstanceRaw; 4] {
    let block = |xyz, scale, color| InstanceRaw {
        model: Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, xyz).to_cols_array_2d(),
        color,
        pbr: [0.85, 0.0, 1.0, 0.0],
    };
    [
        block(
            Vec3::new(0.0, -0.1, 0.0),
            Vec3::new(14.0, 0.2, 14.0),
            [0.36, 0.33, 0.29, 1.0],
        ),
        block(
            Vec3::new(-1.65, 1.55, 0.55),
            Vec3::new(0.65, 3.1, 0.65),
            [0.73, 0.5, 0.31, 1.0],
        ),
        block(
            Vec3::new(0.15, 0.725, -0.7),
            Vec3::new(0.6, 1.45, 0.6),
            [0.23, 0.38, 0.44, 1.0],
        ),
        block(
            Vec3::new(0.25, 0.28, 1.93),
            Vec3::new(0.55, 0.56, 0.55),
            [0.56, 0.25, 0.12, 1.0],
        ),
    ]
}

fn render(device: &wgpu::Device, queue: &wgpu::Queue, source: &str, eye_distance: f32) -> Vec<u8> {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Cairn sun comparison"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let attrs = wgpu::vertex_attr_array![8=>Float32x2,9=>Float32x4];
    let layouts = [
        Some(Vertex::layout()),
        Some(InstanceRaw::layout()),
        Some(wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attrs,
        }),
    ];
    let targets = [Some(COLOR.into())];
    let pipeline = |shadow: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(if shadow { "vs_shadow" } else { "vs_main" }),
                buffers: if shadow { &layouts[..2] } else { &layouts },
                compilation_options: Default::default(),
            },
            fragment: (!shadow).then_some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &targets,
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(if shadow {
                    wgpu::CompareFunction::LessEqual
                } else {
                    wgpu::CompareFunction::Less
                }),
                stencil: Default::default(),
                bias: if shadow {
                    wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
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
    let sun = pipeline(true);
    let forward = pipeline(false);
    let texture = |width, height, format, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    use wgpu::TextureUsages as T;
    let depth = texture(W, H, DEPTH, T::RENDER_ATTACHMENT).create_view(&Default::default());
    let map = texture(2048, 2048, DEPTH, T::RENDER_ATTACHMENT | T::TEXTURE_BINDING)
        .create_view(&Default::default());
    let color = texture(W, H, COLOR, T::RENDER_ATTACHMENT | T::COPY_SRC);
    let target = color.create_view(&Default::default());
    let dummy = texture(1, 1, COLOR, T::TEXTURE_BINDING).create_view(&Default::default());
    let compare = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let sampler = device.create_sampler(&Default::default());
    let init = |usage, contents: &[u8]| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents,
            usage,
        })
    };
    use wgpu::BufferUsages as B;
    let cam = init(B::UNIFORM, bytemuck::cast_slice(&camera(eye_distance)));
    let maps = init(B::UNIFORM, &[0; 48]);
    let (verts, indices) = unit_cube_geometry();
    let vb = init(B::VERTEX, bytemuck::cast_slice(&verts));
    let ib = init(B::INDEX, bytemuck::cast_slice(&indices));
    let inst = init(B::VERTEX, bytemuck::cast_slice(&instances()));
    let uv = init(B::VERTEX, &[0; 24 * 24]);
    let group =
        |pipeline: &wgpu::RenderPipeline, index, resources: Vec<wgpu::BindingResource<'_>>| {
            let entries = resources
                .into_iter()
                .enumerate()
                .map(|(i, resource)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect::<Vec<_>>();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(index),
                entries: &entries,
            })
        };
    use wgpu::BindingResource::{Sampler, TextureView};
    let sun_camera = group(&sun, 0, vec![cam.as_entire_binding()]);
    let camera = group(&forward, 0, vec![cam.as_entire_binding()]);
    let shadows = group(&forward, 1, vec![TextureView(&map), Sampler(&compare)]);
    let materials = group(
        &forward,
        2,
        vec![
            TextureView(&dummy),
            TextureView(&dummy),
            TextureView(&dummy),
            Sampler(&sampler),
            Sampler(&sampler),
            Sampler(&sampler),
            maps.as_entire_binding(),
        ],
    );
    let contact = group(&forward, 3, vec![TextureView(&dummy)]);
    let mut encoder = device.create_command_encoder(&Default::default());
    let colors = [Some(wgpu::RenderPassColorAttachment {
        view: &target,
        resolve_target: None,
        depth_slice: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            store: wgpu::StoreOp::Store,
        },
    })];
    for shadow in [true, false] {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: if shadow { &[] } else { &colors },
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: if shadow { &map } else { &depth },
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        if shadow {
            pass.set_pipeline(&sun);
            pass.set_bind_group(0, &sun_camera, &[]);
        } else {
            pass.set_pipeline(&forward);
            for (i, group) in [&camera, &shadows, &materials, &contact]
                .into_iter()
                .enumerate()
            {
                pass.set_bind_group(i as u32, group, &[]);
            }
            pass.set_vertex_buffer(2, uv.slice(..));
        }
        pass.set_vertex_buffer(0, vb.slice(..));
        pass.set_vertex_buffer(1, inst.slice(..));
        pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..indices.len() as u32, 0, 0..4);
    }
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(4 * W * H),
        usage: B::MAP_READ | B::COPY_DST,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * W),
                rows_per_image: Some(H),
            },
        },
        color.size(),
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    let slice = staging.slice(..);
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let pixels = slice.get_mapped_range().unwrap().to_vec();
    staging.unmap();
    pixels
}

// Measure the 10-90% transition across the same long shadow at two distances.
fn edge_width(pixels: &[u8], x: f32) -> usize {
    let col = ((0.5 + x / WIDTH) * W as f32) as usize;
    let edge = ((0.5 + 0.875 / (2.0_f32.sqrt() * HEIGHT)) * H as f32) as usize;
    let red = |row: usize| pixels[4 * (row * W as usize + col)] as f32;
    let low = red(edge - 21);
    let high = red(edge + 21);
    assert!(high - low > 15.0, "missing edge at {x}: {low}..{high}");
    (edge - 20..=edge + 20)
        .filter(|&row| (0.1..0.9).contains(&((red(row) - low) / (high - low))))
        .count()
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn compare_directional_penumbra() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let baseline = include_str!("../shader.wgsl");
    let old = "sample_shadow_pcss(in.light_clip_pos, ndotl)";
    assert!(
        baseline.contains(old),
        "refresh the comparison fixture for the current forward shader"
    );
    let variant = baseline.replacen(old,
        "transport_sun_shadow(in.light_clip_pos, camera.light_view_proj, cross(dx, dy), 0.017453293)", 1);
    let before = render(&device, &queue, baseline, 6.0);
    let combined = format!("{variant}\n{SUN_WGSL}");
    let after = render(&device, &queue, &combined, 6.0);
    let widths = |pixels: &[u8]| [edge_width(pixels, -1.10), edge_width(pixels, 1.10)];
    let a = widths(&before);
    let b = widths(&after);
    eprintln!("10-90% red edge widths in pixels [near, far], old {a:?}, new {b:?}");
    assert!(b[1] > b[0] + 2);
    // Move the observer along its optical axis. With a fixed orthographic
    // scale the world-space penumbra should retain its screen-space width.
    let shifted = widths(&render(&device, &queue, &combined, 7.5));
    eprintln!("Widths after moving the camera back 25%: {shifted:?}");
    assert!(b.into_iter().zip(shifted).all(|(x, y)| x.abs_diff(y) <= 1));
    if let Some(folder) = std::env::var_os("CAIRN_TRANSPORT_PREVIEW") {
        let path = std::path::Path::new(&folder);
        for (name, pixels) in [
            ("cairn-sun-before.png", before),
            ("cairn-sun-after.png", after),
        ] {
            image::save_buffer(path.join(name), &pixels, W, H, image::ColorType::Rgba8).unwrap();
        }
    }
}
