//! Opt-in offscreen checks with the same binding and WGSL used by the variant.
use super::*;
use crate::decal_system::{AtlasUvRect, evaluate_decal_sample};
use glam::{Quat, vec2, vec3};
use wgpu::util::{DeviceExt, TextureDataOrder};

struct Fixture {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    signal: wgpu::TextureView,
}

impl Fixture {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let info = adapter.get_info();
        println!("{} {:?}", info.name, info.backend);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let layout = layout(&device);
        let signal = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Unused contact signal for isolated render"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        Self {
            device,
            queue,
            layout,
            signal,
        }
    }

    fn bind(&self, maps: &DecalMaps, decals: &[PbrDecal]) -> DecalBinding {
        DecalBinding::new(&self.device, &self.layout, &self.signal, maps, decals).unwrap()
    }

    fn draw(
        &self,
        source: &str,
        fragment: &str,
        format: wgpu::TextureFormat,
        [width, rows]: [u32; 2],
        sets: &[DecalBinding],
    ) -> Vec<u8> {
        let device = &self.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("PBR decal fixture"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[None, None, None, Some(&self.layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("decal_triangle"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
                targets: &[Some(format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let height = rows * sets.len() as u32;
        let stride = width * format.block_copy_size(None).unwrap();
        assert_eq!(stride % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = output.create_view(&Default::default());
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * height) as u64,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            for (i, set) in sets.iter().enumerate() {
                pass.set_scissor_rect(0, rows * i as u32, width, rows);
                pass.set_bind_group(3, &set.group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(height),
                },
            },
            size,
        );
        self.queue.submit(Some(encoder.finish()));
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        read.slice(..).get_mapped_range().unwrap().to_vec()
    }

    fn test_maps(&self) -> DecalMaps {
        let upload = |format, pixels: &[[u8; 4]]| {
            self.device.create_texture_with_data(
                &self.queue,
                &wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: 2,
                        height: 1,
                        depth_or_array_layers: 2,
                    },
                    mip_level_count: 2,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(pixels),
            )
        };
        // Each third pixel is a magenta mip sentinel. The first layer contains a
        // transparent green neighbour, the second a half-transparent blue decal.
        let color = upload(
            wgpu::TextureFormat::Rgba8UnormSrgb,
            &[
                [255, 0, 0, 255],
                [0, 255, 0, 0],
                [255, 0, 255, 255],
                [0, 0, 255, 128],
                [0, 0, 255, 128],
                [255, 0, 255, 255],
            ],
        );
        let normal = upload(
            wgpu::TextureFormat::Rgba8Unorm,
            &[
                [255, 128, 255, 255],
                [128, 255, 255, 255],
                [128, 128, 255, 255],
                [128, 128, 255, 255],
                [128, 128, 255, 255],
                [128, 128, 255, 255],
            ],
        );
        let orm = upload(wgpu::TextureFormat::Rgba8Unorm, &[[51, 102, 255, 255]; 6]);
        assert!(DecalMaps::new(&normal, &color, &orm).is_err());
        DecalMaps::new(&color, &normal, &orm).unwrap()
    }
}

#[test]
#[ignore = "requires an adapter"]
fn compare_gpu_projection_and_materials() {
    let f = Fixture::new();
    let maps = f.test_maps();
    let mut red = Stamp::Mud.project(DecalTransform::new(
        Vec3::ZERO,
        Quat::IDENTITY,
        vec3(1.0, 1.0, 0.25),
    ));
    red.descriptor.uv_rect = AtlasUvRect {
        min: Vec2::ZERO,
        max: vec2(0.5, 1.0),
    };
    red.descriptor.edge_fade = 0.2;
    red.descriptor.normal_fade = NormalFadeParams::from_cosines(0.8, 0.2, false).unwrap();
    let mut blue = red;
    blue.layer = 1;
    blue.descriptor.priority = 1;
    let mut rotated = red;
    rotated.descriptor.transform.rotation = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    rotated.descriptor.normal_fade.two_sided = true;
    rotated.descriptor.blend_mode = DecalBlendMode::NormalOnly;
    let mut multiply = red;
    multiply.descriptor.blend_mode = DecalBlendMode::Multiply;
    multiply.descriptor.opacity = 0.5;
    multiply.normal_strength = 0.0;
    multiply.orm_opacity = 0.5;
    let mut clear = red;
    clear.descriptor.uv_rect = AtlasUvRect {
        min: vec2(0.5, 0.0),
        max: Vec2::ONE,
    };
    let mut mip = red;
    mip.descriptor.uv_rect = AtlasUvRect::FULL;
    mip.descriptor.blend_mode = DecalBlendMode::AlbedoOnly;
    let mut mirrored = red;
    mirrored.descriptor.uv_rect = AtlasUvRect::FULL;
    mirrored.mirror_u = true;
    let changed = f.bind(&maps, &[red]);
    changed.update(&f.queue, &[]).unwrap();
    let first = f.bind(&maps, &[]);
    first.update(&f.queue, &[red]).unwrap();
    assert!(
        first
            .update(&f.queue, &[Stamp::Wear.project(Default::default())])
            .is_err()
    );

    let source = format!("{}\n{}", WGSL, include_str!("probe.wgsl"));
    let sets = [
        first,
        f.bind(&maps, &[blue, red]),
        f.bind(&maps, &[rotated]),
        f.bind(&maps, &[multiply]),
        f.bind(&maps, &[clear]),
        f.bind(&maps, &[mip]),
        changed,
        f.bind(&maps, &[mirrored]),
    ];
    let data = f.draw(
        &source,
        "decal_probe",
        wgpu::TextureFormat::Rgba32Float,
        [16, 3],
        &sets,
    );
    let pixels: &[[f32; 4]] = bytemuck::cast_slice(&data);
    assert!(pixels.iter().flatten().all(|v| v.is_finite()));
    let check = |batch: usize, row: usize, x: usize, want: Vec3| {
        let actual = Vec3::from_slice(&pixels[batch * 48 + row * 16 + x]);
        assert!(
            actual.abs_diff_eq(want, 0.0005),
            "batch {batch} channel {row} pixel {x}, got {actual} expected {want}"
        );
    };
    let base = vec3(0.2, 0.3, 0.4);
    let orm = vec3(0.8, 0.8, 0.0);
    let matrices = red.descriptor.transform.build_matrices().unwrap();
    let points = [
        Vec3::ZERO,
        Vec3::X * 1.01,
        Vec3::Z * 0.26,
        Vec3::X * 0.9,
        Vec3::NEG_Y * 0.9,
        Vec3::ZERO,
        Vec3::ZERO,
        Vec3::ZERO,
        Vec3::NEG_X * 0.999,
        Vec3::NEG_Z * 0.225,
        Vec3::Z * 0.25,
        Vec3::X,
        Vec3::NEG_Z * 0.26,
        Vec3::ZERO,
        vec3(0.9, 0.9, 0.0),
        Vec3::Y * 1.01,
    ];
    for (i, point) in points.into_iter().enumerate() {
        let geo = match i {
            5 => Vec3::NEG_Z,
            6 => vec3(0.8660254, 0.0, 0.5),
            13 => Vec3::Y,
            _ => Vec3::Z,
        };
        let w =
            evaluate_decal_sample(&red.descriptor, &matrices, point, geo).map_or(0.0, |s| s.weight);
        check(0, 0, i, base.lerp(Vec3::X, w));
        check(0, 2, i, vec3(0.8 - 0.6 * w, (0.64 - 0.48 * w).sqrt(), w));
        let n = Vec3::from_slice(&pixels[16 + i]);
        assert!((n.length() - 1.0).abs() < 0.0001);
    }
    check(0, 1, 0, (Vec3::Z + Vec3::X).normalize());
    check(0, 1, 7, vec3(1.0, 0.6, 0.8).normalize());
    check(1, 0, 0, Vec3::X.lerp(Vec3::Z, 128.0 / 255.0));
    check(1, 1, 0, (Vec3::Z + Vec3::X).normalize());
    check(2, 0, 0, base);
    check(2, 2, 0, orm);
    check(2, 1, 0, (Vec3::Y + Vec3::Z).normalize());
    check(2, 1, 5, (Vec3::Y - Vec3::Z).normalize());
    check(3, 0, 0, vec3(0.2, 0.15, 0.2));
    check(3, 1, 0, Vec3::Z);
    check(3, 2, 0, vec3(0.65, 0.52_f32.sqrt(), 0.25));
    for i in [4, 6] {
        check(i, 0, 0, base);
        check(i, 1, 0, Vec3::Z);
        check(i, 2, 0, orm);
    }
    check(5, 0, 0, vec3(1.0, 0.0, 1.0));
    check(5, 1, 0, Vec3::Z);
    check(5, 2, 0, orm);
    check(5, 0, 3, base); // transparent neighbour at non-mirrored u=0.95
    check(7, 0, 3, base.lerp(Vec3::X, 0.5));
    check(
        7,
        1,
        3,
        Vec3::Z
            .lerp((Vec3::Z - Vec3::X).normalize(), 0.5)
            .normalize(),
    );
    println!(
        "{} finite RGBA32F samples in {} batches",
        pixels.len(),
        sets.len()
    );
}

#[test]
#[ignore = "requires an adapter; set CAIRN_DECAL_PREVIEW to a fresh numeric suffix to save a PNG"]
fn render_preview() {
    let f = Fixture::new();
    let maps = DecalMaps::built_in(&f.device, &f.queue);
    let stamp = |kind: Stamp, x, y, w, h, angle| {
        kind.project(DecalTransform::new(
            vec3(x, y, 0.0),
            Quat::from_rotation_z(angle),
            vec3(w, h, 0.08),
        ))
    };
    let mut decals = [
        stamp(Stamp::Mud, -2.09, -0.52, 1.09, 1.31, 0.45),
        stamp(Stamp::Mud, -1.86, 0.62, 0.71, 1.18, -0.37),
        stamp(Stamp::Mud, -2.65, 0.97, 0.31, 0.43, -0.18),
        stamp(Stamp::BootPrint, -0.32, -0.75, 0.52, 0.96, -0.22),
        stamp(Stamp::BootPrint, 0.33, 0.69, 0.52, 0.96, 0.17),
        stamp(Stamp::Wear, 2.04, -0.48, 1.09, 1.60, -0.21),
        stamp(Stamp::Wear, 2.26, 0.79, 0.79, 0.82, 0.42),
        stamp(Stamp::Wear, 1.41, 1.15, 0.42, 0.59, -1.11),
    ];
    decals[4].mirror_u = true;
    let variant = forward_variant(&crate::forward_source::source(false)).unwrap();
    let source = format!(
        "{}\n{}\n{}",
        variant,
        include_str!("probe.wgsl"),
        include_str!("preview.wgsl")
    );
    crate::validate_wgsl_source(&source, "PBR decal preview").unwrap();
    let draw = |items: &[PbrDecal]| {
        f.draw(
            &source,
            "decal_preview",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [1280, 800],
            &[f.bind(&maps, items)],
        )
    };
    let rgba = draw(&decals);
    let blank = draw(&[]);
    let mut changed = [0; 3];
    for (i, (a, b)) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(blank.as_chunks::<4>().0)
        .enumerate()
    {
        if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 3) {
            changed[(i % 1280) * 3 / 1280] += 1;
        }
    }
    println!("Changed pixels above 3/255 per screen third: {changed:?}");
    assert!(changed.iter().all(|&n| n > 10000));
    if let Ok(suffix) = std::env::var("CAIRN_DECAL_PREVIEW") {
        let id: u32 = suffix
            .parse()
            .expect("preview suffix must be an unsigned number");
        use image::ImageEncoder;
        let path =
            std::path::Path::new(file!()).with_file_name(format!("Cairn-PBR-decals-{id}.png"));
        let file = std::fs::File::create_new(&path).expect("choose an empty preview destination");
        image::codecs::png::PngEncoder::new(file)
            .write_image(&rgba, 1280, 800, image::ExtendedColorType::Rgba8)
            .unwrap();
        println!("Saved {}", path.display());
    }
}
