use std::{collections::HashSet, path::Path};

use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer};
use cairn_scene::{FlyCamera, Scene};
use glam::Vec3;
use rimgui_wgpu::Renderer as ImRenderer;

const WIDTH: u32 = 160;
const HEIGHT: u32 = 90;
const LIMIT: usize = 24;
const FIRST_TEXTURE: u64 = 1000;

/// Keeps one small GPU texture per cached preview and reuses texture IDs on eviction.
#[derive(Default)]
pub(crate) struct ModelPreviews {
    renderer: Option<SceneRenderer>,
    entries: Vec<(String, u64)>,
    visible: Vec<String>,
    failed: HashSet<String>,
}

impl ModelPreviews {
    pub fn request(&mut self, path: &str) -> Option<u64> {
        if self.visible.len() < LIMIT {
            self.visible.push(path.to_owned());
        }
        self.entries
            .iter()
            .find(|(file, _)| file == path)
            .map(|(_, id)| *id)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.visible.clear();
        self.failed.clear();
    }

    pub fn update(&mut self, root: &Path, gpu: &GpuContext, ui: &mut ImRenderer) {
        let visible = std::mem::take(&mut self.visible);
        let Some(path) = visible.iter().find(|file| {
            !self.failed.contains(*file) && !self.entries.iter().any(|(cached, _)| cached == *file)
        }) else {
            return;
        };
        let eviction = if self.entries.len() >= LIMIT {
            let Some(slot) = self
                .entries
                .iter()
                .position(|(cached, _)| !visible.contains(cached))
            else {
                return;
            };
            Some(slot)
        } else {
            None
        };
        let format = gpu.surface_config.format;
        let renderer = self
            .renderer
            .get_or_insert_with(|| {
                let mut renderer=SceneRenderer::new(&gpu.device,format);
                renderer.configure_adapter(&gpu.adapter);
                renderer
            });
        renderer.set_project_root(root);
        renderer.set_show_grid(false);
        let Some((min, max)) = renderer.prepare_model(&gpu.device, &gpu.queue, path) else {
            // Keep a failed asset on the generic tile until Reload models or leaving its folder.
            self.failed.retain(|file| visible.contains(file));
            self.failed.insert(path.clone());
            renderer.reload_project_models();
            return;
        };
        let (position, scale, camera) = preview_pose(min, max);
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        scene.sun_direction = Vec3::new(0.65, -0.8, -0.65);
        scene.sun_color = [1.0, 0.94, 0.85];
        scene.ambient_color = [0.21, 0.25, 0.31];
        scene.sky_color = [0.018, 0.026, 0.039];
        scene.add_cube("Model preview", position);
        let entity = &mut scene.entities[0];
        entity.scale = Vec3::splat(scale);
        entity.mesh_path = Some(path.clone());

        let target = OffscreenTarget::new(&gpu.device, WIDTH, HEIGHT, format);
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("GLB project preview"),
            });
        renderer.render_to_view(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &target.view,
            &target.depth.view,
            WIDTH,
            HEIGHT,
            &camera,
            &scene,
        );
        gpu.queue.submit(std::iter::once(encoder.finish()));
        renderer.reload_project_models();

        let id = eviction.map_or(FIRST_TEXTURE + self.entries.len() as u64, |slot| {
            self.entries[slot].1
        });
        ui.register_texture_view(&gpu.device, id, &target.view, true);
        let entry = (path.clone(), id);
        if let Some(slot) = eviction {
            self.entries[slot] = entry;
        } else {
            self.entries.push(entry);
        }
    }
}

fn preview_pose(min: Vec3, max: Vec3) -> (Vec3, f32, FlyCamera) {
    let dimensions = max - min;
    let scale = 2.0 / dimensions.max_element().max(1e-6);
    let extent = dimensions * (scale * 0.5);
    let mut camera = FlyCamera {
        yaw: -1.32,
        pitch: -0.19,
        is_2d: true,
        ..FlyCamera::default()
    };
    let half_width = camera.right().abs().dot(extent);
    let half_height = camera.up().abs().dot(extent);
    camera.ortho_half_height = half_height.max(half_width * HEIGHT as f32 / WIDTH as f32) * 1.15;
    camera.position = -camera.forward() * 6.0;
    (-(min * 0.5 + max * 0.5) * scale, scale, camera)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_frames_offset_and_nonuniform_assets() {
        for dimensions in [Vec3::new(40.0, 0.4, 0.2), Vec3::new(0.2, 20.0, 2.0)] {
            let min = Vec3::new(30.0, -22.0, 17.0);
            let max = min + dimensions;
            let (position, scale, camera) = preview_pose(min, max);
            let vp = camera.view_projection_matrix(WIDTH as f32 / HEIGHT as f32);
            for x in [min.x, max.x] {
                for y in [min.y, max.y] {
                    for z in [min.z, max.z] {
                        let p = vp.project_point3(position + Vec3::new(x, y, z) * scale);
                        assert!(p.x.abs() < 1.0 && p.y.abs() < 1.0 && (0.0..1.0).contains(&p.z));
                    }
                }
            }
        }
    }
}
