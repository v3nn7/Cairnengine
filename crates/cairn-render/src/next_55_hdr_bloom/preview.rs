//! Synthetic HDR fixture for a side-by-side GPU comparison. No baked halos.
use super::*;
use image::{ImageEncoder, Rgba, RgbaImage};

const W: u32 = 640;
const H: u32 = 400;

fn noise(x: f32, y: f32) -> f32 {
    ((x * 131.7 + y * 47.1).sin() * 13271.3).fract().abs()
}

// Nonnegative finite fixture values below 64. No extra half-float dependency.
fn half(v: f32) -> u16 {
    if v < 1.0 / 16384.0 {
        (v * 16777216.0).round() as u16
    } else {
        (((v.to_bits() + 4096) >> 13) - (112 << 10)) as u16
    }
}

fn skyline(x: f32, y: f32) -> [f32; 3] {
    let v = (y / 260.0).clamp(0.0, 1.0);
    let mut rgb = [
        0.008 + 0.068 * v * v,
        0.018 + 0.136 * v * v,
        0.055 + 0.205 * v * v,
    ];
    if noise(x, y) > 0.998 && y < 194.0 {
        rgb = [0.5, 0.64, 0.86];
    }
    let r = x.hypot(y - 157.0);
    if (r - 95.0).abs() < 3.0 {
        rgb = [23.0, 6.0, 0.72];
    }
    if (r - 107.0).abs() < 0.7 {
        rgb = [1.75, 0.43, 0.08];
    }
    for i in 0..3 {
        let n = i as f32;
        let u = x + n * 89.0;
        let ridge = 215.0 + n * 32.0 - x.abs() * 0.22
            + (u * 0.038).sin() * 15.0
            + (u * 0.091).cos() * 5.0
            + (u * 0.27).sin() * 2.5
            + noise(x, n) * 2.0;
        if y > ridge {
            let a = 1.0 / (1.0 + n * 3.0);
            rgb = [0.024 * a, 0.062 * a, 0.114 * a];
        }
    }
    // Three dry-stacked stones, each with a thin rim facing the emitter.
    for (cx, cy, rx, ry) in [
        (0.0, 256.0, 56.0, 15.0),
        (-4.0, 233.0, 36.0, 12.0),
        (4.0, 216.0, 20.0, 9.0),
    ] {
        let edge = ((x - cx) / rx).hypot((y - cy + 0.08 * x) / ry) + 0.035 * (x * 0.17).sin();
        if edge < 1.0 {
            rgb = if edge > 0.89 && y < cy {
                [0.65, 0.18, 0.04]
            } else {
                [0.005, 0.009, 0.018]
            };
        }
    }
    for i in 0..4 {
        let dx = (x.abs() - 130.0 - 39.0 * i as f32).abs();
        let top = 248.0 - i as f32 * 18.0;
        if y > top && dx < 5.0 {
            rgb = if dx < 2.6 && y < top + 18.0 {
                [0.3, 9.0, 22.0]
            } else {
                [0.005, 0.014, 0.029]
            };
        }
    }
    rgb
}

fn fixture(x: u32, y: u32) -> Pixel {
    let x = x as f32 - W as f32 * 0.5;
    let y = y as f32;
    let rgb = if y < 266.0 {
        skyline(x, y)
    } else {
        let depth = (y - 266.0) / 134.0;
        let wave = noise((x * 0.056).floor(), y) - 0.5;
        let jitter = (2.0 + 34.0 * depth) * (wave + 0.45 * (y * 1.3 + x * 0.05).sin());
        let c = skyline(x + jitter * 0.56, 266.0 - depth * 186.0 + jitter);
        let k = (0.11 + 0.24 * noise(x, y)) * (1.0 - 0.7 * depth);
        [0.004 + k * c[0], 0.012 + k * c[1], 0.024 + k * c[2]]
    };
    [half(rgb[0]), half(rgb[1]), half(rgb[2]), ONE]
}

fn label(out: &mut RgbaImage, x: u32, enabled: bool) {
    // Small 5x7 labels keep the comparison independent of the system fonts.
    let b = [30, 17, 17, 30, 17, 17, 30];
    let l = [16, 16, 16, 16, 16, 16, 31];
    let o = [14, 17, 17, 17, 17, 17, 14];
    let m = [17, 27, 21, 21, 17, 17, 17];
    let n = [17, 25, 25, 21, 19, 19, 17];
    let f = [31, 16, 16, 30, 16, 16, 16];
    let text = [
        b,
        l,
        o,
        o,
        m,
        [0; 7],
        o,
        if enabled { n } else { f },
        if enabled { [0; 7] } else { f },
    ];
    for (i, glyph) in text.iter().enumerate() {
        for (j, row) in glyph.iter().enumerate() {
            for col in 0..5 {
                if row & (16 >> col) != 0 {
                    for p in 0..4 {
                        out.put_pixel(
                            x + 2 * (7 * i as u32 + col) + p % 2,
                            15 + 2 * j as u32 + p / 2,
                            Rgba([216, 229, 244, 255]),
                        );
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires wgpu and writes a PNG when CAIRN_BLOOM_PREVIEW is set"]
fn comparison() {
    let mut gpu = Gpu::new();
    let mut out = RgbaImage::from_pixel(2 * W + 4, H + 44, Rgba([10, 16, 25, 255]));
    let pixels: Vec<_> = (0..H)
        .flat_map(|y| (0..W).map(move |x| fixture(x, y)))
        .collect();
    let settings = Settings::default();
    let mut frames = Vec::new();
    for (x, intensity) in [(0, 0.0), (W + 4, settings.intensity)] {
        let (plan, data) = gpu.run(
            W,
            &pixels,
            PostSettings::filmic(0.0),
            Settings {
                intensity,
                ..settings
            },
            Budget::default(),
            true,
        );
        if intensity == 0.0 {
            assert_eq!(plan, Err(Skip::Disabled));
        } else {
            assert_eq!(plan.unwrap().levels, 6);
        }
        let frame = RgbaImage::from_raw(W, H, data).unwrap();
        image::imageops::replace(&mut out, &frame, x as i64, 44);
        label(&mut out, x + 18, intensity > 0.0);
        frames.push(frame);
    }
    let changed = frames[0]
        .pixels()
        .zip(frames[1].pixels())
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 0 && changed < pixels.len());
    eprintln!("{changed} of {} pixels changed", pixels.len());
    if std::env::var_os("CAIRN_BLOOM_PREVIEW").is_some() {
        let file = std::fs::File::create_new("Cairn-55-HDR-bloom.png").unwrap();
        image::codecs::png::PngEncoder::new(file)
            .write_image(
                &out,
                out.width(),
                out.height(),
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
    }
}
