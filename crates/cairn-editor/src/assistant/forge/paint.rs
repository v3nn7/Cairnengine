//! Seamless surface textures, drawn from noise when a model is painted.
use super::shapes::noise;
use glam::{Vec2, Vec3};
use serde::Deserialize;

pub const SIDE: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    #[default]
    Plain,
    Wood,
    Planks,
    Brick,
    Stone,
    Tiles,
    Plaster,
    Metal,
    Fabric,
    Snow,
}

impl Surface {
    pub const NAMES: [&'static str; 10] = [
        "plain", "wood", "planks", "brick", "stone", "tiles", "plaster", "metal", "fabric", "snow",
    ];

    /// Meters that one copy of the texture covers.
    pub fn repeat(self) -> f32 {
        match self {
            Self::Brick | Self::Planks => 1.0,
            Self::Stone | Self::Snow => 1.4,
            Self::Fabric => 0.25,
            _ => 0.8,
        }
    }

    pub fn roughness(self) -> f32 {
        match self {
            Self::Plain => 0.5,
            Self::Wood | Self::Planks => 0.62,
            Self::Tiles => 0.45,
            Self::Metal => 0.32,
            Self::Snow => 0.72,
            _ => 0.85,
        }
    }

    pub fn metallic(self) -> f32 {
        if self == Self::Metal { 1.0 } else { 0.0 }
    }

    /// Height from 0 to 1 and a brightness factor at a point of the unit square.
    fn sample(self, p: Vec2) -> (f32, f32) {
        let n = |scale: f32, seed: f32| tiled(p, scale, seed);
        let edge = |x: f32, w: f32| smooth(0.0, w, x.min(1.0 - x));
        match self {
            Self::Plain => {
                let h = n(24.0, 1.0);
                (0.5 + 0.1 * h, 0.96 + 0.06 * h)
            }
            Self::Wood => grain(p, 0.0),
            Self::Planks => {
                let row = (p.y * 5.0).floor();
                let y = (p.y * 5.0).fract();
                let gap = edge(y, 0.06);
                let (h, c) = grain(p, row * 7.3);
                let tone = 0.84 + 0.26 * hash(row, 3.0);
                (h * 0.35 + 0.65 * gap, c * tone * (0.35 + 0.65 * gap))
            }
            Self::Brick => {
                let row = (p.y * 12.0).floor();
                let x = (p.x * 4.0 + if row as i32 % 2 == 0 { 0.0 } else { 0.5 }).rem_euclid(4.0);
                let (bx, by) = (x.fract(), (p.y * 12.0).fract());
                let body = edge(bx, 0.045) * edge(by, 0.13);
                let tone = 0.76 + 0.34 * hash(x.floor(), row);
                let h = body * (0.8 + 0.2 * n(40.0, 2.0));
                // Mortar is brighter than the recess that it fills would suggest.
                (
                    h,
                    tone * body + 1.05 * (1.0 - body) * (0.75 + 0.25 * n(60.0, 5.0)),
                )
            }
            Self::Stone => {
                let (near, gap, id) = cells(p, 5.0);
                let body = smooth(0.02, 0.16, gap);
                let h = body * (1.0 - 0.45 * near) * (0.82 + 0.3 * n(20.0, 3.0));
                (
                    h,
                    (0.72 + 0.4 * id) * (0.45 + 0.55 * body) * (0.86 + 0.24 * n(30.0, 8.0)),
                )
            }
            Self::Tiles => {
                let row = (p.y * 5.0).floor();
                let x = (p.x * 5.0 + if row as i32 % 2 == 0 { 0.0 } else { 0.5 }).rem_euclid(5.0);
                let (tx, ty) = (x.fract(), (p.y * 5.0).fract());
                // Overlapping round shingles: each row rises toward its lower edge.
                let round = 1.0
                    - smooth(
                        0.0,
                        0.06,
                        ty - 1.0 + (1.0 - (2.0 * tx - 1.0).powi(2)).sqrt(),
                    );
                let side = edge(tx, 0.05);
                let h = (1.0 - ty) * 0.8 * side * (0.6 + 0.4 * round);
                (
                    h,
                    (0.78 + 0.3 * hash(x.floor(), row))
                        * (0.5 + 0.5 * side)
                        * (0.72 + 0.28 * (1.0 - ty)),
                )
            }
            Self::Plaster => {
                let h = 0.6 * n(9.0, 1.0) + 0.4 * n(33.0, 4.0);
                (h, 0.9 + 0.14 * h)
            }
            Self::Metal => {
                let h = tiled(Vec2::new(p.x * 0.06, p.y), 128.0, 2.0);
                (0.5 + 0.16 * h, 0.92 + 0.1 * h)
            }
            Self::Fabric => {
                let w = (p * 16.0 * std::f32::consts::TAU).map(f32::sin);
                let h = 0.5 + 0.25 * (w.x * w.y + w.x.max(w.y));
                (h, 0.8 + 0.22 * h)
            }
            Self::Snow => {
                let h = 0.55 * n(5.0, 1.0) + 0.3 * n(14.0, 6.0) + 0.15 * n(64.0, 9.0);
                (h, 0.95 + 0.06 * h)
            }
        }
    }

    fn relief(self) -> f32 {
        match self {
            Self::Plain => 0.15,
            Self::Metal => 0.12,
            Self::Wood => 0.35,
            Self::Plaster | Self::Fabric => 0.5,
            Self::Snow => 0.9,
            _ => 1.3,
        }
    }

    /// Color, normal and occlusion-roughness-metallic images.
    pub fn paint(
        self,
        color: Vec3,
        wear: f32,
        roughness: f32,
        metallic: f32,
    ) -> [image::RgbImage; 3] {
        let at = |x: u32, y: u32| (Vec2::new(x as f32, y as f32) + 0.5) / SIDE as f32;
        let samples: Vec<(f32, f32)> = (0..SIDE * SIDE)
            .map(|i| self.sample(at(i % SIDE, i / SIDE)))
            .collect();
        let height = |x: u32, y: u32| samples[(y % SIDE * SIDE + x % SIDE) as usize].0;
        let strength = self.relief() * (1.0 + 0.5 * wear);
        let dirt = |p: Vec2, h: f32| {
            let stain = 0.6 * tiled(p, 4.0, 21.0) + 0.4 * tiled(p, 13.0, 27.0);
            wear * (smooth(0.42, 0.8, stain) * 0.75 + 0.35 * (1.0 - h))
        };
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let base = image::RgbImage::from_fn(SIDE, SIDE, |x, y| {
            let (h, tone) = samples[(y * SIDE + x) as usize];
            let d = dirt(at(x, y), h).min(0.9);
            let own = color * tone;
            let gray = own.element_sum() / 3.0;
            let old = Vec3::new(0.34, 0.29, 0.23) * (0.3 + gray);
            image::Rgb(own.lerp(old, d * 0.7).to_array().map(|v| byte(srgb(v))))
        });
        let normal = image::RgbImage::from_fn(SIDE, SIDE, |x, y| {
            let dx = height(x + SIDE - 1, y) - height(x + 1, y);
            let dy = height(x, y + SIDE - 1) - height(x, y + 1);
            // glTF counts V downwards and expects green to point up.
            let n = Vec3::new(dx * strength * 4.0, -dy * strength * 4.0, 1.0).normalize();
            image::Rgb((n * 0.5 + 0.5).to_array().map(byte))
        });
        let mask = image::RgbImage::from_fn(SIDE, SIDE, |x, y| {
            let (h, _) = samples[(y * SIDE + x) as usize];
            let d = dirt(at(x, y), h);
            let r = roughness * (0.9 + 0.2 * (1.0 - h)) + 0.35 * d;
            image::Rgb([
                byte(0.55 + 0.45 * h),
                byte(r.max(0.04)),
                byte(metallic * (1.0 - 0.6 * d)),
            ])
        });
        [base, normal, mask]
    }
}

fn grain(p: Vec2, seed: f32) -> (f32, f32) {
    let bend = tiled(p, 3.0, seed + 11.0) * 0.5;
    let fiber = tiled(Vec2::new(p.x * 0.125, p.y), 96.0, seed);
    let rings = ((p.y * 9.0 + bend * 3.0) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    let h = 0.55 * fiber + 0.45 * rings;
    (h, 0.72 + 0.22 * rings + 0.18 * fiber)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(a: f32, b: f32) -> f32 {
    noise(Vec3::new(a.floor() * 3.0, b.floor() * 5.0, 17.0))
}

/// Noise that repeats over the unit square, from a walk on two circles cut into planes.
fn tiled(p: Vec2, scale: f32, seed: f32) -> f32 {
    let p = p * scale;
    let period = scale.round().max(1.0);
    let take =
        |ox: f32, oy: f32| noise(Vec3::new(p.x - ox * period, p.y - oy * period, seed * 7.0));
    // Blend with the copies of the neighbors near the right and the upper border.
    let (fx, fy) = (p.x / period, p.y / period);
    let (wx, wy) = (smooth(0.85, 1.0, fx), smooth(0.85, 1.0, fy));
    let low = take(0.0, 0.0) * (1.0 - wx) + take(1.0, 0.0) * wx;
    let high = take(0.0, 1.0) * (1.0 - wx) + take(1.0, 1.0) * wx;
    low * (1.0 - wy) + high * wy
}

/// Distance to the nearest stone, distance to the gap between stones, and a value per stone.
fn cells(p: Vec2, count: f32) -> (f32, f32, f32) {
    let p = p * count;
    let base = p.floor();
    let (mut first, mut second, mut id) = (9.0f32, 9.0f32, 0.0);
    for y in -1..=1 {
        for x in -1..=1 {
            let cell = base + Vec2::new(x as f32, y as f32);
            let own = Vec2::new(cell.x.rem_euclid(count), cell.y.rem_euclid(count));
            let jitter = Vec2::new(hash(own.x, own.y), hash(own.y + 40.0, own.x + 9.0));
            let d = (cell + 0.15 + 0.7 * jitter).distance(p);
            if d < first {
                (second, first, id) = (first, d, hash(own.x + 20.0, own.y + 31.0));
            } else {
                second = second.min(d);
            }
        }
    }
    (first, second - first, id)
}

pub fn srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

pub fn linear(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_repeat_without_a_seam_and_keep_their_color() {
        for name in Surface::NAMES {
            let surface: Surface = serde_json::from_value(name.into()).unwrap();
            let [base, normal, _] = surface.paint(Vec3::new(0.5, 0.2, 0.1), 0.0, 0.5, 0.0);
            let step = |a: u32, b: u32| {
                (0..SIDE)
                    .map(|y| i32::from(base[(a, y)][0]).abs_diff(i32::from(base[(b, y)][0])) as f32)
                    .sum::<f32>()
                    / SIDE as f32
            };
            let inside = (0..8)
                .map(|i| step(i * 29 + 3, i * 29 + 4))
                .fold(0.0, f32::max);
            assert!(step(SIDE - 1, 0) <= inside * 2.0 + 6.0, "{name} has a seam");
            let mean = |c: usize| base.pixels().map(|p| u64::from(p[c])).sum::<u64>();
            assert!(
                mean(0) > mean(1) && mean(1) > mean(2),
                "{name} lost its color"
            );
            assert!(
                normal.pixels().all(|p| p[2] > 127),
                "{name} has inward normals"
            );
        }
    }
}
