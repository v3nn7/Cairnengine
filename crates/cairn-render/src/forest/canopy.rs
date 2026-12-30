//! A one-metre column map for soft shadows past the last sun cascade.
//! The CPU builds it from the actual instances once per field. Changing the
//! sun direction only moves the shader's taps, never the underlying texture.
use super::{
    Mesh,
    geometry::{ASPEN, BROAD, SILVER},
};
use cairn_scene::forest::HALF_SIZE;

const SIDE: u32 = 2 * HALF_SIZE as u32;
const ROOT_SIDE: u32 = SIDE * 2;

// Two independent channels let the receiver lose the shorter thickets
// before the mature shrubs without leaving an imprint on open ground.
pub(super) fn root_texture(d: &wgpu::Device) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some("Woodland root shade"),
        size: wgpu::Extent3d {
            width: ROOT_SIDE,
            height: ROOT_SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn root_stamp(map: &mut [[u8; 2]], [x, _, z, h]: [f32; 4], width: f32, channel: usize) {
    let radius = (0.32 + 0.39 * h * width).max(0.72);
    let bounds = |v: f32| {
        (((v - radius) * 2.).floor() as i32).max(-2 * HALF_SIZE)
            ..(((v + radius) * 2.).ceil() as i32).min(2 * HALF_SIZE)
    };
    for iz in bounds(z) {
        for ix in bounds(x) {
            let d2 = ((ix as f32 * 0.5 + 0.25 - x).powi(2) + (iz as f32 * 0.5 + 0.25 - z).powi(2))
                / radius.powi(2);
            let weight = (1. - d2).max(0.);
            let shade = (255. * weight.powi(3) * (0.46 + 0.54 * h).min(1.)).round() as u8;
            let index = (iz + 2 * HALF_SIZE) * ROOT_SIDE as i32 + ix + 2 * HALF_SIZE;
            let texel = &mut map[index as usize][channel];
            *texel = (*texel).max(shade);
        }
    }
}

pub(super) fn texture(d: &wgpu::Device) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some("Distant crown columns"),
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

pub(super) fn upload(q: &wgpu::Queue, texture: &wgpu::Texture, roots: &wgpu::Texture, mesh: &Mesh) {
    let mut pixels = vec![[0u8; 4]; (SIDE * SIDE) as usize];
    let mut contacts = vec![[0u8; 2]; (ROOT_SIDE * ROOT_SIDE) as usize];
    for cell in &mesh.cells {
        for i in cell.trees.clone() {
            let tree = &mesh.instances[i as usize];
            // Project the centre of the grown crown, including its
            // sideways reach into a gap, rather than the planted foot.
            let mut center = tree.base;
            let shift = tree.opening() * (0.093 * center[3]);
            center[0] += shift.x;
            center[2] += shift.y;
            // The column map and far silhouette approximate the two
            // unequal crown axes by their mean (see crown_shape in WGSL).
            let seed = tree.variation[2].fract();
            let breadth = 1. - 0.27 * ((seed * 29.31).fract() - 0.5).abs();
            stamp(
                &mut pixels,
                center,
                tree.variation[3] * tree.spread() * breadth,
                tree.family(),
            );
        }
        // Ferns share the same 44 m range and fade interval as thickets.
        for i in cell.ferns.clone() {
            let fern = &mesh.instances[i as usize];
            root_stamp(&mut contacts, fern.base, fern.variation[3] * 0.89, 1);
        }
        for i in cell.brambles.clone() {
            root_stamp(&mut contacts, mesh.instances[i as usize].base, 1.35, 1);
        }
        for (channel, range) in [&cell.shrubs, &cell.thickets].into_iter().enumerate() {
            for i in range.clone() {
                let plant = &mesh.instances[i as usize];
                root_stamp(&mut contacts, plant.base, plant.variation[3], channel);
            }
        }
    }
    q.write_texture(
        roots.as_image_copy(),
        bytemuck::cast_slice(&contacts),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(ROOT_SIDE * 2),
            rows_per_image: None,
        },
        roots.size(),
    );
    q.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&pixels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
}

fn stamp(map: &mut [[u8; 4]], [x, y, z, h]: [f32; 4], width: f32, family: usize) {
    let (breadth, center, half_height) = match family {
        ASPEN => (0.172, 0.563, 0.415),
        SILVER => (0.235, 0.635, 0.34),
        BROAD => (0.305, 0.685, 0.29),
        _ => unreachable!(),
    };
    let radius = h * width * breadth;
    let middle = y + h * center;
    let span = h * half_height;
    let bounds = |v: f32| {
        ((v - radius).floor() as i32).max(-HALF_SIZE)..((v + radius).ceil() as i32).min(HALF_SIZE)
    };
    for iz in bounds(z) {
        for ix in bounds(x) {
            let d2 =
                ((ix as f32 + 0.5 - x).powi(2) + (iz as f32 + 0.5 - z).powi(2)) / (radius * radius);
            if d2 >= 1. {
                continue;
            }
            let half = span * (1. - d2).sqrt();
            let top = middle + half;
            let col = &mut map[((iz + HALF_SIZE) * SIDE as i32 + ix + HALF_SIZE) as usize];
            // Keep the uppermost crown where stands overlap. Encode its top
            // in [-96,224] metres and thickness in [0,16]. Alpha indicates
            // occupancy for bilinear reconstruction across an empty texel.
            let encoded = ((top + 96.) * (255. / 320.)).round() as u8;
            let thickness = (2. * half * (255. / 16.)).round() as u8;
            if (encoded, thickness) > (col[0], col[1]) {
                *col = [encoded, thickness, ((1. - d2) * 255.).round() as u8, 255];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_shade_keeps_overlaps_in_separate_channels_and_clamps_at_edges() {
        let mut pixels = vec![[0u8; 2]; (ROOT_SIDE * ROOT_SIDE) as usize];
        let last = pixels.len() - 1;
        root_stamp(&mut pixels, [383.75, 0., 383.75, 2.], 1.76, 0);
        assert_eq!(pixels[last], [255, 0]);
        assert!(pixels[last - 1][0] > pixels[last - 2][0]);
        root_stamp(&mut pixels, [383.75, 0., 383.75, 0.6], 1., 1);
        assert_eq!(pixels[last][0], 255);
        assert!(pixels[last][1] > pixels[last - 1][1]);
        assert_eq!(pixels[last - ROOT_SIDE as usize + 1], [0; 2]);
        assert_eq!(pixels[0], [0; 2]);
    }
    #[test]
    fn canopy_columns_keep_highest_layer_and_do_not_wrap_at_edges() {
        let mut pixels = vec![[0u8; 4]; (SIDE * SIDE) as usize];
        let last = pixels.len() - 1;
        stamp(&mut pixels, [383.5, -18., 383.5, 12.], 1., BROAD);
        let top = pixels[last];
        assert_eq!(top[3], 255);
        assert!(((top[0] as f32 * 320. / 255. - 96.) - (-18. + 12. * 0.975)).abs() < 0.65);
        assert!(top[1] > 100);
        assert_eq!(pixels[last - SIDE as usize + 1], [0; 4]);
        assert_eq!(pixels[0], [0; 4]);
        stamp(&mut pixels, [383.5, -24., 383.5, 11.], 1., SILVER);
        assert_eq!(pixels[last], top);
        stamp(&mut pixels, [383.5, 38., 383.5, 13.], 1., ASPEN);
        assert!(pixels[last][0] > top[0]);
    }
}
