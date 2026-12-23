use super::DebugOverlay;
use cairn_render::{DepthTexture, OffscreenTarget};
use cairn_scene::FlyCamera;

pub(super) const SHADER: &str = include_str!("lines.wgsl");
const STRIDE: usize = 7 * size_of::<f32>();

pub(super) struct LinePass {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    binding: wgpu::BindGroup,
    vertices: wgpu::Buffer,
}

impl LinePass {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, max_vertices: usize) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn debug lines"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn scene debug overlay"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_lines"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: STRIDE as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_lines"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTexture::FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn debug view-projection"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn debug camera"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Cairn debug line list"),
            size: (STRIDE * max_vertices) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            format,
            pipeline,
            camera,
            binding,
            vertices,
        }
    }
}

impl DebugOverlay {
    /// Encode once per queue submission, after SceneRenderer and before RimGui.
    /// An empty frame allocates nothing and never replays the previous line list.
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &OffscreenTarget,
        camera: &FlyCamera,
    ) -> Result<(), &'static str> {
        let count = self.batch.vertex_count();
        let Some(bytes) = wgpu::BufferSize::new((count * STRIDE) as u64) else {
            return Ok(());
        };
        let aspect = target.width.max(1) as f32 / target.height.max(1) as f32;
        let vp = camera.view_projection_matrix(aspect);
        if !vp.is_finite() {
            return Err("Non-finite debug camera matrix");
        }
        if self
            .pass
            .as_ref()
            .is_some_and(|pass| pass.format != target.format)
        {
            self.pass = None;
        }
        let gpu = self
            .pass
            .get_or_insert_with(|| LinePass::new(device, target.format, self.batch.max_vertices()));

        // DebugVertex is not Pod. Write directly into wgpu staging memory with
        // explicit field order and no extra CPU copy or unsafe layout assumption.
        let mut upload = queue
            .write_buffer_with(&gpu.vertices, 0, bytes)
            .ok_or("Unable to stage debug lines")?;
        for (i, vertex) in self.batch.vertices().iter().enumerate() {
            let [x, y, z] = vertex.position;
            let [r, g, b, a] = vertex.color;
            let fields = [x, y, z, r, g, b, a].map(f32::to_le_bytes);
            upload
                .slice(i * STRIDE..(i + 1) * STRIDE)
                .copy_from_slice(fields.as_flattened());
        }
        drop(upload);
        queue.write_buffer(
            &gpu.camera,
            0,
            vp.to_cols_array().map(f32::to_le_bytes).as_flattened(),
        );

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn Scene debug lines"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth.view,
                depth_ops: None,
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(0, &gpu.binding, &[]);
        pass.set_vertex_buffer(0, gpu.vertices.slice(..bytes.get()));
        pass.draw(0..count as u32, 0..1);
        Ok(())
    }
}
