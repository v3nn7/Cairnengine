//! Opt-in one-pixel GPU regression. Does not create a window or write an image.
use super::*;
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "requires a graphics adapter"]
fn optical_readback() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();

    let eye = Vec3::Y * 5.0;
    let vp =
        Mat4::perspective_rh(1.0, 1.0, 0.1, 50.0) * Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::NEG_Z);
    let mut prefix = [[0.0_f32; 4]; 17];
    prefix[0..4].copy_from_slice(&vp.to_cols_array_2d());
    prefix[4..8].copy_from_slice(&vp.inverse().to_cols_array_2d());
    prefix[12] = eye.extend(1.0).to_array();
    let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Test camera"),
        contents: bytemuck::cast_slice(&prefix),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let make_texture = |format, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Water test"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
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
    use wgpu::TextureUsages as Use;
    let color = make_texture(format, Use::RENDER_ATTACHMENT | Use::COPY_SRC);
    let depth = make_texture(
        wgpu::TextureFormat::Depth32Float,
        Use::RENDER_ATTACHMENT | Use::TEXTURE_BINDING,
    );
    let mirror = make_texture(format, Use::COPY_DST | Use::TEXTURE_BINDING);
    queue.write_texture(
        mirror.as_image_copy(),
        &[255; 4],
        Default::default(),
        mirror.size(),
    );
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let mirror_view = mirror.create_view(&Default::default());
    let make_pass = |input| WaterPass::new(&device, &camera, &depth_view, input);
    let deep = make_pass(WaterInput::Deep { format });
    let scene = make_pass(WaterInput::Scene {
        color: &color,
        planar: None,
    });
    let planar = make_pass(WaterInput::Scene {
        color: &color,
        planar: Some(&mirror_view),
    });

    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Water test readback"),
        size: 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let draw = |pass: &WaterPass, settings: &WaterSettings, z: f32| {
        let flat = WaterSurface::new(0.0, vec![]);
        pass.update(&queue, &WaterUniform::new(&flat, settings, 0.0));
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Synthetic bottom"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if settings.linear_hdr {
                            wgpu::Color::WHITE
                        } else {
                            wgpu::Color {
                                r: 0.2,
                                g: 0.4,
                                b: 0.8,
                                a: 1.0,
                            }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(z),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
        }
        pass.record(&mut encoder, &color_view);
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: Default::default(),
            },
            color.size(),
        );
        queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let pixel: [u8; 4] = slice.get_mapped_range().unwrap()[..].try_into().unwrap();
        readback.unmap();
        pixel
    };

    let settings = WaterSettings {
        linear_hdr: true,
        ripple_strength: 0.0,
        reflection_view_proj: vp.to_cols_array_2d(),
        extinction: [1.0, 0.5, 0.1],
        shore_foam: 0.0,
        ..Default::default()
    };
    let z = |y| vp.project_point3(Vec3::Y * y).z;
    assert_eq!(
        draw(&scene, &settings, z(1.0)),
        [255; 4],
        "foreground must occlude water"
    );
    assert_eq!(
        draw(&scene, &settings, 1.0),
        draw(&deep, &settings, 1.0),
        "clear depth must fall back to deep water"
    );
    let f0 = ((settings.ior - 1.0) / (settings.ior + 1.0)).powi(2);
    for path in [0.05, 1.0, 4.0] {
        let pixel = draw(&planar, &settings, z(-path));
        for (channel, k) in pixel[..3].iter().zip(settings.extinction) {
            let expected = f0 + (1.0 - f0) * (-k * path).exp();
            assert!(
                (f32::from(*channel) / 255.0 - expected).abs() < 0.008,
                "path {path}, expected {expected}, got {pixel:?}"
            );
        }
    }
    let foam = WaterSettings {
        shore_foam: 1.0,
        ..settings
    };
    assert_ne!(
        draw(&scene, &foam, z(-0.05)),
        draw(&scene, &settings, z(-0.05))
    );
    assert_eq!(draw(&scene, &foam, 1.0), draw(&scene, &settings, 1.0));
    // The dry side and a sub-millimetre water film must not acquire an opaque
    // foam border or visibly displace the background texel.
    assert_eq!(draw(&scene, &foam, z(0.003)), [255; 4]);
    assert_eq!(draw(&scene, &foam, z(-0.0005)), [255; 4]);

    let clear = WaterSettings {
        linear_hdr: false,
        ior: 1.0,
        extinction: [0.0; 3],
        ..settings
    };
    assert_eq!(
        draw(&scene, &clear, z(-1.0)),
        [51, 102, 204, 255],
        "the forward tone curve must round-trip through transparent water"
    );
}
