use super::*;
use crate::{GpuContext, readback_texture_rgba};

fn models() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/cunny");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "glsl"))
        .collect();
    files.sort();
    files
}

#[test]
fn bundled_models_become_valid_shaders() {
    assert_eq!(models().len(), 6);
    for path in models() {
        let model = Model::load(&path).unwrap();
        for i in 0..model.passes.len() {
            for linear in [false, true] {
                crate::validate_wgsl_source(&model.shader(i, linear), "CuNNy")
                    .unwrap_or_else(|e| panic!("{} pass {i}: {e:#}", path.display()));
            }
        }
    }
    assert!(find_model("", Path::new("missing")).is_some());
    assert!(find_model("missing.glsl", Path::new("missing")).is_none());
}

#[test]
fn unexpected_statements_are_rejected() {
    let path = find_model(DEFAULT_MODEL, Path::new(".")).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(Model::parse(&text).is_ok());
    for (from, to) in [
        ("r0 = clamp(", "r0 = mix("),
        ("s0_1_1;", "s9_1_1;"),
        ("s0_1_1;", "s0_1_7;"),
        ("+= V4(", "+= V4(nan, "),
        ("//!DESC", "//!NONE"),
        ("s0_0_0 = G[2]", "s0_0_0 = G[1]"),
    ] {
        assert!(Model::parse(&text.replace(from, to)).is_err(), "{to}");
    }
}

/// Compares against a true high-resolution drawing, with bilinear enlargement as the baseline.
#[test]
#[ignore = "requires a wgpu adapter"]
fn upscaled_edges_beat_bilinear_gpu() -> Result<()> {
    const W: u32 = 128;
    let gpu = GpuContext::new_headless(W, W)?;
    // Coverage of a tilted bar and a disc, averaged over sub-samples in display space.
    let draw = |side: u32| {
        let mut pixels = Vec::new();
        for i in 0..side * side {
            let mut sum = 0;
            for k in 0..64 {
                let at = |v: u32, k: u32| (v as f32 + (k as f32 + 0.5) / 8.) / side as f32 - 0.5;
                let (x, y) = (at(i % side, k % 8), at(i / side, k / 8));
                let bar = (0.94 * x + 0.34 * y + 0.2).abs() < 0.03;
                sum += u32::from(bar || (x - 0.15).hypot(y) < 0.2);
            }
            let v = (40 + sum * 180 / 64) as u8;
            pixels.extend([v, v, v, 255]);
        }
        pixels
    };
    let (low, high) = (draw(W / 2), draw(W));
    let error = |image: &[u8]| {
        let sum: f64 = image
            .iter()
            .zip(&high)
            .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
            .sum();
        sum / f64::from(W * W * 3)
    };
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let model = Model::load(&find_model(DEFAULT_MODEL, Path::new(".")).unwrap())?;
        let flat = {
            // Without the network the same passes give a plain bilinear enlargement.
            let mut flat = Model::load(&find_model(DEFAULT_MODEL, Path::new(".")).unwrap())?;
            flat.silence();
            flat
        };
        let mut results = Vec::new();
        for model in [&model, &flat] {
            let mut upscaler = Upscaler::new(&gpu.device, model, format)?;
            let output = OffscreenTarget::new(&gpu.device, W, W, format);
            upscaler.prepare(&gpu.device, [W, W]);
            let input = &upscaler.frame.as_ref().unwrap().input.texture;
            write(&gpu, input, &low);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            upscaler.encode(&mut encoder, &output.view);
            gpu.queue.submit([encoder.finish()]);
            let image = readback_texture_rgba(&gpu.device, &gpu.queue, &output.texture, W, W);
            results.push(error(&image));
        }
        println!(
            "{format:?}: CuNNy MSE {:.2}, bilinear {:.2}",
            results[0], results[1]
        );
        assert!(results[0] < 0.3 * results[1]);
    }
    Ok(())
}

fn write(gpu: &GpuContext, texture: &wgpu::Texture, pixels: &[u8]) {
    let staging = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: texture.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        staging.as_image_copy(),
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * 4),
            rows_per_image: None,
        },
        staging.size(),
    );
    // The render target is no copy destination, so draw the pixels into it.
    let module = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(PRESENT.into()),
        });
    let srgb = texture.format().is_srgb();
    let pipeline = gpu
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if srgb { "decoded" } else { "stored" }),
                compilation_options: Default::default(),
                targets: &[Some(texture.format().into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &staging.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(
                    &gpu.device.create_sampler(&Default::default()),
                ),
            },
        ],
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &texture.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit([encoder.finish()]);
}
