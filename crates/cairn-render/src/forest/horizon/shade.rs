//! Nearest planted tree on the visual hills. Each texel identifies a
//! trunk in world space. Only the search is discrete: receivers evaluate
//! contact and sun projection at the actual fragment, even under zoom.
use super::{RING, ROWS, Sample};
use glam::{Vec2, vec2};

const SIDE: u32 = 1280;
const REACH: f32 = 12.;

pub(in crate::forest) fn texture(d: &wgpu::Device) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some("Hillside tree positions and dimensions"),
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn project(p: Vec2) -> Vec2 {
    (0.5 + 0.69 * p / (1000. + p.abs())) * SIDE as f32
}

struct Sites {
    map: Vec<[u8; 4]>,
    nearest: Vec<f32>,
    // Unwarp each texel once for the exact distance comparison.
    axis: Vec<f32>,
}

impl Sites {
    fn new() -> Self {
        Self {
            map: vec![[0; 4]; (SIDE * SIDE) as usize],
            nearest: vec![REACH * REACH; (SIDE * SIDE) as usize],
            axis: (0..SIDE)
                .map(|i| {
                    let t = ((i as f32 + 0.5) / SIDE as f32 - 0.5) / 0.69;
                    t * 1000. / (1. - t.abs())
                })
                .collect(),
        }
    }

    fn plant(&mut self, p: Vec2, height: f32, radius: f32, seed: f32) {
        // Absolute coordinates wrap every 32 m. At most 12 m from the
        // lookup point, only one of these copies can own the sample.
        // Match the horizontal rounding of Packed, then use 1/8 m here.
        let root = (p * 12.).round() / 12.;
        let [x, z] = (root * 8.).round().as_ivec2().to_array();
        // The remaining two channels store six bits per dimension.
        // Two high bits from each select one of nine captured crowns.
        let variant = ((seed * 255.).round() * (9. / 255.)).min(8.) as u8;
        let data = [
            x as u8,
            z as u8,
            (height * 3.5).round() as u8 | ((variant & 3) << 6),
            (radius * 5.).round() as u8 | ((variant >> 2) << 6),
        ];
        let reach = Vec2::splat(REACH);
        let lo = project(root - reach).floor().max(Vec2::ZERO).as_uvec2();
        let hi = project(root + reach)
            .ceil()
            .min(Vec2::splat(SIDE as f32))
            .as_uvec2();
        for y in lo.y..hi.y {
            let dz = self.axis[y as usize] - root.y;
            for x in lo.x..hi.x {
                let dx = self.axis[x as usize] - root.x;
                let id = (y * SIDE + x) as usize;
                let d2 = dx * dx + dz * dz;
                if d2 < self.nearest[id] {
                    self.nearest[id] = d2;
                    self.map[id] = data;
                }
            }
        }
    }
}

pub(super) fn upload(q: &wgpu::Queue, texture: &wgpu::Texture, vertices: &[Sample]) {
    let mut sites = Sites::new();
    let (trees, remainder) = vertices[(ROWS + 1) * RING..].as_chunks::<4>();
    debug_assert!(remainder.is_empty());
    for tree in trees {
        let [x, bottom, z] = tree[0].p;
        let span = tree[1].p[1] - bottom;
        sites.plant(
            vec2(x, z),
            span * (1. - super::ROOT_UV),
            tree[2].hue,
            tree[0].normal[1],
        );
    }
    q.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&sites.map),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(s: &Sites, p: Vec2) -> [u8; 4] {
        let c = project(p).as_uvec2();
        s.map[(c.y * SIDE + c.x) as usize]
    }
    #[test]
    fn planted_shade_tracks_roots_and_never_wraps_at_the_edge() {
        let mut s = Sites::new();
        for p in [
            vec2(-413., 136.),
            vec2(0., -2580.),
            vec2(2580., 0.),
            vec2(576., -640.),
        ] {
            s.plant(p, 13., 4., 1.);
            let [x, z, height, radius] = sample(&s, p);
            assert_eq!((height, radius), (46, 20 | 128));
            for delta in [-11., 0., 11.] {
                let q = p + Vec2::splat(delta);
                let wrapped = vec2(x as f32, z as f32) / 8.;
                assert_eq!(wrapped - ((wrapped - q) / 32.).round() * 32., p);
            }
        }
        let edge = (0..SIDE).map(|i| (i * SIDE) as usize);
        assert!(
            edge.into_iter()
                .all(|i| s.map[i][2] == 0 && s.map[i + SIDE as usize - 1][2] == 0)
        );
        assert_eq!(sample(&s, Vec2::ZERO), [0; 4]);
    }

    #[test]
    fn shadow_sites_preserve_all_nine_camera_layers_and_both_dimensions() {
        let mut s = Sites::new();
        let mut seen = [false; 9];
        for i in 0..=255 {
            let seed = i as f32 / 255.;
            let p = vec2(475. + 25. * (i % 16) as f32, 25. * (i / 16) as f32);
            let h = 6. + seed * 10.5;
            let radius = 2. + seed * 10.;
            s.plant(p, h, radius, seed);
            let [_, _, a, b] = sample(&s, p);
            let layer = ((a >> 6) + 4 * (b >> 6)) as usize;
            assert_eq!(layer, ((seed * 9.) as usize).min(8));
            assert!((f32::from(a & 63) / 3.5 - h).abs() <= 0.143);
            assert!((f32::from(b & 63) / 5. - radius).abs() <= 0.101);
            seen[layer] = true;
        }
        assert!(seen.into_iter().all(|v| v));
    }

    #[test]
    fn clearing_selects_nearest_root_independently_of_tree_order() {
        let mut s = Sites::new();
        let a = vec2(510., -2.);
        let b = vec2(519., -2.);
        s.plant(a, 10., 3.5, 0.);
        s.plant(b, 16., 6., 0.);
        s.plant(a, 10., 3.5, 0.);
        assert_eq!(sample(&s, a + Vec2::X * 2.)[2], 35);
        assert_eq!(sample(&s, b - Vec2::X * 2.)[2], 56);
    }
}
