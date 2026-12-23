use image::RgbaImage;
use wgpu::{TextureUsages as Usage, util::DeviceExt};

use super::previews::{HEIGHT, WIDTH};

const SOURCE: &str = include_str!("thumbnail.wgsl");

#[derive(Default)]
pub(super) struct Compositor(Option<wgpu::ComputePipeline>);

impl Compositor {
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        renderer: &mut rimgui_wgpu::Renderer,
        id: u64,
        image: &RgbaImage,
    ) {
        let pipeline = self.0.get_or_insert_with(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Project texture thumbnails"),
                source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Project thumbnail composition"),
                layout: None,
                module: &shader,
                entry_point: Some("compose"),
                compilation_options: Default::default(),
                cache: None,
            })
        });

        let desc = |width, height, usage| wgpu::TextureDescriptor {
            label: Some("Project thumbnail"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[],
        };
        let input = device
            .create_texture_with_data(
                queue,
                &desc(image.width(), image.height(), Usage::TEXTURE_BINDING),
                Default::default(),
                image.as_raw(),
            )
            .create_view(&Default::default());
        // rimgui samples textures directly. The storage view keeps the source's
        // encoded bytes, while an sRGB sampling view undoes the swapchain's encoding.
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
            ..desc(
                WIDTH,
                HEIGHT,
                Usage::STORAGE_BINDING | Usage::TEXTURE_BINDING,
            )
        });
        let card = texture.create_view(&Default::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Project thumbnail images"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&input),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&card),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(WIDTH.div_ceil(8), HEIGHT.div_ceil(8), 1);
        }
        queue.submit([encoder.finish()]);
        let sampled = texture.create_view(&wgpu::TextureViewDescriptor {
            format: surface_format
                .is_srgb()
                .then_some(wgpu::TextureFormat::Rgba8UnormSrgb),
            usage: Some(Usage::TEXTURE_BINDING),
            ..Default::default()
        });
        renderer.register_texture_view(device, id, &sampled, true);
    }
}

#[cfg(test)]
#[test]
fn thumbnail_shader_validates() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let module = wgsl::parse_str(SOURCE).expect("thumbnail WGSL");
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .unwrap();
    assert_eq!(module.entry_points[0].name, "compose");
    assert_eq!(module.entry_points[0].workgroup_size, [8, 8, 1]);
}
