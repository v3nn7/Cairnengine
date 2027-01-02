//! Optional, isolated wgpu checks. No scene renderer or window is created.
use super::{tests::view, *};
use crate::{
    depth::DepthTexture,
    experimental_postfx::{PostFx, SCENE_FORMAT, Settings},
};
use glam::{Mat4, Vec3};

fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("GPU {:?}", adapter.get_info().backend);
    pollster::block_on(adapter.request_device(&Default::default())).unwrap()
}

fn read(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut encoder: wgpu::CommandEncoder,
    texture: &wgpu::Texture,
    bpp: u32,
) -> Vec<u8> {
    let row = texture.width() * bpp;
    let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Volume test readback"),
        size: u64::from(pitch) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(pitch),
                ..Default::default()
            },
        },
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    rx.recv().unwrap().unwrap();
    let data = slice.get_mapped_range().unwrap();
    data.chunks_exact(pitch as usize)
        .flat_map(|r| r[..row as usize].iter().copied())
        .collect()
}

// Independent uniform-distance quadrature for a red emitter at (1,0,-4).
fn reference(extinction: f64, spot: Option<(f64, f64)>) -> f64 {
    let mut sum = 0.0;
    let dt = 8.0 / 16384.0;
    for i in 0..16384 {
        let t = (f64::from(i) + 0.5) * dt;
        // A beam leaves a plate of 0.28 m, as if it came from a point behind it.
        let head = 0.28;
        let back = spot.map_or(0.0, |(_, outer)| {
            head * outer.cos() / (1.0 - outer.cos().powi(2)).max(0.01).sqrt()
        });
        let d2 = (1.0 + back).powi(2) + (4.0 - t).powi(2);
        let fall = match spot {
            Some(_) => 1.0 + (4.0 - t).powi(2) + head * head,
            None => d2,
        };
        let d = d2.sqrt();
        let mu = (4.0 - t) / d;
        let hg = |g: f64| {
            (1.0 - g * g) / (4.0 * std::f64::consts::PI * (1.0 + g * g - 2.0 * g * mu).powf(1.5))
        };
        let sigma = 5.8e-6 * 0.0596831 * (1.0 + mu * mu)
            + 1.6e-5 * 0.90 * hg(0.76)
            + extinction * 0.97 * hg(0.62);
        let attenuation = (1.0 - (fall / 9.0).powi(2)).max(0.0).powi(2) / fall;
        let cone = spot.map_or(1.0, |(_, outer)| {
            // Air blurs the beam, so it fades over the whole cone instead of from `inner`.
            let f = (((1.0 + back) / d - outer.cos()) / (1.0 - outer.cos())).clamp(0.0, 1.0);
            f * f * (3.0 - 2.0 * f)
        });
        sum += cone
            * 90.0
            * sigma
            * attenuation
            * (-(t + d) * (extinction + 5.8e-6 + 1.6e-5)).exp()
            * dt;
    }
    sum
}

#[test]
#[ignore = "needs a wgpu adapter"]
fn radiance_depth_cone_and_blend() {
    let (device, queue) = device();
    let mut post = PostFx::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb);
    let scene = post.prepare(&device, 1, 1, Settings::BYPASS);
    let mut camera = view(Vec3::ZERO, Vec3::NEG_Z, 1.0);
    camera.debug_flags[1] = 2.0;
    camera.point_light_pos[..2].fill([1.0, 0.0, -4.0, 3.0]);
    camera.point_light_color[..2].fill([1.0, 0.0, 0.0, 90.0]);
    let vp = Mat4::from_cols_array_2d(&camera.view_proj);
    let measure = |pass: &mut VolumePass, shape, second, depth: f32, x: f32| {
        let mut camera = camera;
        camera.point_light_pos[0][0] = x;
        let shapes = [shape, second, Shape::Off, Shape::Off];
        let frame = Frame::plan(
            &camera,
            shapes,
            [1, 1],
            Budget {
                max_steps: 32,
                ..Default::default()
            },
        )
        .unwrap();
        // Fresh same-sized views must replace the previous depth binding.
        let z = DepthTexture::new(&device, 1, 1, "Volume test depth");
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: scene,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.25,
                        b: 0.0,
                        a: 0.5,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &z.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if depth.is_infinite() {
                        1.0
                    } else {
                        vp.project_point3(Vec3::NEG_Z * depth).z
                    }),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        }));
        assert!(pass.record(&device, &queue, &mut encoder, scene, &z.view, &frame));
        let data = read(&device, &queue, encoder, scene.texture(), 8);
        let half = |i: usize| u16::from_le_bytes([data[2 * i], data[2 * i + 1]]);
        assert_eq!(
            [half(1), half(2), half(3)],
            [0x3400, 0, 0x3800],
            "changed green, blue or alpha"
        );
        let h = half(0);
        assert!(h < 0x7c00, "negative or nonfinite");
        let exp = i32::from(h >> 10);
        let mant = f64::from(h & 1023);
        if exp == 0 {
            mant * 2_f64.powi(-24)
        } else {
            (1.0 + mant / 1024.0) * 2_f64.powi(exp - 15)
        }
    };
    let draw =
        |pass: &mut VolumePass, shape, second, depth: f32| measure(pass, shape, second, depth, 1.0);
    use Shape::{Off, Point};
    let mut pass = VolumePass::new(&device, None).unwrap();
    let point = draw(&mut pass, Point, Off, f32::INFINITY);
    let expected = reference(0.0024, None);
    eprintln!("point {point:.8}, reference {expected:.8}");
    assert!((point / expected - 1.0).abs() < 0.01);
    assert_eq!(draw(&mut pass, Point, Off, 0.5), 0.0);
    let partial = draw(&mut pass, Point, Off, 3.5);
    assert!(partial > 0.0 && partial < point);
    let both = draw(&mut pass, Point, Point, 8.0);
    assert!((both / point - 2.0).abs() < 0.01);
    let spot = |axis| Shape::Spot {
        axis,
        inner: 0.12,
        outer: 0.24,
    };
    assert_eq!(draw(&mut pass, spot(Vec3::Y), Off, 8.0), 0.0);
    let cone = draw(&mut pass, spot(Vec3::NEG_X), Off, 8.0);
    eprintln!("partial {partial:.8}, two {both:.8}, cone {cone:.8}");
    assert!(cone > 0.0 && cone < point);
    assert!((cone / reference(0.0024, Some((0.12, 0.24))) - 1.0).abs() < 0.01);
    let narrow = Shape::Spot {
        axis: Vec3::NEG_X,
        inner: 0.01,
        outer: 0.018,
    };
    let thin = draw(&mut pass, narrow, Off, 8.0);
    let thin_ref = reference(0.0024, Some((0.01, 0.018)));
    assert!((thin / thin_ref - 1.0).abs() < 0.02);
    let facing = measure(&mut pass, spot(Vec3::Z), Off, 8.0, 0.0);
    let away = measure(&mut pass, spot(Vec3::NEG_Z), Off, 8.0, 0.0);
    eprintln!("thin {thin:.8}, reference {thin_ref:.8}, facing {facing:.5}, away {away:.5}");
    assert!(facing > away && away > 0.0);
    let mist = Mist {
        base_m: 0.0,
        height_m: 13.0,
        extinction_per_m: 0.16,
        range_m: 64.0,
    };
    let mut dense = VolumePass::new(&device, Some(mist)).unwrap();
    let foggy = draw(&mut dense, Point, Off, 8.0);
    eprintln!("dense {foggy:.8}, reference {:.8}", reference(0.16, None));
    assert!((foggy / reference(0.16, None) - 1.0).abs() < 0.01);
    let mut dry = VolumePass::new(
        &device,
        Some(Mist {
            range_m: 0.0,
            ..mist
        }),
    )
    .unwrap();
    let dry_air = draw(&mut dry, Point, Off, 8.0);
    assert!((dry_air / reference(0.0, None) - 1.0).abs() < 0.01);
}

#[path = "preview.rs"]
mod preview;
