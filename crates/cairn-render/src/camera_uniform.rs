use bytemuck::{Pod, Zeroable};
use cairn_core::{FlyCamera, Scene};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient_color: [f32; 4],
}

impl CameraUniform {
    pub fn from_camera_and_scene(camera: &FlyCamera, scene: &Scene, aspect: f32) -> Self {
        let vp = camera.view_projection_matrix(aspect);
        let sun_dir = scene.sun_direction.normalize_or_zero();
        Self {
            view_proj: vp.to_cols_array_2d(),
            camera_pos: [camera.position.x, camera.position.y, camera.position.z, 1.0],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
            sun_color: [scene.sun_color[0], scene.sun_color[1], scene.sun_color[2], 1.0],
            ambient_color: [
                scene.ambient_color[0],
                scene.ambient_color[1],
                scene.ambient_color[2],
                1.0,
            ],
        }
    }
}
