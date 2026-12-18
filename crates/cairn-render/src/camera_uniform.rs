use bytemuck::{Pod, Zeroable};
use cairn_core::{FlyCamera, Scene};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShadingMode {
    #[default]
    Shaded,
    Wireframe,
    ShadedWire,
    Unlit,
    Normals,
}

impl ShadingMode {
    pub fn next(self) -> Self {
        match self {
            Self::Shaded => Self::Wireframe,
            Self::Wireframe => Self::ShadedWire,
            Self::ShadedWire => Self::Unlit,
            Self::Unlit => Self::Normals,
            Self::Normals => Self::Shaded,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shaded => "Shaded",
            Self::Wireframe => "Wireframe",
            Self::ShadedWire => "Shaded+Wire",
            Self::Unlit => "Unlit",
            Self::Normals => "Normals",
        }
    }

    pub fn as_f32(self) -> f32 {
        match self {
            Self::Shaded => 0.0,
            Self::Wireframe => 1.0,
            Self::ShadedWire => 2.0,
            Self::Unlit => 3.0,
            Self::Normals => 4.0,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub light_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient_color: [f32; 4],
    pub sky_color: [f32; 4],
    pub debug_flags: [f32; 4],
}

impl CameraUniform {
    pub fn from_camera_and_scene(camera: &FlyCamera, scene: &Scene, aspect: f32) -> Self {
        Self::from_camera_and_scene_with_mode(camera, scene, aspect, ShadingMode::Shaded)
    }

    pub fn from_camera_and_scene_with_mode(
        camera: &FlyCamera,
        scene: &Scene,
        aspect: f32,
        shading_mode: ShadingMode,
    ) -> Self {
        let vp = camera.view_projection_matrix(aspect);
        let inv_vp = vp.inverse();
        let sun_dir = scene.sun_direction.normalize_or_zero();
        let light_pos = -sun_dir * 22.0;
        let up = if sun_dir.y.abs() > 0.98 {
            glam::Vec3::Z
        } else {
            glam::Vec3::Y
        };
        let light_view = glam::Mat4::look_at_rh(light_pos, glam::Vec3::ZERO, up);
        let light_proj = glam::Mat4::orthographic_rh(-14.0, 14.0, -14.0, 14.0, 1.0, 48.0);
        let light_vp = light_proj * light_view;
        Self {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            camera_pos: [camera.position.x, camera.position.y, camera.position.z, 1.0],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
            sun_color: [
                scene.sun_color[0],
                scene.sun_color[1],
                scene.sun_color[2],
                1.0,
            ],
            ambient_color: [
                scene.ambient_color[0],
                scene.ambient_color[1],
                scene.ambient_color[2],
                1.0,
            ],
            sky_color: [
                scene.sky_color[0],
                scene.sky_color[1],
                scene.sky_color[2],
                1.0,
            ],
            debug_flags: [shading_mode.as_f32(), 0.0, 0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CameraUniform, ShadingMode};
    use cairn_core::{FlyCamera, Scene};

    #[test]
    fn light_view_proj_frames_world_origin_inside_ndc_and_depth_bounds() {
        let cam = FlyCamera::default();
        let scene = Scene::default_demo();
        let u = CameraUniform::from_camera_and_scene(&cam, &scene, 16.0 / 9.0);
        let light_vp = glam::Mat4::from_cols_array_2d(&u.light_view_proj);
        let clip = light_vp * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0);
        assert!(ndc.z >= 0.0 && ndc.z <= 1.0);
    }

    #[test]
    fn inv_view_proj_inverts_view_proj() {
        let cam = FlyCamera::default();
        let scene = Scene::default_demo();
        let u = CameraUniform::from_camera_and_scene(&cam, &scene, 16.0 / 9.0);
        let vp = glam::Mat4::from_cols_array_2d(&u.view_proj);
        let inv_vp = glam::Mat4::from_cols_array_2d(&u.inv_view_proj);
        let prod = vp * inv_vp;
        assert!((prod - glam::Mat4::IDENTITY).abs_diff_eq(glam::Mat4::ZERO, 1e-4));
    }

    #[test]
    fn shading_mode_cycles_and_encodes_debug_flag() {
        let cam = FlyCamera::default();
        let scene = Scene::default_demo();
        let mode = ShadingMode::Shaded.next();
        assert_eq!(mode, ShadingMode::Wireframe);
        let u = CameraUniform::from_camera_and_scene_with_mode(&cam, &scene, 1.0, mode);
        assert_eq!(u.debug_flags[0], 1.0);
        assert_eq!(mode.next().next(), ShadingMode::Unlit);
        assert_eq!(ShadingMode::Normals.next(), ShadingMode::Shaded);
    }
}
