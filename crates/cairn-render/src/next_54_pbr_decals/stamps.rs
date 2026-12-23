//! Small built-in, deterministic decal texture set. No assets or file I/O.
use super::Stamp;
use glam::{Vec2, Vec3, vec2, vec3};

pub(super) const SIDE: u32 = 256;

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e3779b1) ^ (y as u32).wrapping_mul(0x85ebca77);
    h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32
}

fn noise(p: Vec2) -> f32 {
    let i = p.floor();
    let (x, y) = (i.x as i32, i.y as i32);
    let f = p - i;
    let t = f * f * (3.0 - 2.0 * f);
    let row = |j| hash(x, j) * (1.0 - t.x) + hash(x + 1, j) * t.x;
    row(y) * (1.0 - t.y) + row(y + 1) * t.y
}

fn smooth(lo: f32, hi: f32, value: f32) -> f32 {
    let t = ((value - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Default, Clone, Copy)]
struct Pixel {
    color: Vec3,
    alpha: f32,
    orm: Vec3,
    height: f32,
    normal: Vec3,
}

fn stamp(kind: Stamp, p: Vec2) -> Pixel {
    let broad = noise(p * 4.2 + vec2(13.3, 7.1));
    let grain = noise(p * 29.0);
    let fine = noise(p * 103.0);
    let dirt = 0.52 * broad + 0.30 * grain + 0.18 * fine;
    let (x, y) = (p.x, p.y);
    let (color, alpha, orm, height) = match kind {
        Stamp::Mud => {
            // Wet center, raised dry clods and scattered satellite droplets.
            let rim =
                p.length() + 0.58 * (broad - 0.5) + 0.23 * (grain - 0.5) + 0.10 * (fine - 0.5);
            let body = 1.0 - smooth(0.55, 0.61, rim);
            let grid = p * 12.0;
            let cell = grid.floor();
            let offset = vec2(noise(cell), noise(cell + vec2(81.0, 2.0)));
            let dist = (grid - cell - (0.2 + 0.6 * offset)).length();
            let radius = 0.28 * noise(cell + vec2(31.0, 17.0)).powi(3);
            let drop = (1.0 - smooth(radius - 0.06, radius + 0.01, dist))
                * (1.0 - smooth(0.70, 0.98, p.length()));
            let alpha = body.max(drop);
            let dry = smooth(0.33, 0.76, 0.55 * dirt + 0.60 * rim);
            let clay = vec3(0.065, 0.025, 0.009).lerp(vec3(0.29, 0.119, 0.039), dry);
            (
                clay * (0.58 + 0.82 * dirt),
                alpha,
                vec3(0.69 + 0.28 * dirt, 0.28 + 0.46 * dry, 0.0),
                alpha * (1.12 + (0.20 + 0.75 * dry) * grain + 0.13 * fine),
            )
        }
        Stamp::BootPrint => {
            // Asymmetric sole, separated heel, chevron cuts and shoulder lugs.
            let width = 0.61 + 0.22 * smooth(-0.1, 0.5, -y)
                - 0.18 * smooth(0.0, 0.28, y) * smooth(-0.2, 0.1, x);
            let u = (x + 0.075 * y) / width;
            let cap = ((y.abs() - 0.60).max(0.0) / 0.33).powi(2);
            let edge = (u * u + cap).sqrt() + 0.075 * (grain - 0.5);
            let outline = 1.0 - smooth(0.96, 1.02, edge);
            let split = smooth(0.055, 0.08, (y - 0.31).abs());
            let lug = if u.abs() > 0.67 {
                -0.065 * u.abs()
            } else {
                0.15 * u.abs()
            };
            let phase = (y + lug + 0.014 * (grain - 0.5)).rem_euclid(0.167);
            let cuts = smooth(0.025, 0.044, (phase - 0.0835).abs())
                * smooth(0.028, 0.06, (u.abs() - 0.64).abs());
            let tread = outline * split * cuts.max(smooth(0.88, 0.96, edge) * 0.75);
            let alpha = tread * (0.76 + 0.24 * fine) * smooth(0.15, 0.38, dirt);
            (
                vec3(0.12, 0.055, 0.019) * (0.35 + 0.95 * dirt),
                alpha,
                vec3(0.53 + 0.25 * grain, 0.36 + 0.26 * fine, 0.0),
                -tread * (1.2 + 0.40 * grain) + 0.18 * fine,
            )
        }
        Stamp::Wear => {
            // Broken, shallow scratches expose a smoother metal substrate.
            let along = vec2(x, y + x * 0.32 + 0.055 * (broad - 0.5));
            let streak = noise(along * vec2(2.9, 86.0));
            let chips = noise(along * vec2(11.0, 30.0));
            let mask = 0.48 * streak + 0.27 * chips + 0.25 * dirt
                - 0.21 * (x * x + 1.8 * along.y * along.y);
            let alpha = smooth(0.465, 0.61, mask) * (1.0 - smooth(0.80, 0.98, p.length()));
            let bright = 0.27 + 0.53 * streak + 0.11 * fine;
            (
                vec3(0.91, 0.92, 0.94) * bright,
                alpha,
                vec3(0.89, 0.20 + 0.22 * grain, 0.96),
                -alpha * (0.46 + streak * 0.55) + 0.1 * fine,
            )
        }
    };
    Pixel {
        color,
        alpha,
        orm,
        height,
        normal: Vec3::Z,
    }
}

fn downsample(samples: [Pixel; 4]) -> Pixel {
    let mut p = Pixel::default();
    for s in samples {
        p.alpha += s.alpha;
        p.color += s.color * s.alpha;
        p.normal += s.normal * s.alpha;
        p.orm += vec3(s.orm.x, s.orm.y * s.orm.y, s.orm.z) * s.alpha;
    }
    if p.alpha > 0.0 {
        p.color /= p.alpha;
        p.orm /= p.alpha;
        p.orm.y = p.orm.y.sqrt();
    }
    p.normal = p.normal.try_normalize().unwrap_or(Vec3::Z);
    p.alpha *= 0.25;
    p
}

fn srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

fn rgba(rgb: Vec3, a: f32) -> [u8; 4] {
    rgb.extend(a)
        .to_array()
        .map(|x| (255.0 * x.clamp(0.0, 1.0)).round() as u8)
}

pub(super) fn generate() -> [Vec<[u8; 4]>; 3] {
    let mut arrays = std::array::from_fn(|_| Vec::with_capacity((4 * SIDE * SIDE) as usize));
    for kind in [Stamp::Mud, Stamp::BootPrint, Stamp::Wear] {
        let mut width = SIDE as usize;
        let mut pixels: Vec<_> = (0..width * width)
            .map(|i| {
                let uv = (vec2((i % width) as f32, (i / width) as f32) + 0.5) / SIDE as f32;
                stamp(kind, 2.0 * uv - 1.0)
            })
            .collect();
        for y in 1..width - 1 {
            for x in 1..width - 1 {
                let i = x + y * width;
                let du = pixels[i - 1].height - pixels[i + 1].height;
                let dv = pixels[i - width].height - pixels[i + width].height;
                pixels[i].normal = vec3(du, dv, 2.0).normalize();
            }
        }
        loop {
            for p in &pixels {
                arrays[0].push(rgba(p.color.map(srgb), p.alpha));
                arrays[1].push(rgba(0.5 * p.normal + 0.5, 1.0));
                arrays[2].push(rgba(p.orm, 1.0));
            }
            if width == 1 {
                break;
            }
            let half = width / 2;
            pixels = (0..half * half)
                .map(|i| {
                    let k = 2 * (i % half + (i / half) * width);
                    downsample([
                        pixels[k],
                        pixels[k + 1],
                        pixels[k + width],
                        pixels[k + width + 1],
                    ])
                })
                .collect();
            width = half;
        }
    }
    arrays
}
