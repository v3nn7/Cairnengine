//! Per-view temporal resolve for the forward HDR pass. See README.md for wiring.
mod gpu;
mod history;

use crate::mesh::InstanceRaw;
use crate::taa::{TaaConfig, TaaJitter, jitter_projection};
use glam::{Mat4, Vec2, Vec4};
use history::{History, Matrix};
use std::ops::Range;

/// One opaque prepared draw, with the same absolute instance range as vs_main.
pub struct MotionDraw<'a> {
    pub vertices: &'a wgpu::Buffer,
    pub indices: &'a wgpu::Buffer,
    pub format: wgpu::IndexFormat,
    pub range: Range<u32>,
    pub instances: Range<u32>,
}

/// Use the final packed order, including duplicates for glTF parts.
/// Entity IDs must stay stable across frames, regardless of batch order.
pub struct RigidScene<'a> {
    pub instance_buffer: &'a wgpu::Buffer,
    pub instances: &'a [InstanceRaw],
    pub ids: &'a [u64],
    pub draws: &'a [MotionDraw<'a>],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    raster_vp: Matrix,
    previous_vp: Matrix,
    previous_from_clip: Matrix,
    sky_from_clip: Matrix,
    raster: [f32; 4],
    depth_terms: [f32; 4],
    filter_params: [f32; 4],
    flags: [u32; 4],
}

fn finite(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn filter_params(config: TaaConfig) -> [f32; 4] {
    let defaults = TaaConfig::default();
    let base = finite(config.base_blend, defaults.base_blend).clamp(0.0, 1.0);
    [
        finite(config.variance_gamma, defaults.variance_gamma).clamp(0.0, 16.0),
        base,
        finite(config.max_blend, defaults.max_blend).clamp(base, 1.0),
        // One velocity unit in taa::velocity_rejection_weight is eight pixels.
        finite(config.velocity_scale, defaults.velocity_scale).max(0.0) / 8.0,
    ]
}

fn invertible(m: Mat4) -> bool {
    let determinant = m.determinant();
    m.is_finite() && determinant.is_finite() && determinant != 0.0
}

impl Params {
    fn new(
        view: Mat4,
        projection: Mat4,
        previous: Option<Matrix>,
        viewport: Vec2,
        jitter: Vec2,
        filter: [f32; 4],
    ) -> Self {
        let raster_vp = jitter_projection(projection, jitter, viewport) * view;
        let old_view = previous
            .as_ref()
            .map(Mat4::from_cols_array_2d)
            .unwrap_or(view);
        let (previous_from_clip, sky_from_clip) = if old_view == view {
            // Avoid accumulating round-off on an idle camera.
            (Mat4::IDENTITY, Mat4::IDENTITY)
        } else {
            let relative = old_view * view.inverse();
            let rotation = Mat4 {
                w_axis: Vec4::W,
                ..relative
            };
            let inverse_projection = projection.inverse();
            (
                projection * relative * inverse_projection,
                projection * rotation * inverse_projection,
            )
        };
        Self {
            raster_vp: raster_vp.to_cols_array_2d(),
            previous_vp: (projection * old_view).to_cols_array_2d(),
            previous_from_clip: previous_from_clip.to_cols_array_2d(),
            sky_from_clip: sky_from_clip.to_cols_array_2d(),
            // taa::jitter_projection uses NDC +Y up. Texture Y grows down.
            raster: [viewport.x, viewport.y, jitter.x, -jitter.y],
            depth_terms: [
                projection.z_axis.z,
                projection.z_axis.w,
                projection.w_axis.z,
                projection.w_axis.w,
            ],
            filter_params: filter,
            flags: [
                u32::from(previous.is_some()),
                0,
                u32::from(projection.z_axis.w == 0.0),
                0,
            ],
        }
    }
}

/// One instance per persistent camera/viewport. Recreate after device replacement.
pub struct TemporalAa {
    pipelines: gpu::Pipelines,
    targets: Option<gpu::Targets>,
    projection: Option<Mat4>,
    history: History,
    jitter: TaaJitter,
    filter: [f32; 4],
}

impl TemporalAa {
    pub fn new(device: &wgpu::Device, config: TaaConfig) -> Self {
        Self {
            pipelines: gpu::Pipelines::new(device),
            targets: None,
            projection: None,
            history: History::default(),
            jitter: TaaJitter::new(
                config.sample_count,
                finite(config.jitter_scale, 1.0).clamp(0.0, 1.0),
            ),
            filter: filter_params(config),
        }
    }

    /// Call on a camera cut, scene replacement, skipped sequence, or AA bypass.
    /// Existing GPU allocations remain reusable.
    pub fn reset(&mut self) {
        self.history.reset();
        self.jitter.reset();
    }

    /// Supply the unjittered FlyCamera matrices. None means draw normally
    /// without TAA. Dropping a frame before resolve never advances the sequence.
    pub fn begin<'a>(
        &'a mut self,
        device: &'a wgpu::Device,
        width: u32,
        height: u32,
        view: Mat4,
        projection: Mat4,
    ) -> Option<Frame<'a>> {
        if width == 0 || height == 0 || !invertible(view) || !invertible(projection) {
            self.reset();
            return None;
        }
        let resized = self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != [width, height]);
        if resized || self.projection != Some(projection) {
            self.reset();
            self.projection = Some(projection);
        }
        if resized {
            self.targets = Some(gpu::Targets::new(device, width, height));
        }
        let mut jitter = self.jitter;
        let params = Params::new(
            view,
            projection,
            self.history.previous_view,
            Vec2::new(width as f32, height as f32),
            jitter.advance(),
            self.filter,
        );
        let raster_vp = Mat4::from_cols_array_2d(&params.raster_vp);
        if !invertible(raster_vp) {
            self.reset();
            return None;
        }
        let inverse = raster_vp.inverse();
        if !inverse.is_finite() {
            self.reset();
            return None;
        }
        Some(Frame {
            device,
            owner: self,
            view: view.to_cols_array_2d(),
            inverse: inverse.to_cols_array_2d(),
            jitter,
            params,
            soft: false,
        })
    }
}

/// A borrowed frame prevents mixing different cameras or resolving twice.
pub struct Frame<'a> {
    device: &'a wgpu::Device,
    owner: &'a mut TemporalAa,
    view: Matrix,
    inverse: Matrix,
    jitter: TaaJitter,
    params: Params,
    soft: bool,
}

impl Frame<'_> {
    /// For foliage, water and other surfaces without motion vectors: history is limited by the
    /// colors around a pixel instead of its depth. Scene alpha below one marks small moving
    /// things that should keep less history.
    pub fn soften(&mut self) {
        self.soft = true;
    }

    /// Write both fields before uploading CameraUniform. Light VP stays unchanged.
    pub fn apply_camera(&self, camera: &mut crate::CameraUniform) {
        camera.view_proj = self.params.raster_vp;
        camera.inv_view_proj = self.inverse;
    }

    /// Render sky and opaque geometry here, storing the original scene depth.
    pub fn scene_view(&self) -> &wgpu::TextureView {
        &self.owner.targets.as_ref().unwrap().scene
    }

    /// Resolve into the view returned by PostFx::prepare. None is sufficient
    /// for camera-only motion in a static scene. Submit encoded frames in order.
    pub fn resolve(
        mut self,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        rigid: Option<RigidScene<'_>>,
    ) {
        let targets = self.owner.targets.as_ref().unwrap();
        debug_assert_eq!(destination.texture().size(), targets.scene.texture().size());
        debug_assert_eq!(depth.texture().size(), targets.scene.texture().size());
        debug_assert_ne!(destination.texture(), targets.scene.texture());
        if let Some(scene) = rigid.as_ref() {
            assert_eq!(
                scene.ids.len(),
                scene.instances.len(),
                "TAA needs one ID per packed instance"
            );
        }

        let history = &mut self.owner.history;
        let read = history.read;
        let models = rigid.as_ref().into_iter().flat_map(|s| {
            s.ids
                .iter()
                .copied()
                .zip(s.instances.iter().map(|instance| instance.model))
        });
        let still = history.previous_view == Some(self.view);
        let stream = history.advance(self.view, models);
        self.params.flags[3] = match self.soft {
            true => 2,
            false => u32::from(still && stream.is_none()),
        };
        let motion = rigid.as_ref().zip(stream.filter(|s| !s.is_empty()));
        self.params.flags[1] = u32::from(motion.is_some());

        let uniform = gpu::upload(
            self.device,
            "TAA parameters",
            bytemuck::bytes_of(&self.params),
            wgpu::BufferUsages::UNIFORM,
        );
        let pipelines = &self.owner.pipelines;
        if let Some((scene, previous)) = motion {
            pipelines.encode_motion(
                self.device,
                encoder,
                &uniform,
                &targets.motion,
                depth,
                scene,
                previous,
            );
        }
        pipelines.encode_resolve(
            self.device,
            encoder,
            &uniform,
            targets,
            read,
            depth,
            destination,
        );
        self.owner.jitter = self.jitter;
    }
}

#[cfg(test)]
mod tests;
