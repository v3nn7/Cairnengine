//! Headless tests use the real PostFx attachment, resolve and readback.
use super::*;
use crate::experimental_postfx::PostFx;

#[path = "preview.rs"]
mod preview;

type Pixel = [u16; 4];
const HALF: u16 = 0x3800;
const ONE: u16 = 0x3c00;
const TWO: u16 = 0x4000;
const BLACK: Pixel = [0, 0, 0, HALF];

fn gray(bits: u16) -> Pixel {
    [bits, bits, bits, HALF]
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    post: PostFx,
    bloom: HdrBloom,
}

impl Gpu {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let info = adapter.get_info();
        eprintln!("{} ({:?})", info.name, info.backend);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let post = PostFx::new(&device, wgpu::TextureFormat::Rgba8UnormSrgb);
        let bloom = HdrBloom::new(&device).unwrap();
        Self {
            device,
            queue,
            post,
            bloom,
        }
    }

    fn run(
        &mut self,
        width: u32,
        input: &[Pixel],
        post: PostSettings,
        settings: Settings,
        budget: Budget,
        display: bool,
    ) -> (Result<Plan, Skip>, Vec<u8>) {
        let height = input.len() as u32 / width;
        assert_eq!(input.len(), (width * height) as usize);
        let scene = self
            .post
            .prepare(&self.device, width, height, post)
            .texture()
            .clone();
        self.queue.write_texture(
            scene.as_image_copy(),
            bytemuck::cast_slice(input),
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(width * 8),
                ..Default::default()
            },
            scene.size(),
        );
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let result = self
            .bloom
            .record(&mut encoder, &scene, post, settings, budget);
        let texture = if display {
            let output = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Bloom test display"),
                size: scene.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            self.post
                .encode(&mut encoder, &output.create_view(&Default::default()));
            output
        } else {
            scene
        };
        let row_bytes = width * if display { 4 } else { 8 };
        let pitch = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Bloom test staging"),
            size: u64::from(pitch) * u64::from(height),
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
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (send, recv) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| send.send(r).unwrap());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        recv.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let data = mapped
            .chunks_exact(pitch as usize)
            .flat_map(|row| row[..row_bytes as usize].iter().copied())
            .collect();
        (result, data)
    }

    fn hdr(
        &mut self,
        width: u32,
        input: &[Pixel],
        ev: f32,
        settings: Settings,
        budget: Budget,
    ) -> Vec<Pixel> {
        let (plan, bytes) = self.run(
            width,
            input,
            PostSettings::filmic(ev),
            settings,
            budget,
            false,
        );
        plan.unwrap();
        bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|pixel| bytemuck::pod_read_unaligned(pixel))
            .collect()
    }
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn gpu_bloom() {
    let mut gpu = Gpu::new();
    let s = Settings {
        intensity: 1.0,
        ..Default::default()
    };
    let budget = Budget::default();
    let pair = [gray(ONE), BLACK];

    // For a 2x1 image, half the extracted light reaches the other pixel.
    // At Y = threshold the soft knee extracts knee / 4 = 0.125.
    let soft = gpu.hdr(2, &pair, 0.0, s, budget);
    assert_eq!(soft, [gray(0x3b80), gray(0x2c00)]);
    // A different attachment with identical size and settings must be rebound.
    gpu.post = PostFx::new(&gpu.device, wgpu::TextureFormat::Rgba8UnormSrgb);
    assert_eq!(
        gpu.hdr(2, &[BLACK, gray(ONE)], 0.0, s, budget),
        [soft[1], soft[0]]
    );
    let hard = Settings { knee: 0.0, ..s };
    assert_eq!(gpu.hdr(2, &pair, 0.0, hard, budget), pair);
    assert_eq!(
        gpu.hdr(2, &[gray(TWO), BLACK], 0.0, s, budget),
        [gray(0x3e00), gray(HALF)]
    );
    let capped = Settings {
        max_signal: 2.0,
        ..s
    };
    assert_eq!(
        gpu.hdr(2, &[gray(0x5400), BLACK], 0.0, capped, budget),
        [gray(0x53e0), gray(ONE)]
    );

    // Bypasses must be bit-exact, including alpha.
    let filmic = PostSettings::filmic(0.0);
    let off = Settings {
        intensity: 0.0,
        ..s
    };
    for (post, settings, b, reason) in [
        (PostSettings::BYPASS, s, budget, Skip::NonHdr),
        (PostSettings::default(), s, budget, Skip::NonHdr),
        (filmic, off, budget, Skip::Disabled),
        (
            filmic,
            s,
            Budget {
                max_texture_bytes: 16,
                ..budget
            },
            Skip::Budget,
        ),
    ] {
        let (result, raw) = gpu.run(2, &pair, post, settings, b, false);
        assert_eq!(result, Err(reason));
        assert_eq!(raw, bytemuck::cast_slice::<_, u8>(&pair));
        assert!(gpu.bloom.frame.is_none());
    }

    // Normalized reconstruction is independent of pyramid depth on flat light.
    for value in [0, HALF, ONE, TWO, 0x4800, 0x7bff] {
        let field = vec![gray(value); 17 * 11];
        for max_levels in [1, 6] {
            let got = gpu.hdr(
                17,
                &field,
                0.0,
                s,
                Budget {
                    max_levels,
                    ..budget
                },
            );
            for p in got {
                assert_eq!(p, gray(value), "flat {value:x}, {max_levels} levels");
            }
        }
    }
    let broken = [[0x7e00, 0x7c00, 0xfc00, ONE], BLACK];
    let fixed = gpu.hdr(2, &broken, 0.0, s, budget);
    assert_eq!(fixed, [[0, 0, 0, ONE], BLACK]);

    // Threshold before reduction retains an isolated pixel. More levels
    // extend its halo while an identical source remains independent of EV.
    let mut pixels = vec![BLACK; 65 * 33];
    let center = 16 * 65 + 32;
    pixels[center] = [0x4c00, 0x4800, TWO, ONE];
    let near_only = gpu.hdr(
        65,
        &pixels,
        0.0,
        s,
        Budget {
            max_levels: 1,
            ..budget
        },
    );
    let halo = gpu.hdr(65, &pixels, -3.0, s, budget);
    let cached = gpu.bloom.frame.as_ref().unwrap().output.clone();
    assert_eq!(halo, gpu.hdr(65, &pixels, 3.0, s, budget));
    assert_eq!(&cached, &gpu.bloom.frame.as_ref().unwrap().output);
    assert_eq!(near_only[center + 12], BLACK);
    assert!(halo[center + 12][0] > 0);
    assert!(halo[center + 2][0] > halo[center + 12][0]);
    assert!(halo[center + 2][0] > halo[center + 2][1]);
    assert!(halo.iter().zip(&pixels).all(|(a, b)| a[3] == b[3]));
    pixels.fill(BLACK);
    assert_eq!(gpu.hdr(65, &pixels, 0.0, s, budget), pixels);

    // An interior impulse on an even grid should retain total radiance
    // up to FP16 filtering and quantization error. Keep its support off edges.
    let mut impulse = vec![BLACK; 128 * 128];
    impulse[64 * 128 + 64] = gray(0x4800); // 8.0
    let spread = gpu.hdr(
        128,
        &impulse,
        0.0,
        s,
        Budget {
            max_levels: 4,
            ..budget
        },
    );
    let energy: f64 = spread
        .iter()
        .map(|p| {
            let e = i32::from(p[0] >> 10);
            let m = f64::from(p[0] & 1023);
            if e == 0 {
                m * 2f64.powi(-24)
            } else {
                (1024.0 + m) * 2f64.powi(e - 25)
            }
        })
        .sum();
    eprintln!("red energy after redistribution {energy:.6} of 8.0");
    assert!((energy - 8.0).abs() < 0.08);

    // Last texel on an odd, thin source must not be dropped.
    for width in [1, 9] {
        let mut thin = [BLACK; 9];
        thin[8] = gray(TWO);
        assert!(gpu.hdr(width, &thin, 0.0, s, budget)[7][0] > 0);
    }

    let wrong = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 2,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    assert_eq!(validate_scene(&wrong), Err(Skip::UnsupportedTexture));

    // Resolve is the only EV application. +1 stop on unchanged flat 0.5
    // equals the actual PostFx result for flat 1.0 at neutral exposure.
    let (_, plus_one) = gpu.run(
        4,
        &[gray(HALF); 16],
        PostSettings::filmic(1.0),
        s,
        budget,
        true,
    );
    let (_, neutral) = gpu.run(4, &[gray(ONE); 16], filmic, off, budget, true);
    assert_eq!(plus_one, neutral);
    eprintln!(
        "soft pair {soft:x?}, near {:?}, far {:?}, +1 EV output {:?}",
        halo[center + 2],
        halo[center + 12],
        &plus_one[..4]
    );
}
