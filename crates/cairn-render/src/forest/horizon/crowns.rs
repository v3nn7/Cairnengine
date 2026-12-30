//! Offline bake of the forest surface seen between distant silhouettes.
//! A 256 m torus of irregular crowns, sampled at half-metre intervals.
//! The angular maps retain the slope of the highest neighbour in eight
//! directions so the scene sun can change without regenerating the maps.
use super::*;
use image::RgbaImage;

const N: i32 = 512;
const DIRECTIONS: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];

fn index(x: i32, z: i32) -> usize {
    (z.rem_euclid(N) * N + x.rem_euclid(N)) as usize
}

#[derive(Clone, Copy, Default)]
struct Tip {
    height: f32,
    pigment: f32,
}

fn canopy() -> Vec<Tip> {
    let mut surface = vec![Tip::default(); (N * N) as usize];
    for z in 0..48 {
        for x in 0..48 {
            let r = |salt| noise(x, z, salt);
            let root = (vec2(x as f32, z as f32) + vec2(r(11), r(31))) * N as f32 / 48.;
            let height = 8.5 + 7.5 * r(88);
            let radius = 6.9 + 5.4 * r(79);
            let pigment = 0.46 + 0.38 * r(333);
            for lobe in 0_u32..9 {
                let t = |salt: u32| r(501 + 17 * lobe + salt);
                let angle = lobe as f32 * 2.39996 + r(356) * std::f32::consts::TAU;
                let arm = if lobe == 0 { 0. } else { 0.32 + 0.46 * t(3) };
                let center = root + arm * radius * Vec2::from_angle(angle);
                let width = radius * if lobe == 0 { 0.84 } else { 0.35 + 0.27 * t(2) };
                let span = vec2(width, width * (0.78 + 0.48 * t(4)));
                let top = height - arm * (1.9 + 2.6 * t(7)) + 0.9 * t(11);
                let light = pigment * (0.83 + 0.32 * t(9));
                let start = (center - span).floor().as_ivec2();
                let end = (center + span).ceil().as_ivec2();
                for j in start.y..=end.y {
                    for i in start.x..=end.x {
                        let d = (vec2(i as f32, j as f32) - center) / span;
                        let a = 1. - d.length_squared();
                        if a <= 0. {
                            continue;
                        }
                        let y = top - width * 0.49 * (1. - a.sqrt());
                        let sample = &mut surface[index(i, j)];
                        if y > sample.height {
                            *sample = Tip {
                                height: y,
                                pigment: light,
                            };
                        }
                    }
                }
            }
        }
    }
    for (i, p) in surface.iter_mut().enumerate() {
        let n = noise(i as i32, 11, 571);
        p.height += 0.44 * n;
        p.pigment *= 0.76 + 0.43 * n;
    }
    surface
}

fn skyline(surface: &[Tip], x: i32, z: i32, dir: (i32, i32)) -> f32 {
    let (u, v) = dir;
    let foot = surface[index(x, z)].height + 0.27;
    let mut slope = 0_f32;
    for step in [2, 3, 4, 5, 6, 8, 10, 12, 15, 18, 22, 27, 34, 42, 52] {
        let h = surface[index(x + u * step, z + v * step)].height;
        slope = slope.max((h - foot) / step as f32);
    }
    // Convert slope to the sine of the minimum solar elevation.
    slope / (slope * slope + 0.25 * (u * u + v * v) as f32).sqrt()
}

fn pixel(v: [f32; 4]) -> image::Rgba<u8> {
    image::Rgba(std::array::from_fn(|i| {
        let c = v[i].clamp(0., 1.);
        let encoded = if i == 3 {
            c
        } else if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (encoded * 255.).round() as u8
    }))
}

fn texels(surface: &[Tip], x: i32, z: i32) -> [image::Rgba<u8>; 3] {
    let samples = DIRECTIONS.map(|dir| skyline(surface, x, z, dir));
    let sky = 1. - samples.iter().map(|s| s * s).sum::<f32>() * 0.125;
    let h = |i, j| surface[index(x + i, z + j)].height;
    let p = surface[index(x, z)];
    let n = Vec3::new(h(-1, 0) - h(1, 0), 1.35, h(0, -1) - h(0, 1)).normalize();
    let tone = p.pigment * (0.36 + sky * 0.64);

    [
        pixel([0.5 + 0.5 * n.x, tone, 0.5 + 0.5 * n.z, p.height / 18.]),
        pixel(samples[..4].try_into().unwrap()),
        pixel(samples[4..].try_into().unwrap()),
    ]
}

#[test]
fn loaded_hill_maps_agree_with_the_wrapped_canopy() {
    let surface = canopy();
    let layers = [1, 8, 9].map(super::super::atlas::layer);
    for x in [-1, 0, 1, 73, 203, N - 2, N] {
        for z in [-1, 0, 42, 235, N - 2, N] {
            let at = index(x, z) * 4;
            for (layer, expected) in layers.iter().zip(texels(&surface, x, z)) {
                for (&actual, value) in layer[at..at + 4].iter().zip(expected.0) {
                    assert!(
                        actual.abs_diff(value) <= 1,
                        "at {x},{z}: {actual} vs {value}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "offline forest canopy generation, set CAIRN_BAKE_RIDGES to a fresh directory"]
fn bake_hills() {
    let Some(path) = std::env::var_os("CAIRN_BAKE_RIDGES") else {
        return;
    };
    let out = std::path::PathBuf::from(path);
    std::fs::create_dir(&out).unwrap();
    let surface = canopy();
    let [mut canopy, mut axes, mut diagonals] =
        std::array::from_fn(|_| RgbaImage::new(N as u32, N as u32));
    for z in 0..N {
        for x in 0..N {
            let [top, axis, diag] = texels(&surface, x, z);
            canopy.put_pixel(x as u32, z as u32, top);
            axes.put_pixel(x as u32, z as u32, axis);
            diagonals.put_pixel(x as u32, z as u32, diag);
        }
    }
    for (name, img) in [("canopy", canopy), ("axes", axes), ("diagonals", diagonals)] {
        img.save(out.join(format!("hills_{name}.png"))).unwrap();
    }
}

#[test]
fn trees_across_a_tile_boundary_block_only_the_correct_sun_angles() {
    let mut heights = vec![Tip::default(); (N * N) as usize];
    heights[index(-3, 0)].height = 2.27;
    heights[index(4, -4)].height = 8.27;
    let angles = DIRECTIONS.map(|v| skyline(&heights, 0, 0, v));
    assert!((angles[2] - 0.8).abs() < 0.0001);
    assert!((angles[7] - 8. / 72_f32.sqrt()).abs() < 0.0001);
    for i in [0, 1, 3, 4, 5, 6] {
        assert_eq!(angles[i], 0.);
    }
    assert_eq!(angles, DIRECTIONS.map(|v| skyline(&heights, N, -N, v)));
}
