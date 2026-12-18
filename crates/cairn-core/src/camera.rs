use glam::{Mat4, Vec2, Vec3};

/// Input state for updating a [`FlyCamera`] on a frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct CameraInput {
    pub forward: bool,
    pub backward: bool,
    pub left: bool,
    pub right: bool,
    pub up: bool,
    pub down: bool,
    pub boost: bool,
    pub mouse_delta: Vec2,
}

/// 3D right-handed fly camera using Z in `[0, 1]` NDC (suited for `wgpu`).
#[derive(Debug, Clone)]
pub struct FlyCamera {
    pub position: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y_radians: f32,
    pub near: f32,
    pub far: f32,
    pub speed: f32,
    pub sensitivity: f32,
}

impl Default for FlyCamera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 3.2, 8.5),
            yaw: -std::f32::consts::FRAC_PI_2,
            pitch: -0.28,
            fov_y_radians: 55.0_f32.to_radians(),
            near: 0.1,
            far: 500.0,
            speed: 6.0,
            sensitivity: 0.003,
        }
    }
}

impl FlyCamera {
    pub fn forward(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(cos_yaw * cos_pitch, sin_pitch, sin_yaw * cos_pitch).normalize()
    }

    pub fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalize()
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward()).normalize()
    }

    pub fn update(&mut self, input: &CameraInput, dt: f32) {
        if input.mouse_delta.length_squared() > 0.0 {
            self.yaw += input.mouse_delta.x * self.sensitivity;
            self.pitch -= input.mouse_delta.y * self.sensitivity;
            let max_pitch = 89.0_f32.to_radians();
            self.pitch = self.pitch.clamp(-max_pitch, max_pitch);
        }

        let mut move_dir = Vec3::ZERO;
        let forward = self.forward();
        let right = self.right();

        if input.forward {
            move_dir += forward;
        }
        if input.backward {
            move_dir -= forward;
        }
        if input.right {
            move_dir += right;
        }
        if input.left {
            move_dir -= right;
        }
        if input.up {
            move_dir += Vec3::Y;
        }
        if input.down {
            move_dir -= Vec3::Y;
        }

        if move_dir.length_squared() > 0.0 {
            let multiplier = if input.boost { 2.5 } else { 1.0 };
            self.position += move_dir.normalize() * self.speed * multiplier * dt;
        }
    }

    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_to_rh(self.position, self.forward(), Vec3::Y)
    }

    /// Right-handed perspective projection with Z mapped to `[0, 1]` for wgpu.
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let safe_aspect = aspect.max(0.01);
        Mat4::perspective_rh(self.fov_y_radians, safe_aspect, self.near, self.far)
    }

    pub fn view_projection_matrix(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_maps_near_to_zero_and_far_to_one() {
        let cam = FlyCamera::default();
        let proj = cam.projection_matrix(16.0 / 9.0);

        let near_clip = proj * glam::Vec4::new(0.0, 0.0, -cam.near, 1.0);
        let far_clip = proj * glam::Vec4::new(0.0, 0.0, -cam.far, 1.0);

        let near_ndc_z = near_clip.z / near_clip.w;
        let far_ndc_z = far_clip.z / far_clip.w;

        assert!((near_ndc_z - 0.0).abs() < 1e-4);
        assert!((far_ndc_z - 1.0).abs() < 1e-4);
    }

    #[test]
    fn pitch_is_clamped() {
        let mut cam = FlyCamera::default();
        let input = CameraInput {
            mouse_delta: Vec2::new(0.0, -100_000.0),
            ..Default::default()
        };
        cam.update(&input, 0.016);
        assert!(cam.pitch <= 89.0_f32.to_radians() + 1e-5);
    }
}
