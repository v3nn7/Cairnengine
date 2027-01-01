//! Doubles the resolution of a finished image with a CuNNy network.
//!
//! CuNNy (github.com/funnyplanter/CuNNy) has its own copyleft license, so nothing of it is compiled
//! into the engine. [`Model::load`] reads one of its unmodified mpv shader files at run time,
//! extracts the convolution weights and [`Upscaler`] runs them with Cairn's own compute shaders.
//! See `third_party/cunny/README.md`.
mod parse;

use crate::{DepthTexture, OffscreenTarget};
use anyhow::{Context, Result};
pub use parse::Model;
use std::path::{Path, PathBuf};

/// Feature maps are clamped to `[0, 1]` by the network itself.
const FEATURES: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const PRESENT: &str = include_str!("present.wgsl");
/// Default model: the one its author recommends for slow machines.
pub const DEFAULT_MODEL: &str = "CuNNy-fast-SOFT.glsl";

/// Finds a model by path, next to the executable, in the project or in the source tree.
pub fn find_model(name: &str, project: &Path) -> Option<PathBuf> {
    let name = if name.trim().is_empty() {
        DEFAULT_MODEL
    } else {
        name.trim()
    };
    let exe = std::env::current_exe().ok();
    let exe = exe.as_deref().and_then(Path::parent);
    let shared = Path::new("third_party/cunny");
    [
        Some(project.join(name)),
        Some(project.join("upscalers").join(name)),
        exe.map(|dir| dir.join(shared).join(name)),
        Some(shared.join(name)),
        Some(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(shared)
                .join(name),
        ),
    ]
    .into_iter()
    .flatten()
    .find(|path| path.is_file())
}

struct Frame {
    size: [u32; 2],
    input: OffscreenTarget,
    /// One bind group per network pass.
    groups: Vec<wgpu::BindGroup>,
    present: wgpu::BindGroup,
}

pub struct Upscaler {
    format: wgpu::TextureFormat,
    passes: Vec<(wgpu::ComputePipeline, [u32; 2])>,
    present: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    frame: Option<Frame>,
}

impl Upscaler {
    /// `format` is the display format of both the rendered image and the output.
    pub fn new(device: &wgpu::Device, model: &Model, format: wgpu::TextureFormat) -> Result<Self> {
        anyhow::ensure!(
            device.limits().max_compute_invocations_per_workgroup >= 64,
            "the device has no compute shaders"
        );
        let passes = (0..model.passes.len())
            .map(|i| {
                let source = model.shader(i, format.is_srgb());
                crate::validate_wgsl_source(&source, "CuNNy")
                    .with_context(|| format!("pass {i} of the upscaler"))?;
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("CuNNy pass"),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("CuNNy pass"),
                    layout: None,
                    module: &module,
                    entry_point: Some("main"),
                    compilation_options: Default::default(),
                    cache: None,
                });
                Ok((pipeline, model.passes[i].grid()))
            })
            .collect::<Result<_>>()?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Upscaler output"),
            source: wgpu::ShaderSource::Wgsl(PRESENT.into()),
        });
        let entry = if format.is_srgb() {
            "decoded"
        } else {
            "stored"
        };
        let present = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Upscaler output"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            format,
            passes,
            present,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Upscaler output"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            frame: None,
        })
    }

    /// Attachments to render into for an output of the given size, and their extent.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        output: [u32; 2],
    ) -> (&wgpu::TextureView, &DepthTexture, [u32; 2]) {
        let size = output.map(|v| v.max(1).div_ceil(2));
        if self.frame.as_ref().is_none_or(|f| f.size != size) {
            self.frame = Some(self.allocate(device, size));
        }
        let input = &self.frame.as_ref().expect("allocated above").input;
        (&input.view, &input.depth, size)
    }

    fn allocate(&self, device: &wgpu::Device, size: [u32; 2]) -> Frame {
        let input = OffscreenTarget::new(device, size[0], size[1], self.format);
        let mut source = input.view.clone();
        let mut groups = Vec::new();
        for (i, (pipeline, grid)) in self.passes.iter().enumerate() {
            let output = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("CuNNy features"),
                    size: wgpu::Extent3d {
                        width: size[0] * grid[0],
                        height: size[1] * grid[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FEATURES,
                    usage: wgpu::TextureUsages::STORAGE_BINDING
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let entry = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            let mut entries = vec![entry(0, &source), entry(1, &output)];
            if i + 1 == self.passes.len() {
                entries.push(entry(2, &input.view));
            }
            groups.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("CuNNy pass"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            }));
            source = output;
        }
        let present = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Upscaler output"),
            layout: &self.present.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Frame {
            size,
            input,
            groups,
            present,
        }
    }

    /// Upscales the image rendered since [`Self::prepare`] into `output`.
    pub fn encode(&self, encoder: &mut wgpu::CommandEncoder, output: &wgpu::TextureView) {
        let Some(frame) = &self.frame else { return };
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("CuNNy"),
                timestamp_writes: None,
            });
            for ((pipeline, _), group) in self.passes.iter().zip(&frame.groups) {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(frame.size[0].div_ceil(8), frame.size[1].div_ceil(8), 1);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Upscaler output"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.present);
        pass.set_bind_group(0, &frame.present, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests;
