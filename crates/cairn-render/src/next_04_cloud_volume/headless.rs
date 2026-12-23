//! Numerical checks on the actual scene-linear pass, including depth and blending.
use super::*;
use crate::cloud_layer::march_cloud_ray;
use crate::experimental_postfx::{PostFx, Settings};
use crate::{DepthTexture, readback_texture_rgba};
use glam::{Mat4, Vec3};

#[test]
#[ignore = "requires a wgpu adapter"]
fn volume_readback() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let camera = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Test camera prefix"),
        size: 17 * 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut bake = device.create_command_encoder(&Default::default());
    let mut clouds = CloudVolumePass::new(&device, &mut bake, &camera);
    queue.submit(Some(bake.finish()));

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut post = PostFx::new(&device, format);
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Test pixel"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = output.create_view(&Default::default());
    let mut draw =
        |layer: &CloudLayerParams, y: f32, ray: Vec3, distance: f32, sun: Vec3, quality| {
            let eye = Vec3::Y * y;
            let vp = Mat4::perspective_rh(1.0, 1.0, 0.125, 100.0)
                * Mat4::look_to_rh(eye, ray, Vec3::NEG_Z);
            let depth = if distance.is_finite() {
                vp.project_point3(eye + distance * ray).z
            } else {
                1.0
            };
            let mut prefix = [[0.0_f32; 4]; 17];
            prefix[..4].copy_from_slice(&vp.to_cols_array_2d());
            prefix[4..8].copy_from_slice(&vp.inverse().to_cols_array_2d());
            prefix[12] = eye.extend(1.0).to_array();
            prefix[13] = (-sun).extend(0.0).to_array();
            prefix[14] = [1.0; 4];
            queue.write_buffer(&camera, 0, bytemuck::cast_slice(&prefix));

            // Replace even same-size depth views to exercise the binding cache.
            let z = DepthTexture::new(&device, 1, 1, "Test depth");
            let scene = post.prepare(&device, 1, 1, Settings::BYPASS);
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            a: 0.5,
                            ..wgpu::Color::WHITE
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &z.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(depth),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            }));
            let frame = CloudFrame::new(layer, quality, 1.0).unwrap();
            clouds.record(&device, &queue, &mut encoder, scene, &z.view, &frame);
            post.encode(&mut encoder, &target);
            queue.submit(Some(encoder.finish()));
            let pixel = readback_texture_rgba(&device, &queue, &output, 1, 1);
            assert!(pixel[3].abs_diff(128) <= 1, "scene alpha changed");
            let encoded = f32::from(pixel[0]) / 255.0;
            if encoded < 0.04045 {
                encoded / 12.92
            } else {
                ((encoded + 0.055) / 1.055).powf(2.4)
            }
        };

    // Full coverage with no erosion gives the same spatial density as the CPU.
    let mut p = CloudLayerParams {
        base_altitude: 10.0,
        top_altitude: 30.0,
        coverage: 1.0,
        density_multiplier: 1.0,
        extinction_coeff: 0.065,
        detail_erosion: 0.0,
        planet_radius: 0.0,
        ..Default::default()
    };
    let reference = march_cloud_ray(Vec3::ZERO, Vec3::Y, Vec3::Y, &p, 0.0, 256, 0).transmittance;
    let far = f32::INFINITY;
    let dark = Vec3::ZERO;
    let high = CloudQuality::High;
    for q in [
        CloudQuality::Low,
        CloudQuality::Medium,
        high,
        CloudQuality::Ultra,
    ] {
        let value = draw(&p, 0.0, Vec3::Y, far, dark, q);
        assert!(
            (value - reference).abs() < 0.015,
            "{q:?}: {value} vs {reference}"
        );
    }
    let blocked = draw(&p, 0.0, Vec3::Y, 5.0, dark, high);
    let partial = draw(&p, 0.0, Vec3::Y, 16.0, dark, high);
    let level = draw(&p, 18.0, Vec3::X, 10.0, dark, high);
    assert_eq!(blocked, 1.0);
    assert!(reference < partial && partial < blocked);
    assert!((level - (-0.065_f32 * 9.875).exp()).abs() < 0.012);
    assert_eq!(draw(&p, 0.0, Vec3::X, far, dark, high), 1.0);
    assert!(draw(&p, 0.0, Vec3::Y, far, Vec3::Y, high) > reference + 0.1);
    p.planet_radius = 6_371_000.0;
    assert!((draw(&p, 0.0, Vec3::Y, far, dark, high) - reference).abs() < 0.015);
    assert!((draw(&p, 40.0, Vec3::NEG_Y, far, dark, high) - reference).abs() < 0.015);
    assert_eq!(draw(&p, 40.0, Vec3::Y, far, dark, high), 1.0);

    // Exercise the baked volume itself. Sample a row of different wind
    // offsets, then repeat the first one after an entire noise period.
    let mut weather = CloudLayerParams::scattered_cumulus();
    let mut samples = Vec::new();
    for offset in [0.0, 0.13, 0.27, 0.43, 0.51, 0.65, 0.81, 0.95, 10.0] {
        weather.wind_velocity.x = offset * weather.weather_scale;
        samples.push(draw(&weather, 0.0, Vec3::Y, far, dark, high));
    }
    let darkest = samples.iter().copied().fold(1.0_f32, f32::min);
    let clearest = samples.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        clearest - darkest > 0.15,
        "wind did not move the field: {samples:?}"
    );
    assert_eq!(
        samples.first(),
        samples.last(),
        "the weather tile must wrap"
    );
}
