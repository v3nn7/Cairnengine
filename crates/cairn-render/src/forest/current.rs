//! Half-metre samples of the generated channel and a periodic slope spectrum.
//! Both stay resident. The current is rebuilt only with the terrain.
use super::wake::{DEPTH, ORIGIN, WIDTH};
use cairn_scene::{
    ForestSettings,
    forest::{RIVER_LEVEL, bank, noise},
};
use glam::Vec2;
use std::sync::OnceLock;

const W: usize = WIDTH * 2;
const H: usize = DEPTH * 2;
const N: usize = 256;
const DX: f32 = 0.5;
type Pixel = [u8; 4];

pub(crate) struct RiverCurrent {
    pub flow: wgpu::TextureView,
    pub slopes: wgpu::TextureView,
}

fn point(x: usize, z: usize) -> Vec2 {
    ORIGIN + DX * (Vec2::new(x as f32, z as f32) + Vec2::splat(0.5))
}

fn channel(f: ForestSettings, rocks: impl Iterator<Item = (Vec2, f32)>) -> Vec<Pixel> {
    let mut depth = vec![0_f32; W * H];
    for z in 0..H {
        for x in 0..W {
            let p = point(x, z);
            if bank(p.x, p.y) < 8. {
                depth[z * W + x] = (RIVER_LEVEL - f.ground(p.x, p.y)).clamp(0., 2.);
            }
        }
    }
    // Local constrictions divert the current around exposed rock shoulders.
    // Keep actual depth separate from the transport cross section.
    let mut open = depth.clone();
    for (p, r) in rocks {
        let q = ((p - ORIGIN) / DX).floor().as_ivec2();
        let range = ((r + 0.48) / DX).ceil() as i32;
        for z in (q.y - range).max(0)..=(q.y + range).min(H as i32 - 1) {
            for x in (q.x - range).max(0)..=(q.x + range).min(W as i32 - 1) {
                let d = point(x as usize, z as usize).distance(p);
                let free = ((d - r + 0.12) / 0.60).clamp(0., 1.);
                open[z as usize * W + x as usize] *= 0.05 + 0.95 * free * free * (3. - 2. * free);
            }
        }
    }
    let field = velocity(&open);
    let mut pixels = vec![[128, 0, 0, 0]; W * H];
    for z in 1..H - 1 {
        for x in 1..W - 1 {
            let i = z * W + x;
            let v = field[i];
            let shear =
                (field[i + 1] - field[i - 1]).length() + (field[i + W] - field[i - W]).length();
            pixels[i] = [
                (128. + v.x * 126.).round() as u8,
                (v.y * 170.).round() as u8,
                (depth[i] * 127.5).round() as u8,
                (shear * 196.).round() as u8,
            ];
        }
    }
    pixels
}

// Distribute a nominal 5 m³/s according to depth^1.5. The cumulative
// flux fraction labels a streamline. Taking its longitudinal derivative
// gives cross-channel travel at bends, bars and changes in width.
// Shallow end pools taper to rest instead of accelerating without bound.
fn velocity(open: &[f32]) -> Vec<Vec2> {
    let mut stream = vec![0_f32; W * H];
    let mut field = vec![Vec2::ZERO; W * H];
    for z in 0..H {
        let mut flux = 0.;
        for x in 0..W {
            let i = z * W + x;
            let weight = open[i] * open[i].sqrt() * DX;
            stream[i] = flux + 0.5 * weight;
            flux += weight;
        }
        let discharge = 5. * (flux / 6.).min(1.).powi(2);
        for x in 0..W {
            let i = z * W + x;
            stream[i] /= flux.max(1e-5);
            field[i].y = discharge * open[i].sqrt() / flux.max(1e-5);
        }
    }
    for z in 2..H - 2 {
        for x in 1..W - 1 {
            let i = z * W + x;
            let cross = stream[i + 1] - stream[i - 1];
            let along = (stream[i + 2 * W] - stream[i - 2 * W]) * 0.5;
            let slope = (-along / cross.max(0.012)).clamp(-0.88, 0.88);
            field[i].x = slope * field[i].y;
        }
    }
    field
}

// The two pairs of channels are independent sums of periodic surface
// gradients. Integral wave numbers close at the tile boundaries. The
// runtime reads both bands together and shifts them with local velocity.
fn spectrum() -> &'static [Vec<Pixel>] {
    static DATA: OnceLock<Vec<Vec<Pixel>>> = OnceLock::new();
    DATA.get_or_init(|| {
        let mut raw = vec![[0_f32; 4]; N * N];
        let sine: [f32; N] =
            std::array::from_fn(|i| (std::f32::consts::TAU * i as f32 / N as f32).sin());
        for i in 0..112 {
            let small = i >= 56;
            let k = if small {
                22. + 65. * noise(i, 5, 423)
            } else {
                4. + 17. * noise(i, 7, 512)
            };
            let angle = (noise(i, 6, 728) - 0.5) * 2.68;
            let a = (k * angle.sin()).round() as i32;
            let b = (k * angle.cos()).round() as i32;
            let phase = (noise(i, 8, 388) * N as f32) as i32;
            let dir = Vec2::new(a as f32, b as f32).normalize();
            let ch = if small { 2 } else { 0 };
            for z in 0..N {
                for x in 0..N {
                    let t = (a * x as i32 + b * z as i32 + phase) as usize & (N - 1);
                    let slope = dir * sine[t];
                    raw[z * N + x][ch] += slope.x;
                    raw[z * N + x][ch + 1] += slope.y;
                }
            }
        }
        let mut levels = Vec::new();
        let mut n = N;
        loop {
            levels.push(
                raw.iter()
                    .map(|p| p.map(|v| (128. + v * 9.).round() as u8))
                    .collect(),
            );
            if n == 1 {
                break;
            }
            for z in 0..n / 2 {
                for x in 0..n / 2 {
                    let i = 2 * (z * n + x);
                    raw[z * n / 2 + x] = std::array::from_fn(|c| {
                        0.25 * (raw[i][c] + raw[i + 1][c] + raw[i + n][c] + raw[i + n + 1][c])
                    });
                }
            }
            n /= 2;
            raw.truncate(n * n);
        }
        levels
    })
}

impl RiverCurrent {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        f: ForestSettings,
        rocks: impl Iterator<Item = (Vec2, f32)>,
    ) -> Self {
        let upload = |label: &str, w: usize, h: usize, levels: &[Vec<Pixel>]| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w as u32,
                    height: h as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (mip, pixels) in levels.iter().enumerate() {
                let width = (w >> mip) as u32;
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        mip_level: mip as u32,
                        ..texture.as_image_copy()
                    },
                    bytemuck::cast_slice(pixels),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * width),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width,
                        height: (h >> mip) as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
            texture.create_view(&Default::default())
        };
        Self {
            flow: upload(
                "Channel velocity, depth and shear",
                W,
                H,
                &[channel(f, rocks)],
            ),
            slopes: upload("Advected water slopes", N, N, spectrum()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::forest::river_center;

    #[test]
    fn flux_is_conserved_in_wide_channels_and_tapers_in_end_pools() {
        let mut open = vec![0.; W * H];
        for (z, d) in [(12, 1.), (24, 1.5), (36, 0.01)] {
            for row in z - 2..=z + 2 {
                open[row * W + 20..row * W + 40].fill(d);
            }
        }
        let v = velocity(&open);
        for z in [12, 24, 36] {
            let flux: f32 = (z * W..z * W + W)
                .map(|i| {
                    assert_eq!(v[i].x, 0.);
                    open[i] * v[i].y * DX
                })
                .sum();
            if z == 36 {
                assert!(flux > 0. && flux < 0.001);
            } else {
                assert!((flux - 5.).abs() < 1e-4);
            }
        }
        assert_eq!(v[0], Vec2::ZERO);
    }

    #[test]
    fn terrain_drives_both_bend_directions_and_rocks_divert_the_current() {
        let f = ForestSettings::default();
        let base = channel(f, std::iter::empty());
        let mut turns = [0; 2];
        let mut matching = [0; 2];
        let center = |z| {
            let x = river_center(point(0, z).y);
            ((x - ORIGIN.x) / DX) as usize
        };
        for z in 1..H - 1 {
            let x = center(z);
            let p = point(x, z);
            if p.y.abs() > 100. {
                continue;
            }
            let [vx, vz, d, _] = base[z * W + x];
            assert!(vz > 0);
            let depth = (RIVER_LEVEL - f.ground(p.x, p.y)).clamp(0., 2.);
            assert!((d as f32 / 127.5 - depth).abs() < 0.004);
            assert_eq!(base[z * W + 1], [128, 0, 0, 0]);
            let slope = (river_center(p.y + 1.) - river_center(p.y - 1.)) * 0.5;
            if slope.abs() > 0.3 {
                let side = usize::from(slope > 0.);
                turns[side] += 1;
                matching[side] += i32::from((vx as f32 - 128.) * slope > 0.);
            }
        }
        for i in 0..2 {
            assert!(
                turns[i] > 10 && matching[i] * 10 >= turns[i] * 9,
                "{matching:?} / {turns:?}"
            );
        }
        let z = H / 2;
        let x = center(z);
        let i = z * W + x;
        let rock = channel(f, std::iter::once((point(x, z), 0.4)));
        assert_eq!(base[i][2], rock[i][2]);
        assert!(rock[i][1] < base[i][1] / 2);
        assert!(rock[i + 3][1] > base[i + 3][1]);
    }

    #[test]
    fn both_slope_bands_filter_down_to_a_flat_surface() {
        let levels = spectrum();
        assert_eq!(levels.len(), 9);
        assert_eq!(levels[8], [[128; 4]]);
        for c in 0..4 {
            let rms = |level: usize| {
                let pixels = &levels[level];
                (pixels
                    .iter()
                    .map(|p| (p[c] as f32 - 128.).powi(2))
                    .sum::<f32>()
                    / pixels.len() as f32)
                    .sqrt()
            };
            assert!((10.0..55.).contains(&rms(0)));
            assert!(rms(0) > rms(2) && rms(2) > rms(5));
        }
    }
}
