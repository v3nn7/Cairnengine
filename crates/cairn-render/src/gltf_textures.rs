//! Texture bindings for the opaque scene pass. Missing maps use identity factors.
use crate::gltf_import::{ImportedMesh, MeshPart, TextureSampler};
use cairn_blood::SrgbTables;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use wgpu::util::DeviceExt;

pub(crate) struct Materials {
    pub layout: wgpu::BindGroupLayout,
    pub(crate) dummy: wgpu::TextureView,
    pub plain: wgpu::BindGroup,
}

// glTF defaults to repeat and allows the renderer to choose filtering when omitted.
pub(crate) fn mip_filter(min_filter: Option<u32>) -> Option<wgpu::MipmapFilterMode> {
    match min_filter {
        Some(9728 | 9729) => None,
        Some(9984 | 9985) => Some(wgpu::MipmapFilterMode::Nearest),
        _ => Some(wgpu::MipmapFilterMode::Linear),
    }
}

pub(crate) fn sampler(device: &wgpu::Device, settings: TextureSampler) -> wgpu::Sampler {
    let address = |mode| match mode {
        Some(33071) => wgpu::AddressMode::ClampToEdge,
        Some(33648) => wgpu::AddressMode::MirrorRepeat,
        _ => wgpu::AddressMode::Repeat,
    };
    let filter = |mode| match mode {
        Some(9728 | 9984 | 9986) => wgpu::FilterMode::Nearest,
        _ => wgpu::FilterMode::Linear,
    };
    let mip = mip_filter(settings.min_filter);
    let (min_filter, mag_filter) = (filter(settings.min_filter), filter(settings.mag_filter));
    // Streets and walls seen at a shallow angle blur without this. wgpu accepts it only
    // for fully linear filtering and ignores it where the GPU has none.
    let linear = min_filter == wgpu::FilterMode::Linear
        && mag_filter == wgpu::FilterMode::Linear
        && mip == Some(wgpu::MipmapFilterMode::Linear);
    device.create_sampler(&wgpu::SamplerDescriptor {
        anisotropy_clamp: if linear { 8 } else { 1 },
        address_mode_u: address(settings.wrap_s),
        address_mode_v: address(settings.wrap_t),
        min_filter,
        mag_filter,
        mipmap_filter: mip.unwrap_or(wgpu::MipmapFilterMode::Nearest),
        lod_max_clamp: if mip.is_some() { 32.0 } else { 0.0 },
        ..Default::default()
    })
}

fn texture(
    width: u32,
    height: u32,
    srgb: bool,
    mip_level_count: u32,
) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("glTF material map"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    }
}

fn srgb_to_linear(byte: u8) -> f32 {
    let v = byte as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let v = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

pub(crate) fn downsample(source: &image::RgbaImage, srgb: bool) -> image::RgbaImage {
    downsample_blood(source, srgb).unwrap_or_else(|| downsample_rust(source, srgb))
}

/// Even-sided images through the optional Blood kernel; same bytes as the Rust path.
fn downsample_blood(source: &image::RgbaImage, srgb: bool) -> Option<image::RgbaImage> {
    static TABLES: OnceLock<SrgbTables> = OnceLock::new();
    let kernels = cairn_blood::kernels()?;
    let (width, height) = source.dimensions();
    let tables =
        srgb.then(|| TABLES.get_or_init(|| SrgbTables::new(srgb_to_linear, linear_to_srgb)));
    let texels = kernels.halve_rgba8(source.as_raw(), [width, height], tables)?;
    image::RgbaImage::from_raw(width / 2, height / 2, texels)
}

fn downsample_rust(source: &image::RgbaImage, srgb: bool) -> image::RgbaImage {
    let width = (source.width() / 2).max(1);
    let height = (source.height() / 2).max(1);
    let scale_x = source.width() as f32 / width as f32;
    let scale_y = source.height() as f32 / height as f32;
    let decode: [f32; 256] = std::array::from_fn(|byte| {
        if srgb {
            srgb_to_linear(byte as u8)
        } else {
            byte as f32
        }
    });
    let encode = |value: f32| -> u8 {
        if srgb {
            linear_to_srgb(value)
        } else {
            value.round() as u8
        }
    };
    image::RgbaImage::from_fn(width, height, |x, y| {
        // Weight partial texels so odd dimensions keep the edges at every level.
        let (left, top) = (x as f32 * scale_x, y as f32 * scale_y);
        let right = ((x + 1) as f32 * scale_x).min(source.width() as f32);
        let bottom = ((y + 1) as f32 * scale_y).min(source.height() as f32);
        let mut sum = [0.0; 4];
        for sy in top.floor() as u32..bottom.ceil() as u32 {
            let weight_y = bottom.min((sy + 1) as f32) - top.max(sy as f32);
            for sx in left.floor() as u32..right.ceil() as u32 {
                let weight = weight_y * (right.min((sx + 1) as f32) - left.max(sx as f32));
                let [r, g, b, a] = source.get_pixel(sx, sy).0;
                for (i, v) in [r, g, b].into_iter().enumerate() {
                    sum[i] += weight * decode[v as usize];
                }
                sum[3] += weight * a as f32;
            }
        }
        let area = (bottom - top) * (right - left);
        image::Rgba([
            encode(sum[0] / area),
            encode(sum[1] / area),
            encode(sum[2] / area),
            (sum[3] / area).round() as u8,
        ])
    })
}

fn upload_image(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &image::RgbaImage,
    srgb: bool,
    mipmapped: bool,
) -> wgpu::TextureView {
    let mip_levels = if mipmapped {
        source.width().max(source.height()).ilog2() + 1
    } else {
        1
    };
    let texture =
        device.create_texture(&texture(source.width(), source.height(), srgb, mip_levels));
    let mut previous = None;
    for mip_level in 0..mip_levels {
        if mip_level > 0 {
            previous = Some(downsample(previous.as_ref().unwrap_or(source), srgb));
        }
        let image = previous.as_ref().unwrap_or(source);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            image.as_raw(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width() * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: image.width(),
                height: image.height(),
                depth_or_array_layers: 1,
            },
        );
    }
    texture.create_view(&Default::default())
}

pub(crate) fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    views: [&wgpu::TextureView; 3],
    samplers: [&wgpu::Sampler; 3],
    params: [f32; 4],
    part: Option<&MeshPart>,
) -> wgpu::BindGroup {
    // MaterialMaps in shader.wgsl.
    let mut contents = [params, [0.; 4], [0.; 4]];
    if let Some(part) = part {
        contents[1][..3].copy_from_slice(&part.emission);
        contents[1][3] = part.cutoff;
        contents[2] = part.transmission;
    }
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("glTF map flags and normal scale"),
        contents: bytemuck::bytes_of(&contents),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let entries: [_; 7] = std::array::from_fn(|i| wgpu::BindGroupEntry {
        binding: i as u32,
        resource: match i {
            0..=2 => wgpu::BindingResource::TextureView(views[i]),
            3..=5 => wgpu::BindingResource::Sampler(samplers[i - 3]),
            _ => uniform.as_entire_binding(),
        },
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("glTF maps"),
        layout,
        entries: &entries,
    })
}

impl Materials {
    pub fn new(device: &wgpu::Device) -> Self {
        let entries: [_; 7] = std::array::from_fn(|i| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: match i {
                0..=2 => wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                3..=5 => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                _ => wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            },
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glTF maps"),
            entries: &entries,
        });
        let dummy = device
            .create_texture(&texture(1, 1, false, 1))
            .create_view(&Default::default());
        let default_sampler = sampler(device, TextureSampler::default());
        let plain = bind(
            device,
            &layout,
            [&dummy; 3],
            [&default_sampler; 3],
            [0.; 4],
            None,
        );
        Self {
            layout,
            dummy,
            plain,
        }
    }

    pub fn upload(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh: &ImportedMesh,
    ) -> Vec<wgpu::BindGroup> {
        let mipmapped: HashSet<_> = mesh
            .parts
            .iter()
            .flat_map(|part| part.maps.into_iter().enumerate())
            .filter_map(|(slot, map)| {
                let map = map?;
                mip_filter(map.sampler.min_filter)?;
                Some((map.image, slot == 0))
            })
            .collect();
        let mut needed: Vec<_> = mesh
            .parts
            .iter()
            .flat_map(|part| part.maps.into_iter().enumerate())
            .filter_map(|(slot, map)| Some((map?.image, slot == 0)))
            .collect();
        needed.sort_unstable();
        needed.dedup();
        // Most of the time goes into the mipmaps.
        let uploaded = crate::parallel::map(&needed, 8, |key| {
            let image = &mesh.images[&key.0];
            upload_image(device, queue, image, key.1, mipmapped.contains(key))
        });
        let views: HashMap<_, _> = needed.into_iter().zip(uploaded).collect();
        let mut samplers = HashMap::new();
        let mut groups = HashMap::new();
        mesh.parts
            .iter()
            .map(|part: &MeshPart| {
                if part.is_plain() {
                    return self.plain.clone();
                }
                groups
                    .entry(part.binding_key())
                    .or_insert_with(|| {
                        let mut params = [0., 0., 0., part.normal_scale];
                        let maps: [_; 3] = std::array::from_fn(|i| {
                            let map = part.maps[i];
                            let settings = map.map(|m| m.sampler).unwrap_or_default();
                            let sampler = samplers
                                .entry(settings)
                                .or_insert_with(|| sampler(device, settings))
                                .clone();
                            let Some(map) = map else {
                                return (self.dummy.clone(), sampler);
                            };
                            params[i] = 1.;
                            let view = &views[&(map.image, i == 0)];
                            (view.clone(), sampler)
                        });
                        bind(
                            device,
                            &self.layout,
                            std::array::from_fn(|i| &maps[i].0),
                            std::array::from_fn(|i| &maps[i].1),
                            params,
                            Some(part),
                        )
                    })
                    .clone()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_mips_average_light_and_data_mips_average_channels() {
        let source =
            image::RgbaImage::from_raw(2, 1, vec![0, 0, 0, 0, 255, 255, 255, 255]).unwrap();
        assert_eq!(
            downsample(&source, true).get_pixel(0, 0).0,
            [188, 188, 188, 128]
        );
        assert_eq!(downsample(&source, false).get_pixel(0, 0).0, [128; 4]);
    }

    // Compares the two paths only where the Blood library has been built.
    #[test]
    fn blood_mips_equal_rust_mips() {
        let mut state = 0x9e37_79b9_u32;
        let mut noise = image::RgbaImage::new(256, 128);
        for byte in noise.iter_mut() {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *byte = (state >> 24) as u8;
        }
        // Flat blocks visit every byte value; noise visits sums between them.
        let ramp = image::RgbaImage::from_fn(512, 2, |x, _| image::Rgba([(x / 2) as u8; 4]));
        for source in [noise, ramp] {
            for srgb in [false, true] {
                if let Some(fast) = downsample_blood(&source, srgb) {
                    assert_eq!(fast, downsample_rust(&source, srgb));
                }
            }
        }
    }

    #[test]
    #[ignore = "prints timings; run in release"]
    fn time_mips() {
        cairn_blood::kernels().expect("run scripts/build-blood first");
        let source = image::RgbaImage::from_fn(2048, 2048, |x, y| {
            image::Rgba([x as u8, y as u8, (x * y) as u8, (x ^ y) as u8])
        });
        for srgb in [true, false, true, false] {
            let start = std::time::Instant::now();
            std::hint::black_box(downsample_rust(&source, srgb));
            let rust = start.elapsed();
            let start = std::time::Instant::now();
            std::hint::black_box(downsample_blood(&source, srgb).unwrap());
            println!(
                "2048x2048 mip, srgb {srgb}: Rust {rust:?}, Blood {:?}",
                start.elapsed()
            );
        }
    }

    #[test]
    fn mip_chain_keeps_odd_edges() {
        let source = image::RgbaImage::from_fn(5, 3, |x, y| {
            image::Rgba([if x == 4 && y == 2 { 225 } else { 0 }, 0, 0, 255])
        });
        let half = downsample(&source, false);
        assert_eq!(half.dimensions(), (2, 1));
        assert_eq!(half.get_pixel(1, 0).0, [30, 0, 0, 255]);
        assert_eq!(downsample(&half, false).get_pixel(0, 0).0, [15, 0, 0, 255]);
    }

    #[test]
    fn explicit_gl_filters_control_mip_sampling() {
        use wgpu::MipmapFilterMode::{Linear, Nearest};
        assert_eq!(mip_filter(Some(9728)), None);
        assert_eq!(mip_filter(Some(9729)), None);
        assert_eq!(mip_filter(Some(9984)), Some(Nearest));
        assert_eq!(mip_filter(Some(9985)), Some(Nearest));
        assert_eq!(mip_filter(Some(9986)), Some(Linear));
        assert_eq!(mip_filter(Some(9987)), Some(Linear));
        assert_eq!(mip_filter(None), Some(Linear));
    }
}
