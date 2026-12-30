use super::*;
use wgpu::TextureFormat::{Bgra8Unorm, Rgba8Unorm, Rgba8UnormSrgb};

#[test]
fn validate_wgsl() {
    let module = naga::front::wgsl::parse_str(SHADER)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SHADER)));
}

#[test]
fn exposure_and_transfer() {
    assert_eq!(
        Settings::default().uniform(Rgba8UnormSrgb),
        [0.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(Settings::BYPASS.uniform(SCENE_FORMAT), [0.0; 4]);
    assert_eq!(
        Settings::filmic(-1.0).uniform(Bgra8Unorm),
        [0.5, 1.0, 1.0, 0.0]
    );
    assert_eq!(
        Settings::filmic(1.0).uniform(Rgba8Unorm),
        [2.0, 1.0, 1.0, 0.0]
    );
    let bad = Settings {
        exposure_ev: Some(f32::NAN),
        aa: f32::INFINITY,
    };
    assert_eq!(bad.uniform(SCENE_FORMAT), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(
        Settings::filmic(-99.0).uniform(SCENE_FORMAT)[0],
        2.0_f32.powi(-16)
    );
    assert_eq!(
        Settings::filmic(99.0).uniform(SCENE_FORMAT)[0],
        2.0_f32.powi(16)
    );
}

// IEEE binary16. These exact fixtures avoid adding a half-float dependency.
const HALF: u16 = 0x3800;
const ONE: u16 = 0x3c00;

fn gray(bits: u16) -> [u16; 4] {
    [bits, bits, bits, HALF]
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pass: &mut PostFx,
    settings: Settings,
    width: u32,
    pixels: &[[u16; 4]],
) -> Vec<[u8; 4]> {
    let height = pixels.len() as u32 / width;
    let input = pass.prepare(device, width, height, settings).texture();
    let size = input.size();
    queue.write_texture(
        input.as_image_copy(),
        bytemuck::cast_slice(pixels),
        wgpu::TexelCopyBufferLayout {
            bytes_per_row: Some(width * 8),
            ..Default::default()
        },
        size,
    );
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Post test output"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: pass.format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let pitch = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    assert!(width * 4 <= pitch);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Post test readback"),
        size: (pitch * height) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    pass.encode(&mut encoder, &output.create_view(&Default::default()));
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(pitch),
                ..Default::default()
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    let (send, recv) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| send.send(r).unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let data = slice.get_mapped_range().unwrap();
    data.chunks_exact(pitch as usize)
        .flat_map(|row| row[..width as usize * 4].as_chunks::<4>().0.iter().copied())
        .collect()
}

#[test]
#[ignore = "Requires a headless wgpu adapter"]
fn headless_resolve() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::PRIMARY,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let mut fx = PostFx::new(&device, Rgba8UnormSrgb);
    let mut manual = PostFx::new(&device, Rgba8Unorm);

    // No second tone curve. Both attachment types must encode linear 0.5
    // as ~188, while alpha remains linear even on an sRGB attachment.
    for pass in [&mut fx, &mut manual] {
        let px = render(&device, &queue, pass, Settings::default(), 1, &[gray(HALF)])[0];
        assert!(
            px[0].abs_diff(188) <= 1 && px[3].abs_diff(128) <= 1,
            "{px:?}"
        );
    }

    let ramp = [
        0, 0x3000, 0x3400, HALF, ONE, 0x4000, 0x4400, 0x4800, 0x4c00, 0x7bff,
    ]
    .map(gray);
    let mut filmic = Settings::filmic(0.0);
    filmic.aa = 0.0;
    let neutral = render(&device, &queue, &mut fx, filmic, 10, &ramp);
    assert_eq!(neutral[0][0], 0);
    assert!(neutral.windows(2).all(|p| p[0][0] < p[1][0]), "{neutral:?}");
    assert!(neutral.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    filmic.exposure_ev = Some(1.0);
    let brighter = render(&device, &queue, &mut fx, filmic, 10, &ramp);
    assert_eq!(brighter[1..8], neutral[2..9]);

    // A saturated HDR color rolls off toward white without losing hue order.
    let rgb = render(
        &device,
        &queue,
        &mut fx,
        Settings::filmic(0.0),
        1,
        &[[0x4800, ONE, 0, ONE]],
    )[0];
    assert!(rgb[0] > rgb[1] && rgb[1] > rgb[2] && rgb[2] > 0, "{rgb:?}");

    let mut pattern = |bright: fn(usize, usize) -> bool| {
        let pixels: Vec<_> = (0..81)
            .map(|i| gray(if bright(i % 9, i / 9) { ONE } else { 0 }))
            .collect();
        render(&device, &queue, &mut fx, Settings::default(), 9, &pixels)
    };
    let axis = pattern(|x, _| x >= 4);
    assert!(
        axis.iter()
            .enumerate()
            .all(|(i, p)| p[0] == if i % 9 >= 4 { 255 } else { 0 })
    );
    let diagonal = pattern(|x, y| x >= y);
    // Expected sRGB values for linear coverage (1/8, 7/8) and (1/4, 3/4).
    assert!(diagonal[39][0].abs_diff(99) <= 2);
    assert!(diagonal[40][0].abs_diff(240) <= 2);
    assert_eq!((diagonal[38][0], diagonal[41][0]), (0, 255));
    let shallow = pattern(|x, y| x + 4 >= 2 * y);
    assert!(shallow[39][0].abs_diff(137) <= 2);
    assert!(shallow[40][0].abs_diff(225) <= 2);
    let stroke = pattern(|x, y| x == y);
    assert_eq!((stroke[39][0], stroke[40][0], stroke[41][0]), (0, 255, 0));
    let impulse = pattern(|x, y| x == 4 && y == 4);
    assert!((230..=245).contains(&impulse[40][0]));
    let checker = pattern(|x, y| (x + y) % 2 == 0);
    assert!((90..=120).contains(&checker[39][0]));
    assert!((230..=245).contains(&checker[40][0]));
    // Reuse the same texture after an abrupt change with no residual signal.
    assert!(pattern(|_, _| false).iter().all(|p| p[..3] == [0, 0, 0]));
    eprintln!(
        "Ramp {:?}, saturated RGB {rgb:?}, 45 deg {:?}, 2:1 {:?}, impulse {}, checker {:?}",
        neutral.iter().map(|p| p[0]).collect::<Vec<_>>(),
        &diagonal[39..=40],
        &shallow[39..=40],
        impulse[40][0],
        &checker[39..=40]
    );
}

#[test]
fn contrast_sharpen_controls() {
    assert_eq!(sharpen_strength(f32::NAN), 0.0);
    assert_eq!(sharpen_strength(f32::INFINITY), 0.0);
    assert_eq!(sharpen_strength(-1.0), 0.0);
    assert_eq!(sharpen_strength(4.0), 1.0);
    assert_eq!(sharpen_strength(0.35), 0.35);
}

#[test]
#[ignore = "Requires a headless wgpu adapter"]
fn headless_contrast_sharpen() {
    let gpu = crate::GpuContext::new_headless(9, 9).unwrap();
    let mut fx = PostFx::new(&gpu.device, Rgba8UnormSrgb);
    let mut filmic = Settings::filmic(0.0);
    filmic.aa = 0.0;
    let fine: Vec<_> = (0..81)
        .map(|i| {
            gray(if (i % 9 + i / 9) % 2 == 0 {
                0x3740
            } else {
                0x3880
            })
        })
        .collect();
    let flat = vec![gray(HALF); 81];
    let edge: Vec<_> = (0..81)
        .map(|i| gray(if i % 9 >= 4 { ONE } else { 0 }))
        .collect();
    let base = render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &fine);
    let flat_base = render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &flat);
    let edge_base = render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &edge);
    let debug_base = render(&gpu.device, &gpu.queue, &mut fx, Settings::BYPASS, 9, &fine);
    fx.set_contrast_sharpen(1.0);
    let sharpened = render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &fine);
    let contrast = |v: &[[u8; 4]]| v[40][0].abs_diff(v[41][0]);
    println!(
        "checker contrast sRGB: before {} after {}",
        contrast(&base),
        contrast(&sharpened)
    );
    assert!(contrast(&sharpened) > contrast(&base));
    assert!(sharpened.iter().zip(&base).all(|(a, b)| a[3] == b[3]));
    assert_eq!(
        flat_base,
        render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &flat)
    );
    assert_eq!(
        edge_base,
        render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &edge)
    );
    assert_eq!(
        debug_base,
        render(&gpu.device, &gpu.queue, &mut fx, Settings::BYPASS, 9, &fine)
    );
    fx.set_contrast_sharpen(0.0);
    assert_eq!(
        base,
        render(&gpu.device, &gpu.queue, &mut fx, filmic, 9, &fine)
    );
}

#[test]
fn alternative_aa_controls() {
    assert_eq!(aa_uniform(0.8, SpatialAaMode::Off), 0.0);
    assert_eq!(aa_uniform(0.8, SpatialAaMode::Tangent), 0.8);
    assert_eq!(aa_uniform(0.8, SpatialAaMode::FastApproximate), -0.8);
    assert_eq!(aa_uniform(0.0, SpatialAaMode::FastApproximate), 0.0);
}
#[test]
#[ignore = "Requires a headless wgpu adapter"]
fn headless_fast_approximate_aa() {
    let gpu = crate::GpuContext::new_headless(9, 9).unwrap();
    let mut fx = PostFx::new(&gpu.device, Rgba8UnormSrgb);
    let pattern = |f: fn(usize, usize) -> bool| {
        (0..81)
            .map(|i| gray(if f(i % 9, i / 9) { ONE } else { 0 }))
            .collect::<Vec<_>>()
    };
    let diagonal = pattern(|x, y| x >= y);
    let straight = pattern(|x, _| x >= 4);
    let stroke = pattern(|_, y| y == 4);
    let flat = vec![gray(HALF); 81];
    let checker = pattern(|x, y| (x + y) % 2 == 0);
    let render_pattern = |fx: &mut PostFx, pixels: &[[u16; 4]], settings: Settings| {
        render(&gpu.device, &gpu.queue, fx, settings, 9, pixels)
    };
    fx.set_spatial_aa_mode(SpatialAaMode::Off);
    let raw = render_pattern(&mut fx, &diagonal, Settings::default());
    let raw_straight = render_pattern(&mut fx, &straight, Settings::default());
    let raw_stroke = render_pattern(&mut fx, &stroke, Settings::default());
    let raw_flat = render_pattern(&mut fx, &flat, Settings::default());
    let raw_checker = render_pattern(&mut fx, &checker, Settings::default());
    fx.set_spatial_aa_mode(SpatialAaMode::Tangent);
    let tangent = render_pattern(&mut fx, &diagonal, Settings::default());
    let lit = Settings::filmic(0.);
    let impulses = render_pattern(&mut fx, &checker, lit);
    let lit_flat = render_pattern(&mut fx, &flat, lit);
    let lit_edge = render_pattern(&mut fx, &straight, lit);
    fx.set_scene_grade(&gpu.device, None, true);
    let filtered = render_pattern(&mut fx, &checker, lit);
    assert!(filtered[40][0] < impulses[40][0]);
    assert!(filtered[41][0] > impulses[41][0]);
    assert_eq!(lit_flat, render_pattern(&mut fx, &flat, lit));
    assert_eq!(lit_edge, render_pattern(&mut fx, &straight, lit));
    fx.set_grade(&gpu.device, None);
    assert_eq!(impulses, render_pattern(&mut fx, &checker, lit));
    fx.set_spatial_aa_mode(SpatialAaMode::FastApproximate);
    let fast = render_pattern(&mut fx, &diagonal, Settings::default());
    println!(
        "fast diagonal: raw {:?}, tangent {:?}, fast {:?}",
        &raw[39..41],
        &tangent[39..41],
        &fast[39..41]
    );
    assert_ne!(fast, raw);
    assert_ne!(fast, tangent);
    assert!((80..130).contains(&fast[39][0]) && (225..250).contains(&fast[40][0]));
    assert_eq!(
        raw_straight,
        render_pattern(&mut fx, &straight, Settings::default())
    );
    assert_eq!(
        raw_stroke,
        render_pattern(&mut fx, &stroke, Settings::default())
    );
    assert_eq!(
        raw_flat,
        render_pattern(&mut fx, &flat, Settings::default())
    );
    assert_ne!(
        raw_checker,
        render_pattern(&mut fx, &checker, Settings::default())
    );
    assert_eq!(raw, render_pattern(&mut fx, &diagonal, Settings::BYPASS));
    assert!(fast.iter().zip(raw).all(|(a, b)| a[3] == b[3]));
}
