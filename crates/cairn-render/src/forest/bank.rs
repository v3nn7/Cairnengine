//! Static contact shade for planted rushes, sedges and shingle. A metre of overlap
//! keeps filtered lookup continuous where the two 164 m halves meet.
use super::{
    Mesh,
    geometry::{Instance, grass_root},
    wake::{DEPTH, ORIGIN, WIDTH},
};
use cairn_scene::forest::RIVER_LEVEL;
use glam::{Vec2, Vec3Swizzles};

const SAMPLES: usize = 12;
const W: usize = WIDTH * SAMPLES;
const H: usize = (DEPTH / 2 + 1) * SAMPLES;

pub(super) fn texture(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Riverbank contact shade"),
        size: wgpu::Extent3d {
            width: W as u32,
            height: H as u32,
            depth_or_array_layers: 2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

// Same quarter-turn and wrap as forest_vertex for both folded fans and
// the underlying fine leaves. Recover the seed after packing as f32.
fn root(plant: &Instance, local: Vec2) -> (Vec2, f32) {
    let [x, y, z, h] = plant.base;
    let [a, b, code, k] = plant.variation;
    let seed = -code - 5.;
    let uv = (local * 0.5 + Vec2::splat(0.5) + Vec2::new(seed, (seed * 19.17).fract())).fract()
        - Vec2::splat(0.5);
    let offset = match (seed * 4.) as u32 {
        0 => uv,
        1 => uv.perp(),
        2 => -uv,
        _ => -uv.perp(),
    } * 0.25;
    let depth = y + offset.dot(Vec2::new(a, b)) + offset.element_sum().max(0.) * k - RIVER_LEVEL;
    let t = ((depth - 0.015) / (0.07 + 0.22 * (seed * 5.48).fract())).clamp(0., 1.);
    (Vec2::new(x, z) + offset, h * t * t * (3. - 2. * t))
}

fn stamp(map: &mut [u8], p: Vec2, h: f32, radius: f32) {
    ellipse(map, p, h, Vec2::splat(radius))
}

fn ellipse(map: &mut [u8], p: Vec2, h: f32, radius: Vec2) {
    if h <= 0.05 {
        return;
    }
    let center = (p - ORIGIN) * SAMPLES as f32;
    let r = radius * SAMPLES as f32;
    let extent = |v: f32, r: f32, max: usize| {
        ((v - r).floor() as usize).min(max)..((v + r).ceil() as usize).min(max)
    };
    for iz in extent(center.y, r.y, 2 * (H - SAMPLES)) {
        for ix in extent(center.x, r.x, W) {
            let delta = Vec2::new(ix as f32 + 0.5, iz as f32 + 0.5) - center;
            let falloff = 1. - (delta / r).length_squared();
            if falloff <= 0. {
                continue;
            }
            let amount = (255. * falloff * falloff * (1.55 * h).min(1.)).round() as u8;
            let mut store = |row: usize| {
                let v = &mut map[row * W + ix];
                *v = (*v).max(amount);
            };
            if iz < H {
                store(iz);
            }
            if iz >= H - 2 * SAMPLES {
                store(iz + 2 * SAMPLES);
            }
        }
    }
}

pub(super) fn upload(q: &wgpu::Queue, texture: &wgpu::Texture, mesh: &Mesh) {
    let mut map = vec![0; 2 * H * W];
    // Cover small fragments between terrain vertices. Use the same
    // texels as plant roots, including the shared seam at z = 0.
    for &[x, z, rx, rz] in &mesh.stone_shade {
        ellipse(
            &mut map,
            Vec2::new(x, z),
            (0.23 + 2.6 * rx).min(0.58),
            Vec2::new(rx, rz) * 1.44 + Vec2::splat(0.065),
        );
    }
    let local = grass_root(0).xz();
    for cell in &mesh.cells {
        for i in cell.shore_start..cell.herbs.end {
            let (p, h) = root(&mesh.instances[i as usize], local);
            stamp(&mut map, p, h, 0.082 + 0.083 * h);
        }
        for i in cell.sedges.clone() {
            let plant = &mesh.instances[i as usize];
            let [x, _, z, h] = plant.base;
            stamp(
                &mut map,
                Vec2::new(x, z),
                h,
                0.105 + h * 0.18 * plant.variation[3],
            );
        }
    }
    q.write_texture(
        texture.as_image_copy(),
        &map,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(W as u32),
            rows_per_image: Some(H as u32),
        },
        texture.size(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_sides_of_the_seam_receive_the_same_contacts() {
        let mut map = vec![0; 2 * W * H];
        stamp(&mut map, Vec2::new(52., 0.), 0.86, 0.22);
        let seam = (H - SAMPLES) * W;
        assert!(map[seam + W / 2] > 175);
        assert_eq!(
            &map[seam - SAMPLES * W..H * W],
            &map[H * W..(H + 2 * SAMPLES) * W]
        );
        let before = map.clone();
        stamp(&mut map, Vec2::new(52., 0.), 0.36, 0.16);
        stamp(&mut map, Vec2::new(54., -3.), 0., 0.19);
        assert_eq!(map, before);
    }

    #[test]
    fn shingle_shade_respects_both_radii_and_overlapping_rows() {
        let mut map = vec![0; 2 * W * H];
        ellipse(&mut map, Vec2::new(52., 0.), 0.5, Vec2::new(0.4, 0.18));
        let seam = (H - SAMPLES) * W;
        assert!(map[seam + W / 2 + 3] > 0);
        assert_eq!(map[seam + 3 * W + W / 2], 0);
        assert_eq!(
            &map[seam - SAMPLES * W..H * W],
            &map[H * W..(H + 2 * SAMPLES) * W]
        );
    }

    #[test]
    fn planted_roots_follow_both_triangles_and_submerged_patches_cast_no_shade() {
        let local = grass_root(0).xz();
        let mut sides = [0; 2];
        for i in 0..128 {
            let mut plant = Instance {
                base: [52., RIVER_LEVEL + 0.42, 0., 0.89],
                variation: [0.5, -0.4, -5. - i as f32 / 128., 0.31],
            };
            let (p, h) = root(&plant, local);
            assert!((h - 0.89).abs() < 1e-5);
            let d = p - Vec2::new(52., 0.);
            assert!(d.abs().max_element() <= 0.125);
            sides[usize::from(d.element_sum() > 0.)] += 1;
            plant.base[1] =
                RIVER_LEVEL - d.dot(Vec2::new(0.5, -0.4)) - d.element_sum().max(0.) * 0.31;
            assert_eq!(root(&plant, local).1, 0.);
        }
        assert!(sides.iter().all(|&count| count > 20));
    }
}
