//! Isolated draw_indexed probe. Display the selected levels at equal size
//! so that simplification and the two partial masks remain visible.
use super::*;
use crate::{HeadlessGpu, OffscreenTarget};
use wgpu::util::DeviceExt;

const PROBE: &str = r#"
struct Probe {
    @builtin(position) clip: vec4<f32>,
    @location(0) point: vec3<f32>,
    @location(1) @interpolate(flat) mask: vec2<u32>,
    @location(2) @interpolate(flat) level: u32,
}
@vertex fn lod_vs(@location(0) p: vec3<f32>, @location(10) mask: vec2<u32>,
                  @builtin(instance_index) slot: u32) -> Probe {
    return Probe(vec4<f32>(p.xy * 0.85, 0.5 - 0.45 * p.z, 1.0), p, mask, slot % 3u);
}
@fragment fn lod_fs(v: Probe) -> @location(0) vec4<f32> {
    let n = normalize(cross(dpdy(v.point), dpdx(v.point)));
    if (!cairn_lod_keep(v.clip.xy, v.mask)) { discard; }
    let colors = array(vec3<f32>(0.065, 0.35, 0.88),
                       vec3<f32>(0.94, 0.42, 0.055),
                       vec3<f32>(0.025, 0.68, 0.42));
    let light = 0.18 + 0.82 * max(0.0, dot(n, normalize(vec3<f32>(-0.4,0.65,0.7))));
    return vec4<f32>(colors[v.level] * light, 1.0);
}
"#;

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn headless_draws_and_pixel_counts() {
    let gpu = HeadlessGpu::new().unwrap();
    let device = &gpu.device;
    let mesh = sphere();
    let (indices, lods) = IndexLods::cook(&mesh).unwrap().upload(device).unwrap();
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&mesh.vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });

    let mut view = LodView::default();
    let states = [0.4, 0.2, 0.2, 0.03, 0.03].map(|s| {
        view.begin_frame(1, &camera(), [256, 256], 0.125)
            .select(42, 9, &lods, model(s), BOUNDS)
    });
    let mut masks = [[0u32; 2]; 15];
    for (panel, state) in states.iter().enumerate() {
        for draw in state.draws() {
            masks[panel * 3 + draw.level as usize] = draw.coverage;
        }
    }
    let intervals = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&masks),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let target = OffscreenTarget::new(device, 1280, 256, wgpu::TextureFormat::Rgba8UnormSrgb);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(format!("{COVERAGE_WGSL}\n{PROBE}").into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("lod_vs"),
            buffers: &[Some(Vertex::layout()), Some(COVERAGE_LAYOUT)],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("lod_fs"),
            targets: &[Some(target.format.into())],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.006,
                        g: 0.012,
                        b: 0.024,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_vertex_buffer(1, intervals.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        for (panel, state) in states.iter().enumerate() {
            pass.set_viewport((panel * 256) as f32, 0., 256., 256., 0., 1.);
            for draw in state.draws() {
                let slot = (panel * 3 + draw.level as usize) as u32;
                pass.draw_indexed(lods.range(0, draw.level).unwrap(), 0, slot..slot + 1);
            }
        }
    }
    gpu.queue.submit([encoder.finish()]);
    let pixels = target.readback_bytes(device, &gpu.queue);
    let image = image::RgbaImage::from_raw(target.width, target.height, pixels).unwrap();
    let counts = std::array::from_fn::<_, 5, _>(|panel| {
        let mut count = [0u32; 3];
        for y in 120..136 {
            for x in 120..136 {
                let [r, g, b, _] = image.get_pixel(panel as u32 * 256 + x, y).0;
                assert!(r.max(g).max(b) > 90, "hole in central tile");
                count[if b > r && b > g {
                    0
                } else if r > g {
                    1
                } else {
                    2
                }] += 1;
            }
        }
        count
    });
    println!("16x16 GPU tile counts {counts:?}");
    assert_eq!(
        counts,
        [
            [256, 0, 0],
            [128, 128, 0],
            [0, 256, 0],
            [0, 128, 128],
            [0, 0, 256]
        ]
    );
    if let Some(path) = std::env::var_os("CAIRN_LOD_PREVIEW") {
        let mut file = std::fs::File::create_new(path).unwrap();
        image.write_to(&mut file, image::ImageFormat::Png).unwrap();
    }
}
