//! Opt-in native tests. Only this test harness waits for a GPU submission.
use super::*;
use std::time::Duration;
use wgpu::{BufferUsages as B, TextureUsages as U};

fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let info = adapter.get_info();
    eprintln!("Adapter {} ({:?})", info.name, info.backend);
    pollster::block_on(adapter.request_device(&Default::default())).unwrap()
}

fn target(size: Viewport) -> TextureDesc {
    crate::transient_pool::TransientImageDesc {
        width: size.width,
        height: size.height,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: U::RENDER_ATTACHMENT | U::COPY_SRC,
    }
    .into()
}

fn wait(device: &wgpu::Device, index: wgpu::SubmissionIndex) {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(Duration::from_secs(5)),
        })
        .unwrap();
}

#[test]
#[ignore = "requires a native headless wgpu adapter"]
fn viewport_retirement_and_stale_handles() {
    let (device, queue) = device();
    let size = Viewport {
        width: 8,
        height: 8,
    };
    let mut pool = TransientResources::new(&device, &queue, size, Budget::shared(272)).unwrap();
    let mut frame = pool.begin_frame().unwrap();
    let old = frame
        .acquire_texture(target(size), Scope::Viewport, "color")
        .unwrap();
    let desc = BufferDesc {
        size: 16,
        usage: B::COPY_DST | B::UNIFORM,
    };
    let fixed = frame.acquire_buffer(desc, Scope::Fixed, "uniform").unwrap();
    assert!(
        frame
            .acquire_buffer(desc, Scope::Fixed, "over budget")
            .is_err()
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.clear_buffer(frame.buffer(&fixed).unwrap(), 0, None);
    {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: frame.view(&old).unwrap(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    }
    let index = frame.submit([encoder.finish()]);
    assert!(
        pool.resize(Viewport {
            width: 4,
            height: 4
        })
        .unwrap()
    );
    assert_eq!(pool.snapshot().textures.retiring.bytes, 256);
    wait(&device, index);
    assert_eq!(pool.poll().unwrap(), 1);
    assert_eq!(pool.snapshot().resident_bytes(), 16);
    {
        let mut frame = pool.begin_frame().unwrap();
        let new = frame
            .acquire_buffer(desc, Scope::Fixed, "new label")
            .unwrap();
        assert!(matches!(frame.view(&old), Err(Error::StaleHandle)));
        assert!(matches!(frame.buffer(&fixed), Err(Error::StaleHandle)));
        assert_eq!(frame.buffer(&new).unwrap().size(), 16);
        assert_eq!(frame.snapshot().buffers.reuses, 1);
    }
    let s = pool.snapshot();
    assert_eq!(
        (
            s.abandoned_frames,
            s.textures.resize_drops,
            s.resident_bytes()
        ),
        (1, 1, 0)
    );
}

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Transient resource readback probe"),
        source: wgpu::ShaderSource::Wgsl(include_str!("probe.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Transient probe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("triangle"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("landscape"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn draw(
    pool: &mut TransientResources,
    pipeline: &wgpu::RenderPipeline,
    palette: f32,
) -> image::RgbaImage {
    let device = pool.device.clone();
    let queue = pool.queue.clone();
    let size = pool.snapshot().viewport;
    let mut frame = pool.begin_frame().unwrap();
    let color = frame
        .acquire_texture(target(size), Scope::Viewport, "probe image")
        .unwrap();
    let params = frame
        .acquire_buffer(
            BufferDesc {
                size: 16,
                usage: B::UNIFORM | B::COPY_DST,
            },
            Scope::Fixed,
            "probe params",
        )
        .unwrap();
    let view = frame.view(&color).unwrap();
    let uniform = frame.buffer(&params).unwrap();
    let data = [size.width as f32, size.height as f32, palette, 0.0].map(f32::to_le_bytes);
    queue.write_buffer(uniform, 0, data.as_flattened());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
    drop(bind);
    // Staging remains outside the pool. Its CPU lifetime extends beyond submit.
    let pitch = size.width * 4;
    assert!(pitch.is_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(pitch) * u64::from(size.height),
        usage: B::COPY_DST | B::MAP_READ,
        mapped_at_creation: false,
    });
    assert_eq!(view.texture().size(), target(size).extent());
    encoder.copy_texture_to_buffer(
        view.texture().as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(pitch),
                ..Default::default()
            },
        },
        view.texture().size(),
    );
    let index = frame.submit([encoder.finish()]);
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(&device, index);
    rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
    let pixels = slice.get_mapped_range().unwrap().to_vec();
    staging.unmap();
    assert_eq!(pool.poll().unwrap(), 1);
    assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
    image::RgbaImage::from_raw(size.width, size.height, pixels).unwrap()
}

#[test]
#[ignore = "requires a native headless wgpu adapter"]
fn readback_after_reuse_and_resize() {
    let (device, queue) = device();
    let pipeline = pipeline(&device);
    let small = Viewport {
        width: 384,
        height: 464,
    };
    let wide = Viewport {
        width: 640,
        ..small
    };
    let cap = u64::from(wide.width * wide.height * 4) + 16;
    let mut pool = TransientResources::new(&device, &queue, small, Budget::shared(cap)).unwrap();
    let day = draw(&mut pool, &pipeline, 0.0);
    let dusk = draw(&mut pool, &pipeline, 1.0);
    assert_ne!(day.get_pixel(35, 40), dusk.get_pixel(35, 40));
    assert_eq!(day.as_raw(), draw(&mut pool, &pipeline, 0.0).as_raw());
    assert!(pool.resize(wide).unwrap());
    let night = draw(&mut pool, &pipeline, 2.0);
    assert_eq!(night.dimensions(), (wide.width, wide.height));
    let s = pool.snapshot();
    assert_eq!(
        (
            s.textures.allocations,
            s.textures.reuses,
            s.textures.resize_drops
        ),
        (2, 2, 1)
    );
    assert_eq!((s.buffers.allocations, s.buffers.reuses), (1, 3));
    assert_eq!(
        (s.completed, s.pending_submissions, s.peak_bytes),
        (4, 0, cap)
    );
    assert_eq!(pool.trim_idle(), cap);
    assert_eq!(pool.snapshot().resident_bytes(), 0);
    eprintln!("Readback results {s:?}");

    // Keep output opt-in and never replace an existing file.
    if std::env::var_os("CAIRN_56_PREVIEW").is_some() {
        use image::ImageEncoder;
        let mut strip = image::RgbaImage::from_pixel(
            2 * small.width + wide.width + 16,
            small.height,
            image::Rgba([244, 241, 232, 255]),
        );
        let mut x = 0;
        for panel in [&day, &dusk, &night] {
            image::imageops::replace(&mut strip, panel, x, 0);
            x += i64::from(panel.width() + 8);
        }
        let path = std::path::Path::new(file!())
            .with_file_name(format!("Cairn-56-GPU-{}.png", std::process::id()));
        let file = std::fs::File::create_new(path).unwrap();
        image::codecs::png::PngEncoder::new(file)
            .write_image(
                strip.as_raw(),
                strip.width(),
                strip.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
    }
}
