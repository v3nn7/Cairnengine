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
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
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
    let mirror_rows = std::cell::Cell::new(None);
    let current_enabled = std::cell::Cell::new(false);
    let draw_at = |pass: &WaterPass, settings: &WaterSettings, z: f32, river: Option<f64>| {
        let flat = WaterSurface::new(0.0, vec![]);
        let mut u = WaterUniform::new(&flat, settings, 0.);
        if let Some(t) = river {
            u.set_river(t, true);
            if let Some((start, end)) = mirror_rows.get() {
                u.set_mirror_rows(start..end);
            }
            if current_enabled.get() {
                u.set_current(t);
            }
        }
        pass.update(&queue, &u);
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

    let draw =
        |pass: &WaterPass, settings: &WaterSettings, z: f32| draw_at(pass, settings, z, None);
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

    // A flat surface facing a zenith sun isolates the GGX highlight. A
    // white planar reflection must remain even when the sun is blocked.
    prefix[13] = [0., -1., 0., 0.];
    prefix[14] = [0.24, 0.24, 0.24, 0.];
    queue.write_buffer(&camera, 0, bytemuck::cast_slice(&prefix));
    let uniform = |size| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    let frame = uniform(32);
    let receiver = uniform(crate::next_05_cascade_shadow::UNIFORM_BYTES);
    let mut tile: crate::next_05_cascade_shadow::CascadeUniform = Default::default();
    tile[3] = [0., 0., 0.5, 1.];
    tile[16] = [0., 0., 1., 1.];
    tile[20] = [10.; 4];
    tile[22] = [0., -1., 0., 0.1];
    tile[23] = [0., 5., 0., 1.];
    queue.write_buffer(&receiver, 0, bytemuck::cast_slice(&tile));
    let shadow = make_texture(
        wgpu::TextureFormat::Depth32Float,
        Use::TEXTURE_BINDING | Use::RENDER_ATTACHMENT,
    );
    let shadow = shadow.create_view(&Default::default());
    let set_depth = |depth| {
        let mut enc = device.create_command_encoder(&Default::default());
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &shadow,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(depth),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        queue.submit(Some(enc.finish()));
    };
    let comparison = device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let clouds = make_texture(format, Use::TEXTURE_BINDING | Use::COPY_DST);
    queue.write_texture(
        clouds.as_image_copy(),
        &[128; 4],
        Default::default(),
        clouds.size(),
    );
    let clouds = clouds.create_view(&Default::default());
    let air = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: mirror.size(),
        dimension: wgpu::TextureDimension::D3,
        mip_level_count: 1,
        sample_count: 1,
        format,
        usage: Use::TEXTURE_BINDING | Use::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        air.as_image_copy(),
        &[40, 80, 120, 0],
        Default::default(),
        air.size(),
    );
    let air = air.create_view(&Default::default());
    let weather = |fog: f32, cloud: f32| {
        queue.write_buffer(
            &frame,
            0,
            bytemuck::cast_slice(&[1., 1., fog, 40. / 25_f32.log2(), 4., 96., 40., cloud]),
        )
    };
    let settings = WaterSettings {
        scatter: [0.; 3],
        roughness: 0.21,
        ..settings
    };
    let contacts = |end: f32| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            usage: wgpu::BufferUsages::STORAGE,
            contents: bytemuck::cast_slice(&[
                [-0.5f32, -0.5, 1., 1.],
                [2., end, 0., 0.],
                [0.107, 0.273, 0.25, 1.77],
            ]),
        })
    };
    let empty = contacts(2.);
    let stone = contacts(3.);
    let current =
        crate::forest::RiverCurrent::new(&device, &queue, Default::default(), std::iter::empty());
    let light = |contacts| RiverLighting {
        current: &current,
        shadow: &shadow,
        comparison: &comparison,
        cascades: &receiver,
        frame: &frame,
        sunlight: &clouds,
        air: &air,
        contacts,
    };
    let mut pipelines = WaterPipelines::default();
    for (mirror, control) in [(None, &scene), (Some(&mirror_view), &planar)] {
        let expected = pipelines.builds + 1;
        pipelines.prepare_river(&device, format, mirror.is_some());
        assert_eq!(pipelines.builds, expected);
        let mut lit = WaterPass::with_lighting(
            &device,
            &camera,
            &depth_view,
            WaterInput::Scene {
                color: &color,
                planar: mirror,
            },
            Some(light(&empty)),
            mirror.map(|_| &depth_view),
            &mut pipelines,
        );
        assert_eq!(pipelines.builds, expected);
        let sample = || draw(&lit, &settings, 1.0);
        weather(0., 0.);
        set_depth(1.);
        let sunny = sample();
        assert_eq!(sunny, draw(control, &settings, 1.0));
        // Recreate the pass on the same target after culling. Neither
        // the mirror nor the unmirrored variant needs another compile.
        let resumed = WaterPass::with_lighting(
            &device,
            &camera,
            &depth_view,
            WaterInput::Scene {
                color: &color,
                planar: mirror,
            },
            Some(light(&empty)),
            mirror.map(|_| &depth_view),
            &mut pipelines,
        );
        assert_eq!(pipelines.builds, expected);
        assert_eq!(draw(&resumed, &settings, 1.), sunny);
        set_depth(0.1);
        let shade = sample();
        assert!(
            sunny[0] > shade[0].saturating_add(32),
            "{sunny:?} {shade:?}"
        );
        if mirror.is_some() {
            assert!(
                shade[0].abs_diff((f0 * 255.).round() as u8) <= 1,
                "{shade:?}"
            );
        }
        // The surface is at y=0. Move the CSM eye across an overlap
        // while the first projection is blocked and the second is clear.
        // This exercises the forest receiver shared by both river variants.
        let mut pair = tile;
        pair[7] = [0., 0., 0.05, 1.];
        pair[17] = tile[16];
        pair[20] = [6., 10., 10., 10.];
        pair[21] = [4., 9., 10., 10.];
        for (z, weight) in [
            (3.9, 0.),
            (4., 0.),
            (4.5, 0.15625),
            (5., 0.5),
            (6., 1.),
            (6.1, 1.),
        ] {
            pair[23] = [0., z, 0., 2.];
            queue.write_buffer(&receiver, 0, bytemuck::cast_slice(&pair));
            let actual = sample()[0] as f32;
            let expected = shade[0] as f32 + weight * (sunny[0] - shade[0]) as f32;
            assert!(
                (actual - expected).abs() < 2.,
                "z={z} got {actual} expected {expected}"
            );
        }
        queue.write_buffer(&receiver, 0, bytemuck::cast_slice(&tile));
        set_depth(1.);
        weather(0., 1.);
        let cloud = sample();
        assert!((2 * i32::from(cloud[0]) - i32::from(sunny[0]) - i32::from(shade[0])).abs() <= 3);
        weather(1., 1.);
        assert_eq!(sample(), [40, 80, 120, 255]);
        assert_eq!(draw(&lit, &settings, z(1.)), [255; 4]);
        weather(0., 0.);
        assert_eq!(sample(), sunny);

        // A 1 cm footprint resolves the bow wave. Change only the
        // landscape buffer, keeping the pipeline, depth and camera.
        let close = Mat4::from_scale(Vec3::new(550., 550., 1.)) * vp;
        let mut zoom = prefix;
        zoom[0..4].copy_from_slice(&close.to_cols_array_2d());
        zoom[4..8].copy_from_slice(&close.inverse().to_cols_array_2d());
        queue.write_buffer(&camera, 0, bytemuck::cast_slice(&zoom));
        let clear = draw_at(&lit, &settings, 1., Some(0.));
        lit.refresh_river(&device, light(&stone));
        let crest = draw_at(&lit, &settings, 1., Some(0.));
        assert!(clear[0].abs_diff(crest[0]) > 8, "{clear:?} {crest:?}");
        assert_eq!(draw_at(&lit, &settings, z(1.), Some(0.)), [255; 4]);
        lit.refresh_river(&device, light(&empty));
        assert_eq!(draw_at(&lit, &settings, 1., Some(0.)), clear);
        // Isolate flux on the bed from reflected sky and glint. Subtract
        // a matching deep-water pixel from each readback. A fully shadowed
        // receiver retains the same absorption but no sun focusing.
        let bed = WaterSettings {
            roughness: 0.93,
            ripple_strength: 1.6,
            extinction: [1.1; 3],
            ..settings
        };
        zoom[14] = [1.6, 1.6, 1.6, 0.];
        queue.write_buffer(&camera, 0, bytemuck::cast_slice(&zoom));
        let transmitted = |shadow_depth| {
            set_depth(shadow_depth);
            let shallow = draw_at(&lit, &bed, z(-0.61), Some(0.));
            let deep = draw_at(&lit, &bed, 1., Some(0.));
            i32::from(shallow[0]) - i32::from(deep[0])
        };
        let focused = transmitted(1.);
        let blocked = transmitted(0.1);
        assert!(
            (focused - blocked).abs() > 4,
            "focused {focused} blocked {blocked}"
        );
        let expected = 255. * (1. - f0) * (-0.61_f32 * bed.extinction[0]).exp();
        assert!((blocked as f32 - expected).abs() < 2.);
        assert_eq!(transmitted(1.), focused);
        // Both reflection paths must move the focused light with the
        // sampled slopes and return to the same pixel at the same time.
        current_enabled.set(true);
        let sample = |t| draw_at(&lit, &bed, z(-0.61), Some(t));
        let first = sample(0.);
        assert!(
            [0.11, 0.26, 0.43, 0.9]
                .into_iter()
                .any(|t| sample(t) != first)
        );
        assert_eq!(sample(0.), first);
        current_enabled.set(false);
        assert_eq!(transmitted(1.), focused);
        queue.write_buffer(&camera, 0, bytemuck::cast_slice(&prefix));
    }
    // A black contact against a green background. Red marks every row
    // outside the valid strip. At normal incidence the centre ray stays
    // fixed, so only the four secondary rays can return any green.
    let extent = wgpu::Extent3d {
        width: 65,
        height: 65,
        depth_or_array_layers: 1,
    };
    let texture = |format, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("River mirror depth test"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: usage | Use::TEXTURE_BINDING,
            view_formats: &[],
        })
    };
    let rgb = texture(format, Use::COPY_DST);
    let mut strip = vec![[255_u8, 0, 0, 255]; 65 * 65];
    strip[32 * 65..33 * 65].fill([0, 255, 0, 255]);
    strip[32 * 65 + 32] = [0, 0, 0, 255];
    queue.write_texture(
        rgb.as_image_copy(),
        bytemuck::cast_slice(&strip),
        wgpu::TexelCopyBufferLayout {
            bytes_per_row: Some(65 * 4),
            ..Default::default()
        },
        extent,
    );
    let z_view = texture(wgpu::TextureFormat::Depth32Float, Use::RENDER_ATTACHMENT)
        .create_view(&Default::default());
    let channel = WaterPass::with_lighting(
        &device,
        &camera,
        &depth_view,
        WaterInput::Scene {
            color: &color,
            planar: Some(&rgb.create_view(&Default::default())),
        },
        Some(light(&empty)),
        Some(&z_view),
        &mut pipelines,
    );
    set_depth(0.1);
    weather(0., 0.);
    let rough = WaterSettings {
        ior: 2.,
        roughness: 0.7,
        ..settings
    };
    let evaluate = |depth: f32| {
        let mut enc = device.create_command_encoder(&Default::default());
        drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &z_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(depth),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        queue.submit(Some(enc.finish()));
        draw_at(&channel, &rough, 1., Some(0.))
    };
    mirror_rows.set(Some((32, 33)));
    let contact = evaluate(z(0.));
    let distant = evaluate(z(-25.));
    assert_eq!(contact, [0, 0, 0, 255]);
    assert_eq!(distant[0], 0, "read outside mirror strip: {distant:?}");
    assert!(
        distant[1].abs_diff(18) <= 1,
        "lost reflected background: {distant:?}"
    );
    assert_eq!(evaluate(1.), distant);
    assert_eq!(evaluate(z(0.)), contact);
    mirror_rows.set(None);
    assert_eq!(evaluate(z(-25.)), contact);
}
