//! Offline orthographic capture of the live near meshes. No fixture
//! scenes, GPU or lighting rig. See materials/README.md for regeneration.
use super::*;
use glam::{Vec2, Vec3Swizzles};
use image::RgbaImage;

const SIZE: usize = 512;
const VIEWS: usize = 3;

struct Projection {
    right: Vec3,
    front: Vec3,
    lower: Vec2,
    span: Vec2,
}

impl Projection {
    fn new(mesh: &Mesh, family: usize, view: usize) -> Self {
        let (s, c) = (TAU * view as f32 / VIEWS as f32).sin_cos();
        let right = Vec3::new(c, 0., s);
        let front = right.cross(Vec3::Y);
        let mut min = Vec2::splat(f32::MAX);
        let mut max = -min;
        let range = &mesh.families[family].near;
        for &idx in &mesh.indices[range.start as usize..range.end as usize] {
            // Branches that vary between individual plants have already
            // faded to the original medium skeleton before this tier.
            if mesh.vertices[idx as usize].tint[1].abs() >= 3. {
                continue;
            }
            let p = Vec3::from(mesh.vertices[idx as usize].position);
            let xy = Vec2::new(p.dot(right), p.y);
            min = min.min(xy);
            max = max.max(xy);
        }
        // Round outward to centimetres in tree-height units and leave
        // a gutter even for bilinear filtering on smaller mip levels.
        let lower = (min * 100.).floor() * 0.01 - 0.032;
        let span = (max * 100.).ceil() * 0.01 + 0.032 - lower;
        Self {
            right,
            front,
            lower,
            span,
        }
    }

    fn project(&self, p: Vec3, n: usize) -> Vec3 {
        let uv = (Vec2::new(p.dot(self.right), p.y) - self.lower) / self.span;
        Vec3::new(uv.x * n as f32, (1. - uv.y) * n as f32, p.dot(self.front))
    }
}

fn linear(x: u8) -> f32 {
    let c = x as f32 / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(x: f32) -> u8 {
    let c = if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (c.clamp(0., 1.) * 255.).round() as u8
}

// The front-most leaves describe smaller lobes inside the tree.
// Estimate their local horizon in the same frame as the captured normal.
// Bending the normal keeps the response dynamic as the sun moves. Only
// a short-range, direction-independent accessibility goes in the pigment.
fn branch_relief(depth: &[f32], x: usize, y: usize, span: Vec2) -> (Vec2, f32) {
    let z = depth[y * SIZE + x];
    let mut shelter = 0.;
    let mut away = Vec2::ZERO;
    for (dx, dy) in [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ] {
        let step = Vec2::new(dx as f32, -dy as f32) * span / SIZE as f32;
        let mut blocked = 0.;
        for distance in [4, 9, 17, 31] {
            let i = x as i32 + dx * distance;
            let j = y as i32 + dy * distance;
            if !(0..SIZE as i32).contains(&i) || !(0..SIZE as i32).contains(&j) {
                continue;
            }
            let rise = depth[j as usize * SIZE + i as usize] - z;
            if rise > 0. {
                let run = step.length() * distance as f32;
                blocked += rise / rise.hypot(run);
            }
        }
        shelter += blocked;
        away -= step.normalize() * blocked;
    }
    (away * (1. / 12.), 1. - shelter / 32.)
}

#[test]
fn obscuring_bough_bends_light_towards_open_side() {
    let mut field = vec![0.; SIZE * SIZE];
    let x = SIZE / 2;
    let y = SIZE / 2;
    let span = Vec2::new(0.75, 1.2);
    assert_eq!(branch_relief(&field, x, y, span), (Vec2::ZERO, 1.));
    for row in field.as_chunks_mut::<SIZE>().0 {
        row[x + 1..].fill(0.1);
    }
    let (bent, sky) = branch_relief(&field, x, y, span);
    assert!(bent.x < -0.5 && bent.y.abs() < 1e-5);
    assert!((0.6..0.75).contains(&sky));
}

fn capture(
    mesh: &Mesh,
    maps: &[RgbaImage; 2],
    family: usize,
    basis: &Projection,
    samples: usize,
) -> RgbaImage {
    let n = SIZE * samples;
    let mut depth = vec![-f32::MAX; n * n];
    let mut data = vec![Vec3::ZERO; n * n];
    let range = &mesh.families[family].near;
    let lookup: [f32; 256] = std::array::from_fn(|i| linear(i as u8));
    for triangle in mesh.indices[range.start as usize..range.end as usize]
        .as_chunks::<3>()
        .0
    {
        let vertices = triangle.map(|i| mesh.vertices[i as usize]);
        if vertices[0].tint[1].abs() >= 3. {
            continue;
        }
        let [a, b, c] = vertices.map(|v| basis.project(v.position.into(), n));
        let ab = b.xy() - a.xy();
        let ac = c.xy() - a.xy();
        let det = ab.perp_dot(ac);
        if det.abs() < 1e-6 {
            continue;
        }
        let low = a.min(b).min(c).floor().as_uvec3();
        let high = a.max(b).max(c).ceil().as_uvec3();
        let [u, v, w] = vertices.map(|v| Vec3::from(v.uv_kind).xy());
        let [na, nb, nc] = vertices.map(|v| Vec3::from(v.normal));
        let layer = vertices[0].uv_kind[2];
        let map = &maps[usize::from(layer == 7.)];
        let lights = vertices.map(|v| {
            let access = v.tint[2] as u32;
            let sky = ((access >> 4) & 15) as f32 / 15.;
            let sides = [0, 8, 12, 20]
                .map(|i| ((access >> i) & 15) as f32)
                .iter()
                .sum::<f32>()
                / 60.;
            v.tint[0] * (0.39 + 0.48 * sky + 0.37 * sides)
        });
        for y in low.y..high.y {
            for x in low.x..high.x {
                let d = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a.xy();
                let j = d.perp_dot(ac) / det;
                let k = ab.perp_dot(d) / det;
                let i = 1. - j - k;
                if i.min(j).min(k) < 0. {
                    continue;
                }
                let z = a.z * i + b.z * j + c.z * k;
                let pos = y as usize * n + x as usize;
                if z <= depth[pos] {
                    continue;
                }
                let normal = (na * i + nb * j + nc * k).normalize_or_zero();
                let mut slope = Vec2::new(normal.dot(basis.right), normal.y);
                let mut green = 0.;
                if layer >= 0. {
                    assert!(matches!(layer, 0. | 7.));
                    let uv = (u * i + v * j + w * k).clamp(Vec2::ZERO, Vec2::splat(0.99999));
                    let p = map.get_pixel(
                        (uv.x * map.width() as f32) as u32,
                        (uv.y * map.height() as f32) as u32,
                    );
                    if p[3] < 128 {
                        continue;
                    }
                    // Local blade relief on top of the branch envelope.
                    let detail = Vec2::new(lookup[p[0] as usize], lookup[p[2] as usize]) - 0.5;
                    slope = (slope + detail * 0.68).clamp_length_max(1.);
                    let shade = Vec3::from(lights).dot(Vec3::new(i, j, k));
                    green = 0.07 + 1.53 * lookup[p[1] as usize] * shade;
                }
                depth[pos] = z;
                data[pos] = Vec3::new(0.5 + slope.x * 0.48, green, 0.5 + slope.y * 0.48);
            }
        }
    }
    let mut front = vec![f32::NEG_INFINITY; SIZE * SIZE];
    for (pos, z) in front.iter_mut().enumerate() {
        let start = (pos / SIZE * n + pos % SIZE) * samples;
        for row in 0..samples {
            let at = start + row * n;
            for &d in &depth[at..at + samples] {
                *z = z.max(d);
            }
        }
    }
    RgbaImage::from_fn(SIZE as u32, SIZE as u32, |x, y| {
        let mut count = 0;
        let mut sum = Vec3::ZERO;
        for row in 0..samples {
            let start = (y as usize * samples + row) * n + x as usize * samples;
            for k in start..start + samples {
                if depth[k] > -f32::MAX {
                    sum += data[k];
                    count += 1;
                }
            }
        }
        let mut pixel = sum / count.max(1) as f32;
        if pixel.y > 0.07 {
            let (away, sky) = branch_relief(&front, x as usize, y as usize, basis.span);
            let slope = (pixel.xz() - 0.5) / 0.48;
            let bent = (slope * 0.98 + away * 0.73).clamp_length_max(1.);
            let leaf = (pixel.y - 0.07) * (0.18 + 1.04 * sky * sky);
            pixel = Vec3::new(0.5 + 0.48 * bent.x, 0.07 + leaf, 0.5 + 0.48 * bent.y);
        }
        let [r, g, b] = pixel.to_array().map(encode);
        let a = (255 * count + samples * samples / 2) / (samples * samples);
        image::Rgba([r, g, b, a as u8])
    })
}

#[test]
fn stand_frames_fit_mesh_and_all_layers_retain_leaf_relief() {
    let mut mesh = Mesh::default();
    mesh.templates();
    assert_eq!(mesh.far.len(), 12 * 3);
    let source = include_str!("../stand.wgsl");
    let frames: Vec<_> = source
        .lines()
        .filter(|l| l.starts_with("    vec4f("))
        .collect();
    assert_eq!(frames.len(), 9);
    for (i, layer) in [12, 13, 15, 16, 36, 37, 38, 39, 40].into_iter().enumerate() {
        let frame = Projection::new(&mesh, i / VIEWS, i % VIEWS);
        assert_eq!(
            frames[i],
            format!(
                "    vec4f({:.3},{:.3},{:.3},{:.3}),",
                frame.lower.x, frame.lower.y, frame.span.x, frame.span.y
            )
        );
        let image = super::super::atlas::layer(layer);
        let mut slopes = [0; 4];
        let mut bark = 0;
        let mut partial = 0;
        for (index, p) in image.as_chunks::<4>().0.iter().enumerate() {
            if p[3] == 0 {
                continue;
            }
            let (x, y) = (index % SIZE, index / SIZE);
            assert!(x > 8 && y > 8 && x < SIZE - 9 && y < SIZE - 9);
            partial += usize::from(p[3] < 255);
            if p[3] < 128 {
                continue;
            }
            if p[1] < 35 {
                bark += 1;
            } else {
                slopes[0] += usize::from(p[0] < 157);
                slopes[1] += usize::from(p[0] > 214);
                slopes[2] += usize::from(p[2] < 157);
                slopes[3] += usize::from(p[2] > 214);
            }
        }
        assert!(
            partial > 3000 && bark > 100 && slopes.iter().all(|n| *n > 500),
            "view {i}: {bark} bark, {partial} partial, {slopes:?}"
        );
    }
}

#[test]
#[ignore = "offline asset generation, set CAIRN_BAKE_TREES to a fresh output directory"]
fn bake_tree_views() {
    let Some(path) = std::env::var_os("CAIRN_BAKE_TREES") else {
        return;
    };
    let out = std::path::PathBuf::from(path);
    std::fs::create_dir(&out).unwrap();
    let mut mesh = Mesh::default();
    mesh.templates();
    let maps = std::array::from_fn(super::super::atlas::bough);
    for family in [BROAD, SILVER, ASPEN] {
        for view in 0..VIEWS {
            let basis = Projection::new(&mesh, family, view);
            let idx = family * VIEWS + view;
            println!(
                "view {idx}: vec4f({:.3},{:.3},{:.3},{:.3}),",
                basis.lower.x, basis.lower.y, basis.span.x, basis.span.y
            );
            let image = capture(&mesh, &maps, family, &basis, 4);
            image.save(out.join(format!("stand_{idx}.png"))).unwrap();
        }
    }
}
