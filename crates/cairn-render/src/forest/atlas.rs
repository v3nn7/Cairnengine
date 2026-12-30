//! Deterministic cutouts and surface materials. See materials/README.md for sources.
use image::RgbaImage;
const LAYERS: u32 = BRAMBLE_START + 3;
const N: u32 = 512;
const LICHEN_SIDE: i32 = 32;

// Density plus its centred derivatives. Wrap the neighbours before
// differencing so that the normal also tiles across all six faces.
fn lichen_voxel(x: i32, y: i32, z: i32) -> [u8; 4] {
    let density = |i: i32, j: i32, k: i32| {
        let wrap = |n: i32| n.rem_euclid(LICHEN_SIDE);
        cairn_scene::forest::noise(wrap(i) + LICHEN_SIDE * wrap(k), wrap(j), 713)
    };
    let pack = |v: f32| (v * 255.).round() as u8;
    [
        pack(0.5 + 0.5 * (density(x + 1, y, z) - density(x - 1, y, z))),
        pack(0.5 + 0.5 * (density(x, y + 1, z) - density(x, y - 1, z))),
        pack(0.5 + 0.5 * (density(x, y, z + 1) - density(x, y, z - 1))),
        pack(density(x, y, z)),
    ]
}

pub(super) fn lichen(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let n = LICHEN_SIDE as u32;
    let mut bytes = Vec::with_capacity((n * n * n * 4) as usize);
    for z in 0..LICHEN_SIDE {
        for y in 0..LICHEN_SIDE {
            for x in 0..LICHEN_SIDE {
                bytes.extend(lichen_voxel(x, y, z));
            }
        }
    }
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Woodland lichen"),
                size: wgpu::Extent3d {
                    width: n,
                    height: n,
                    depth_or_array_layers: n,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &bytes,
        )
        .create_view(&Default::default())
}
const SURFACES: [(&[u8], &[u8]); 3] = [
    (
        include_bytes!("materials/forest_floor_nor_gl_1k.jpg"),
        include_bytes!("materials/forest_floor_arm_1k.jpg"),
    ),
    (
        include_bytes!("materials/leafy_grass_nor_gl_1k.jpg"),
        include_bytes!("materials/leafy_grass_arm_1k.jpg"),
    ),
    (
        include_bytes!("materials/bark_brown_02_nor_gl_1k.jpg"),
        include_bytes!("materials/bark_brown_02_arm_1k.jpg"),
    ),
];

// Keep data maps linear. The last two channels carry occlusion and
// roughness, so these mips must never use alpha-weighted colour reduction.
fn surface(normal: &[u8], arm: &[u8]) -> RgbaImage {
    let mut image = image::load_from_memory(normal).unwrap().to_rgba8();
    let arm = image::load_from_memory(arm).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (1024, 1024));
    assert_eq!(image.dimensions(), arm.dimensions());
    for (n, a) in image.pixels_mut().zip(arm.pixels()) {
        n[2] = a[0];
        n[3] = a[1];
    }
    image
}

// The birch scan covers half a circumference tile at 512 x 1024.
// Repeat it horizontally for continuous filtering across the seam.
// B stores sRGB lightness instead of occlusion on this layer only.
fn birch() -> RgbaImage {
    let decode = |bytes| image::load_from_memory(bytes).unwrap();
    let bark = decode(include_bytes!("materials/BirchBark01_1K_BaseColor.png")).to_luma8();
    let normal = decode(include_bytes!("materials/BirchBark01_1K_Normal.png")).to_rgb8();
    let rough = decode(include_bytes!("materials/BirchBark01_1K_Roughness.png")).to_luma8();
    assert_eq!(bark.dimensions(), (512, 1024));
    assert_eq!(normal.dimensions(), bark.dimensions());
    assert_eq!(rough.dimensions(), bark.dimensions());
    RgbaImage::from_fn(1024, 1024, |i, y| {
        let x = i % 512;
        let n = normal.get_pixel(x, y);
        // The source is DirectX. surface_normal expects OpenGL.
        image::Rgba([
            n[0],
            255 - n[1],
            bark.get_pixel(x, y)[0],
            rough.get_pixel(x, y)[0],
        ])
    })
}

fn reduce(data: &mut [u8], width: usize) {
    for y in 0..width / 2 {
        for x in 0..width / 2 {
            let i = (y * 2 * width + x * 2) * 4;
            let j = i + 4 * width;
            for c in 0..4 {
                let sum = u16::from(data[i + c])
                    + u16::from(data[i + 4 + c])
                    + u16::from(data[j + c])
                    + u16::from(data[j + 4 + c]);
                data[(y * (width / 2) + x) * 4 + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
}

pub(super) fn surfaces(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Woodland normal XY, occlusion and roughness"),
        size: wgpu::Extent3d {
            width: 1024,
            height: 1024,
            depth_or_array_layers: SURFACES.len() as u32 + 1,
        },
        mip_level_count: 11,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let layers = SURFACES
        .iter()
        .map(|(normal, arm)| surface(normal, arm))
        .chain(std::iter::once_with(birch));
    for (z, layer) in layers.enumerate() {
        let mut pixels = layer.into_raw();
        for mip in 0..11 {
            let n = 1024_u32 >> mip;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: z as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels[..(n * n * 4) as usize],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * n),
                    rows_per_image: Some(n),
                },
                wgpu::Extent3d {
                    width: n,
                    height: n,
                    depth_or_array_layers: 1,
                },
            );
            reduce(&mut pixels, n as usize);
        }
    }
    texture.create_view(&Default::default())
}

fn material(color: &[u8], mask: Option<&[u8]>) -> RgbaImage {
    let mut image = image::load_from_memory(color).unwrap().to_rgba8();
    if let Some(mask) = mask {
        let alpha = image::load_from_memory(mask).unwrap().to_luma8();
        assert_eq!(alpha.dimensions(), image.dimensions());
        for (c, a) in image.pixels_mut().zip(alpha.pixels()) {
            c[3] = a[0];
        }
    }
    image
}
// Only the four tuft islands from this scan are sampled. Repack them at
// their native resolution so tiny gaps survive the first mip levels.
// Each pair gives a source origin and a destination rectangle in texels.
const TUFTS: [([u32; 2], [u32; 4]); 4] = [
    ([202, 767], [16, 16, 301, 137]),
    ([598, 771], [16, 184, 232, 110]),
    ([246, 911], [16, 333, 260, 96]),
    ([593, 891], [287, 184, 201, 124]),
];

pub(super) fn tuft_uv(i: usize, side: f32, height: f32) -> [f32; 2] {
    let (_, [x, y, w, h]) = TUFTS[i % TUFTS.len()];
    let u = x as f32 + 0.5 * (1. + side) * w as f32;
    let v = y as f32 + (1. - height) * h as f32;
    [u / N as f32, v / N as f32]
}

fn sward() -> RgbaImage {
    let scan = material(
        include_bytes!("materials/grass_medium_01_diff_1k.jpg"),
        Some(include_bytes!("materials/grass_medium_01_alpha_1k.png")),
    );
    let mut packed = RgbaImage::new(N, N);
    for ([sx, sy], [x, y, w, h]) in TUFTS {
        for j in 0..h {
            for i in 0..w {
                let mut p = *scan.get_pixel(sx + i, sy + j);
                // Feather cut tips and side margins. Keep dense roots.
                let edge = i.min(w - 1 - i).min(j).min(9);
                p[3] = (u32::from(p[3]) * edge / 9) as u8;
                packed.put_pixel(x + i, y + j, p);
            }
        }
    }
    packed
}

// Store a monochrome pigment, tilt XY and coverage in a single sample.
// The shader reconstructs hue from maturity and light transmission.
fn bough_assets(i: usize) -> (&'static [u8], &'static [u8]) {
    match i {
        0 => (
            include_bytes!("materials/bough_0.png"),
            include_bytes!("materials/bough_0_normal.png"),
        ),
        1 => (
            include_bytes!("materials/bough_1.png"),
            include_bytes!("materials/bough_1_normal.png"),
        ),
        2 => (
            include_bytes!("materials/bough_2.png"),
            include_bytes!("materials/bough_2_normal.png"),
        ),
        3 => (
            include_bytes!("materials/bough_3.png"),
            include_bytes!("materials/bough_3_normal.png"),
        ),
        _ => unreachable!(),
    }
}
pub(super) fn bough(i: usize) -> RgbaImage {
    let (colour, normal) = bough_assets(i);
    let mut image = material(colour, None);
    let normals = material(normal, None);
    assert_eq!(image.dimensions(), normals.dimensions());
    for (p, n) in image.pixels_mut().zip(normals.pixels()) {
        // Use the coverage of the diffuse capture, even at the edge.
        let xy = if n[3] > 0 { [n[0], n[1]] } else { [188, 188] };
        p[0] = xy[0];
        p[2] = xy[1];
    }
    image
}

// Preserve native resolution on the fern's fine pinnae. Two halves
// of one long blade and a shorter blade share a single 512 px layer.
// Each half extends beyond its join for bilinear and mip filtering.
fn fern() -> RgbaImage {
    let src = material(
        include_bytes!("materials/fern_02_diff_1k.jpg"),
        Some(include_bytes!("materials/fern_02_alpha_1k.png")),
    );
    RgbaImage::from_fn(N, N, |x, y| {
        let (u, v) = match x {
            0..=167 => (x + 86, y + 506),
            168..=339 => (x - 86, y + 66),
            _ => (x + 161, y + 503),
        };
        *src.get_pixel(u, v)
    })
}

const BRAMBLE_START: u32 = 41;

// Four scanned blades in two sheets. Rectify the midrib from petiole to
// tip so the same linear UVs work on a curved blade and its distant quad.
// Keep only the contiguous part of each row containing the midrib. Some
// adjacent scan islands reach inside the rectangle near the stem.
fn bramble_cards() -> [Vec<u8>; 3] {
    let source = material(
        include_bytes!("materials/shrub_01_diff_1k.jpg"),
        Some(include_bytes!("materials/shrub_01_alpha_1k.png")),
    );
    let relief = material(include_bytes!("materials/shrub_01_nor_gl_1k.jpg"), None);
    assert_eq!(source.dimensions(), relief.dimensions());
    // Normal map data is linear, the atlas is sRGB.
    let encoded: [u8; 256] = std::array::from_fn(|i| {
        let c = i as f32 / 255.;
        let srgb = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (255. * srgb).round() as u8
    });
    let mut sheets = [RgbaImage::new(N, N), RgbaImage::new(N, N)];
    // The third layer stores two XY pairs, RG for the first sheet and
    // BA for the second. Its alpha is a linear channel in the sRGB atlas.
    let mut normals = RgbaImage::from_pixel(N, N, image::Rgba([188, 188, 188, 128]));
    // Tip, root, horizontal half-span. Retain the natural serrations.
    for (index, (tip, base, width)) in [
        ([584, 14], [595, 358], 147),
        ([344, 416], [366, 772], 162),
        ([880, 401], [840, 712], 141),
        ([135, 600], [151, 894], 144),
    ]
    .into_iter()
    .enumerate()
    {
        let dst = &mut sheets[index / 2];
        let offset = index as u32 % 2 * 256;
        for row in 0..400 {
            let t = row as f32 / 399.;
            let y = (tip[1] as f32 + (base[1] - tip[1]) as f32 * t).round() as u32;
            let curve = [-6., -9., -5., -4.][index] * 4. * t * (1. - t);
            let cx = (tip[0] as f32 + (base[0] - tip[0]) as f32 * t + curve).round() as u32;
            let opaque = |x| source.get_pixel(x, y)[3] >= 176;
            let Some(center) = (0..=14).flat_map(|d| [cx - d, cx + d]).find(|&x| opaque(x)) else {
                continue;
            };
            let (mut lo, mut hi) = (center, center);
            while lo > 0 && opaque(lo - 1) {
                lo -= 1;
            }
            while hi + 1 < source.width() && opaque(hi + 1) {
                hi += 1;
            }
            for col in 0..240 {
                let x = (cx as f32 + (col as f32 - 119.5) * width as f32 / 119.5).round() as u32;
                if !(lo..=hi).contains(&x) {
                    continue;
                }
                let color = source.get_pixel(x, y);
                let normal = relief.get_pixel(x, y);
                let (u, v) = (offset + 8 + col, 56 + row);
                dst.put_pixel(u, v, *color);
                let tilt = normals.get_pixel_mut(u, v);
                let k = index / 2 * 2;
                tilt[k] = encoded[normal[0] as usize];
                tilt[k + 1] = if k == 0 {
                    encoded[normal[1] as usize]
                } else {
                    normal[1]
                };
            }
        }
    }
    let [a, b] = sheets;
    [a.into_raw(), b.into_raw(), normals.into_raw()]
}

pub(super) fn layer(k: u32) -> Vec<u8> {
    let map = match k {
        18 => material(include_bytes!("materials/shoot_0.png"), None),
        19 => material(include_bytes!("materials/shoot_1.png"), None),
        20 => material(include_bytes!("materials/shoot_2.png"), None),
        21 => material(include_bytes!("materials/shoot_3.png"), None),
        0 => bough(0),
        7 => bough(1),
        22 => bough(2),
        23 => bough(3),
        24 => material(include_bytes!("materials/swath_0.png"), None),
        25 => material(include_bytes!("materials/swath_1.png"), None),
        26 => material(include_bytes!("materials/tussocks_top.png"), None),
        27 => material(include_bytes!("materials/shoot_4.png"), None),
        28 => material(include_bytes!("materials/shoot_5.png"), None),
        29 => material(include_bytes!("materials/panicles_0.png"), None),
        30 => material(include_bytes!("materials/panicles_1.png"), None),
        31 => material(include_bytes!("materials/meadow_layer_0.png"), None),
        32 => material(include_bytes!("materials/meadow_layer_1.png"), None),
        33 => material(include_bytes!("materials/meadow_layer_2.png"), None),
        34 => material(include_bytes!("materials/meadow_layer_3.png"), None),
        35 => material(include_bytes!("materials/bank_rushes.png"), None),
        2 => material(include_bytes!("materials/grass_ground_diff_1k.jpg"), None),
        14 => material(include_bytes!("materials/meadow_grass.png"), None),
        17 => sward(),
        10 => material(include_bytes!("materials/wildflowers.png"), None),
        11 => material(
            include_bytes!("materials/shrub_01_diff_1k.jpg"),
            Some(include_bytes!("materials/shrub_01_alpha_1k.png")),
        ),
        12 => material(include_bytes!("materials/stand_0.png"), None),
        13 => material(include_bytes!("materials/stand_1.png"), None),
        15 => material(include_bytes!("materials/stand_2.png"), None),
        16 => material(include_bytes!("materials/stand_3.png"), None),
        36 => material(include_bytes!("materials/stand_4.png"), None),
        37 => material(include_bytes!("materials/stand_5.png"), None),
        38 => material(include_bytes!("materials/stand_6.png"), None),
        39 => material(include_bytes!("materials/stand_7.png"), None),
        40 => material(include_bytes!("materials/stand_8.png"), None),
        1 => material(include_bytes!("materials/hills_canopy.png"), None),
        8 => material(include_bytes!("materials/hills_axes.png"), None),
        9 => material(include_bytes!("materials/hills_diagonals.png"), None),
        3 => fern(),
        4 => material(include_bytes!("materials/bark_brown_02_diff_1k.jpg"), None),
        5 => material(include_bytes!("materials/forest_floor_diff_1k.jpg"), None),
        6 => material(include_bytes!("materials/leafy_grass_diff_1k.jpg"), None),
        _ => unreachable!(),
    };
    if map.dimensions() == (N, N) {
        map.into_raw()
    } else {
        image::imageops::resize(&map, N, N, image::imageops::FilterType::Triangle).into_raw()
    }
}
pub(super) fn create(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Alder woodland cards"),
        size: wgpu::Extent3d {
            width: N,
            height: N,
            depth_or_array_layers: LAYERS,
        },
        mip_level_count: 8,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // The Standard view transform stored bough tilt in sRGB. Average
    // opposing folds in linear space so a flat mip still decodes to 0.5.
    let linear: [u32; 256] = std::array::from_fn(|i| {
        let c = i as f32 / 255.;
        let value = if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        };
        (value * 4095.).round() as u32
    });
    let encoded: [u8; 4096] = std::array::from_fn(|i| {
        let c = i as f32 / 4095.;
        let value = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1. / 2.4) - 0.055
        };
        (value * 255.).round() as u8
    });
    let mut blades = bramble_cards().into_iter();
    for k in 0..LAYERS {
        // In the distant canopy maps A holds elevation or a fourth
        // direction. It must not act as a coverage weight for RGB.
        let premultiply = matches!(k, 18..=21 | 24 | 25 | 27 | 28 | 41 | 42);
        let independent = premultiply || matches!(k, 1 | 8 | 9 | 43);
        let normal_map =
            independent || matches!(k, 0 | 3 | 7 | 12 | 13 | 15 | 16 | 20..=26 | 28..=40);
        let mut pixels = if k >= BRAMBLE_START {
            blades.next().unwrap()
        } else {
            layer(k)
        };
        if premultiply {
            // Carry coverage through both mip generation and hardware filtering.
            // Decode once in the fragment after the coverage test.
            for px in pixels.as_chunks_mut::<4>().0 {
                let alpha = u32::from(px[3]);
                for c in &mut px[..3] {
                    *c = encoded[((linear[*c as usize] * alpha + 127) / 255) as usize];
                }
            }
        }
        let mut n = N;
        for mip in 0..8 {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: k },
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * n),
                    rows_per_image: Some(n),
                },
                wgpu::Extent3d {
                    width: n,
                    height: n,
                    depth_or_array_layers: 1,
                },
            );
            // Alpha-weighted reduction avoids black fringes across cutouts.
            let mut small = Vec::with_capacity((n * n) as usize);
            for y in 0..n / 2 {
                for x in 0..n / 2 {
                    let mut sum = [0u32; 4];
                    for o in [0, 1, n, n + 1] {
                        let i = ((2 * y * n + 2 * x + o) * 4) as usize;
                        let a = pixels[i + 3] as u32;
                        for c in 0..3 {
                            let value = pixels[i + c] as usize;
                            let weight = if independent { 1 } else { a };
                            sum[c] += weight
                                * if normal_map {
                                    linear[value]
                                } else {
                                    value as u32
                                };
                        }
                        sum[3] += a;
                    }
                    let weight = if independent { 4 } else { sum[3].max(1) };
                    for &channel in &sum[..3] {
                        let value = (channel + if normal_map { weight / 2 } else { 0 }) / weight;
                        small.push(if normal_map {
                            encoded[value as usize]
                        } else {
                            value as u8
                        });
                    }
                    small.push(((sum[3] + 2) / 4) as u8);
                }
            }
            pixels = small;
            n /= 2;
        }
    }
    texture.create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fern_join_has_pixel_identical_filter_margins() {
        let map = fern();
        let mut covered = 0;
        for x in 3..=161 {
            for y in 20..52 {
                let p = map.get_pixel(x, y);
                assert_eq!(p, map.get_pixel(x + 172, y + 440));
                covered += usize::from(p[3] > 127);
            }
        }
        assert!((200..4800).contains(&covered));
    }

    #[test]
    fn lichen_derivatives_use_opposite_faces_at_seams() {
        let last = LICHEN_SIDE - 1;
        for i in 0..LICHEN_SIDE {
            let a = lichen_voxel(0, last, i);
            assert_eq!(a, lichen_voxel(LICHEN_SIDE, -1, i + LICHEN_SIDE));
            let dx =
                i16::from(lichen_voxel(1, last, i)[3]) - i16::from(lichen_voxel(last, last, i)[3]);
            let dy =
                i16::from(lichen_voxel(0, 0, i)[3]) - i16::from(lichen_voxel(0, last - 1, i)[3]);
            for (packed, slope) in [(a[0], dx), (a[1], dy)] {
                assert!((2 * i16::from(packed) - 255 - slope).abs() <= 2);
            }
        }
    }

    #[test]
    fn birch_preserves_the_uv_seam_at_each_visible_mip() {
        let mut pixels = birch().into_raw();
        let mut n = 1024;
        while n > 1 {
            for row in pixels[..n * n * 4].chunks_exact(n * 4) {
                assert_eq!(&row[..2 * n], &row[2 * n..]);
            }
            reduce(&mut pixels, n);
            n /= 2;
        }
    }

    #[test]
    fn tuft_uvs_cover_distinct_silhouettes_with_clear_margins() {
        let packed = sward();
        for (i, (_, [x, y, w, h])) in TUFTS.into_iter().enumerate() {
            let corner = |side, height| tuft_uv(i, side, height).map(|v| (v * N as f32) as u32);
            assert_eq!(corner(-1., 1.), [x, y]);
            assert_eq!(corner(1., 0.), [x + w, y + h]);
            let mut opaque = 0;
            for j in y - 8..y + h + 8 {
                for k in x - 8..x + w + 8 {
                    let a = packed.get_pixel(k, j)[3];
                    if j <= y || j >= y + h || k <= x || k >= x + w - 1 {
                        assert_eq!(a, 0);
                    }
                    opaque += u32::from(a > 128);
                }
            }
            assert!((w * h / 10..w * h * 8 / 10).contains(&opaque));
        }
    }

    #[test]
    fn panicle_layers_have_roots_and_clear_margins_on_both_sides() {
        for k in [29, 30] {
            let pixels = layer(k);
            let mut roots = [0; 2];
            let mut active = [0; 2];
            for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                if p[3] == 0 {
                    continue;
                }
                let x = i % 256;
                let y = i / 512;
                assert!(
                    (3..253).contains(&x) && (4..507).contains(&y),
                    "{k} {x} {y}"
                );
                let lane = i / 256 % 2;
                if p[3] > 127 {
                    active[lane] += 1;
                    if y > 480 && (104..152).contains(&x) {
                        roots[lane] += 1;
                    }
                }
            }
            assert!(roots.iter().all(|&count| count > 50), "{roots:?}");
            assert!(
                active.iter().all(|&count| (4000..45000).contains(&count)),
                "{active:?}"
            );
        }
    }

    #[test]
    fn four_bank_silhouettes_have_grounded_roots_and_clear_margins() {
        let data = layer(35);
        let mut cover = [0; 4];
        let mut roots = [0; 4];
        for (i, p) in data.as_chunks::<4>().0.iter().enumerate() {
            if p[3] < 128 {
                continue;
            }
            let col = i % 512;
            let row = i / 512;
            let lane = col / 256 + 2 * (row / 256);
            let x = col % 256;
            let y = row % 256;
            assert!((4..252).contains(&x) && (4..252).contains(&y));
            cover[lane] += 1;
            if y >= 232 && (85..171).contains(&x) {
                roots[lane] += 1;
            }
        }
        assert!(
            cover.iter().all(|n| (4500..32_000).contains(n)),
            "{cover:?}"
        );
        assert!(roots.iter().all(|&n| n > 30), "{roots:?}");
    }

    #[test]
    fn meadow_slices_spread_above_the_roots_and_preserve_blade_tilt() {
        let mut alpha = Vec::new();
        for k in 31..=34 {
            let pixels = layer(k);
            let coverage: usize = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[3] as usize)
                .sum();
            assert!(
                (512 * 512 * 20..512 * 512 * 190).contains(&coverage),
                "layer {k} alpha {coverage}"
            );
            alpha.push(coverage);
            for axis in [0, 2] {
                let tilt = |f: fn(u8) -> bool| {
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[3] > 127 && f(p[axis]))
                        .count()
                };
                assert!(
                    tilt(|v| v < 150) > 500 && tilt(|v| v > 212) > 500,
                    "layer {k} axis {axis}"
                );
            }
        }
        // Blades start in bunches, spread out and finally taper.
        assert!(alpha[0] < alpha[1] && alpha[1] > alpha[2] && alpha[2] > alpha[3]);
    }

    #[test]
    fn grass_strips_have_separate_masks_and_a_fully_covered_overhead_field() {
        for layer_id in [24, 25] {
            let image = layer(layer_id);
            for strip in image.as_chunks::<{ 512 * 256 * 4 }>().0 {
                let solid = strip
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] > 127)
                    .count();
                assert!((22000..37000).contains(&solid), "{layer_id}: {solid}");
                for axis in [0, 2] {
                    let opaque = strip.as_chunks::<4>().0.iter().filter(|p| p[3] > 220);
                    assert!(opaque.clone().filter(|p| p[axis] < 170).count() > 2000);
                    assert!(opaque.filter(|p| p[axis] > 200).count() > 2000);
                }
                for row in [0, 1, 254, 255] {
                    assert!(
                        strip[row * 2048..(row + 1) * 2048]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .all(|p| p[3] == 0)
                    );
                }
            }
        }
        let top = layer(26);
        assert!(top.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        for axis in [0, 2] {
            let tilt =
                |f: fn(u8) -> bool| top.as_chunks::<4>().0.iter().filter(|p| f(p[axis])).count();
            assert!(tilt(|v| v < 150) > 12000 && tilt(|v| v > 212) > 12000);
        }
    }

    #[test]
    fn bramble_blades_keep_clear_gutters_and_independent_normals() {
        let [a, b, normals] = bramble_cards();
        let mut masks = Vec::new();
        for (pair, sheet) in [a, b].iter().enumerate() {
            for half in [0, 256] {
                let mut mask = Vec::new();
                let mut tilted = [0; 2];
                for row in 0..512 {
                    let mut runs = 0;
                    let mut inside = false;
                    for col in 0..256 {
                        let j = 4 * (row * 512 + half + col);
                        let covered = sheet[j + 3] > 127;
                        if covered {
                            assert!((8..248).contains(&col) && (56..456).contains(&row));
                            runs += usize::from(!inside);
                            for (axis, count) in tilted.iter_mut().enumerate() {
                                let channel = 2 * pair + axis;
                                let neutral = if channel == 3 { 128 } else { 188 };
                                *count += usize::from(normals[j + channel].abs_diff(neutral) > 9);
                            }
                        }
                        if row == 455 && col == 128 {
                            assert!(covered, "detached petiole");
                        }
                        mask.push(covered);
                        inside = covered;
                    }
                    assert!(runs <= 1, "scan contamination in row {row}");
                }
                let area = mask.iter().filter(|&&b| b).count();
                assert!((30000..78000).contains(&area), "{area}");
                assert!(tilted.iter().all(|&n| n > area / 8), "{tilted:?}");
                assert!(!masks.contains(&mask));
                masks.push(mask);
            }
        }
    }

    #[test]
    fn shoot_variants_keep_their_joins_and_store_unlit_blades() {
        let mut masks = Vec::new();
        for k in [18, 19, 20, 21, 27, 28] {
            let shoot = layer(k);
            let attached = |y: usize| (254..=257).any(|x| shoot[4 * (y * 512 + x) + 3] > 128);
            assert!(attached(504), "missing stem on {k}");
            if k <= 20 {
                assert!(attached(320), "missing lateral joint on {k}");
            }
            let mut wood = 0;
            let mut blades = 0;
            let mut directions = [0; 4];
            for p in shoot.as_chunks::<4>().0.iter().filter(|p| p[3] > 200) {
                if p[1] < 50 {
                    wood += 1;
                }
                if p[1] >= 80 {
                    blades += 1;
                    for (i, c) in [p[0], p[2]].into_iter().enumerate() {
                        directions[2 * i] += usize::from(c < 171);
                        directions[2 * i + 1] += usize::from(c > 201);
                    }
                }
            }
            assert!(
                wood > 500 && blades > 20000,
                "{k}: wood={wood} blades={blades}"
            );
            assert!(directions.iter().all(|n| *n > 500), "{k}: {directions:?}");
            let mask: Vec<_> = shoot
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| p[3] > 127)
                .collect();
            for old in &masks {
                assert!(mask.iter().zip(old).filter(|(a, b)| a != b).count() > 15000);
            }
            masks.push(mask);
        }
    }

    #[test]
    fn bough_normals_align_with_each_leaf_mask() {
        for (i, colour) in [0, 7, 22, 23].into_iter().enumerate() {
            let leaf = layer(colour);
            let normal = material(bough_assets(i).1, None).into_raw();
            assert_eq!(leaf.len(), normal.len());
            let mut opaque = 0;
            let mut mismatch = 0;
            let mut tilted = [0; 2];
            for (p, n) in leaf
                .as_chunks::<4>()
                .0
                .iter()
                .zip(normal.as_chunks::<4>().0)
            {
                if p[3] > 192 {
                    opaque += 1;
                    mismatch += usize::from(n[3] < 128);
                    // Linear 0.5 maps to ~188 in an sRGB byte.
                    tilted[0] += usize::from(p[0] < 150);
                    tilted[1] += usize::from(p[0] > 212);
                }
            }
            assert!(
                (45000..135000).contains(&opaque),
                "layer {colour}: {opaque}"
            );
            assert!(mismatch < opaque / 100, "layer {colour}: {mismatch}");
            assert!(tilted.iter().all(|&count| count > opaque / 20));
        }
    }

    #[test]
    fn normal_ao_roughness_mips_average_each_channel_independently() {
        let mut pixels = [0u8; 64];
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = i as u8;
            p.copy_from_slice(&[
                2 * i,
                255 - 2 * i,
                60,
                if i.is_multiple_of(2) { 0 } else { 240 },
            ]);
        }
        reduce(&mut pixels, 4);
        assert_eq!(
            &pixels[..16],
            &[
                5, 250, 60, 120, 9, 246, 60, 120, 21, 234, 60, 120, 25, 230, 60, 120
            ]
        );
        reduce(&mut pixels, 2);
        assert_eq!(&pixels[..4], &[15, 240, 60, 120]);
    }

    #[test]
    fn surface_layers_have_non_constant_linear_channels() {
        for (normal, arm) in SURFACES {
            let pixels = surface(normal, arm);
            let mut min = [255u8; 4];
            let mut max = [0u8; 4];
            for p in pixels.pixels().step_by(103) {
                for i in 0..4 {
                    min[i] = min[i].min(p[i]);
                    max[i] = max[i].max(p[i]);
                }
            }
            for i in 0..4 {
                assert!(max[i] - min[i] > 12, "channel {i}, {min:?}, {max:?}");
            }
        }
    }
}
