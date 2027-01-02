//! Prepares a renderer on its own thread while the window shows a loading screen.
use crate::{GpuContext, SceneRenderer};
use cairn_scene::{FlyCamera, Scene};
use std::{
    sync::{Arc, Mutex},
    thread::JoinHandle,
    time::Instant,
};
use wgpu::util::DeviceExt;

const SHADER: &str = include_str!("loading.wgsl");

/// What is being loaded, and the finished share in `[0, 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadingStep {
    pub label: String,
    pub done: f32,
}

/// A renderer in the making, and the screen for the time until then.
pub struct Loader {
    step: Arc<Mutex<LoadingStep>>,
    worker: JoinHandle<SceneRenderer>,
    screen: Screen,
    started: Instant,
    last: Instant,
    /// Follows the real progress smoothly.
    shown: f32,
}

struct Screen {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

impl Loader {
    /// Starts the work: the renderer itself, the models of `scene`, and one hidden frame, which
    /// grows the forest and builds the effects that the scene needs.
    pub fn start(
        gpu: &GpuContext,
        scene: &Scene,
        camera: FlyCamera,
        configure: impl FnOnce(&mut SceneRenderer) + Send + 'static,
    ) -> Self {
        let step = Arc::new(Mutex::new(LoadingStep {
            label: "Starting the renderer".into(),
            done: 0.02,
        }));
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let (adapter, format) = (gpu.adapter.clone(), gpu.surface_config.format);
        let (scene, shared) = (scene.clone(), step.clone());
        let worker = std::thread::spawn(move || {
            let report = |done: f32, label: &str| {
                let mut step = shared.lock().unwrap();
                // Parallel imports report out of order.
                if done >= step.done {
                    *step = LoadingStep {
                        label: label.to_owned(),
                        done,
                    };
                }
            };
            let mut renderer = SceneRenderer::new(&device, format);
            renderer.configure_adapter(&adapter);
            configure(&mut renderer);
            renderer.preload(&device, &queue, &scene, &camera, |done, label| {
                report(0.15 + 0.85 * done, label);
            });
            renderer
        });
        Self {
            step,
            worker,
            screen: Screen::new(&gpu.device, format),
            started: Instant::now(),
            last: Instant::now(),
            shown: 0.0,
        }
    }

    pub fn step(&self) -> LoadingStep {
        self.step.lock().unwrap().clone()
    }

    pub fn is_finished(&self) -> bool {
        self.worker.is_finished()
    }

    pub fn elapsed(&self) -> std::time::Duration {
        self.started.elapsed()
    }

    /// Waits for the worker and returns its renderer.
    pub fn finish(self) -> SceneRenderer {
        // A panic of the worker has already printed its message.
        let result = self.worker.join();
        result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }

    /// Draws and presents one frame. `over` adds text or other things on top.
    pub fn draw<'a>(
        &mut self,
        gpu: &GpuContext,
        over: impl FnOnce(&mut wgpu::RenderPass<'a>, [u32; 2]),
    ) {
        let Some(surface) = &gpu.surface else { return };
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                surface.configure(&gpu.device, &gpu.surface_config);
                return;
            }
            _ => return,
        };
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.shown += (self.step().done - self.shown) * (1.0 - (-6.0 * dt).exp());
        let size = [gpu.surface_config.width, gpu.surface_config.height];
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let time = self.started.elapsed().as_secs_f32();
            let screen = &self.screen;
            let pass = screen.paint(&gpu.queue, &mut encoder, &view, size, time, self.shown);
            // The pass ends in this block, before the encoder is used again.
            let mut pass: wgpu::RenderPass<'a> = pass.forget_lifetime();
            over(&mut pass, size);
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
    }
}

impl Screen {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Cairn loading screen"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Cairn loading screen"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("full"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("screen"),
                targets: &[Some(format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Cairn loading screen"),
            contents: &[0; 16],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Cairn loading screen"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            pipeline,
            uniform,
            group,
        }
    }

    fn paint<'a>(
        &self,
        queue: &wgpu::Queue,
        encoder: &'a mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: [u32; 2],
        time: f32,
        done: f32,
    ) -> wgpu::RenderPass<'a> {
        let values = [size[0] as f32, size[1] as f32, time, done];
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&values));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Cairn loading screen"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
        pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [960, 600];

    #[test]
    fn shader_validates() {
        crate::validate_wgsl_source(super::SHADER, "loading screen").unwrap();
    }

    #[test]
    #[ignore = "needs a GPU"]
    fn stones_appear_with_the_progress() {
        let gpu = GpuContext::new_headless(SIZE[0], SIZE[1]).unwrap();
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let screen = Screen::new(&gpu.device, format);
        let target = crate::OffscreenTarget::new(&gpu.device, SIZE[0], SIZE[1], format);
        let light = [0.0, 0.3, 0.6, 1.0].map(|done| {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            drop(screen.paint(&gpu.queue, &mut encoder, &target.view, SIZE, 2.0, done));
            gpu.queue.submit([encoder.finish()]);
            let texture = &target.texture;
            let rgba =
                crate::readback_texture_rgba(&gpu.device, &gpu.queue, texture, SIZE[0], SIZE[1]);
            // Set CAIRN_LOADING_DIR to look at the pictures.
            if let Some(dir) = std::env::var_os("CAIRN_LOADING_DIR") {
                let path = std::path::Path::new(&dir).join(format!("loading-{done}.png"));
                let kind = image::ColorType::Rgba8;
                image::save_buffer(path, &rgba, SIZE[0], SIZE[1], kind).unwrap();
            }
            rgba.chunks(4).map(|p| u64::from(p[1])).sum::<u64>()
        });
        assert!(light.is_sorted_by(|a, b| a + a / 200 < *b), "{light:?}");
    }
}
