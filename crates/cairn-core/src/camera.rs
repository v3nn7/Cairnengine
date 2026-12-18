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
    pub is_2d: bool,
    pub ortho_half_height: f32,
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
            is_2d: false,
            ortho_half_height: 5.0,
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

    /// Right-handed perspective or orthographic projection with Z mapped to `[0, 1]` for wgpu.
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let safe_aspect = aspect.max(0.01);
        if self.is_2d {
            let half_h = self.ortho_half_height.max(0.5);
            let half_w = half_h * safe_aspect;
            Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, self.near, self.far)
        } else {
            Mat4::perspective_rh(self.fov_y_radians, safe_aspect, self.near, self.far)
        }
    }

    pub fn view_projection_matrix(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Positions the camera at a comfortable framing distance from `target`.
    pub fn focus_on(&mut self, target: Vec3, extent: f32) {
        let distance = (extent * 2.6).max(2.5);
        self.position = target - self.forward() * distance;
    }

    /// Zooms the camera in/out based on vertical scroll delta (`+` zooms in, `-` zooms out).
    pub fn zoom(&mut self, scroll_y: f32) {
        if scroll_y.abs() <= f32::EPSILON {
            return;
        }
        if self.is_2d {
            let factor = (1.0 - scroll_y * 0.002).clamp(0.5, 1.5);
            self.ortho_half_height = (self.ortho_half_height * factor).clamp(0.5, 40.0);
        } else {
            self.position += self.forward() * (scroll_y * 0.015 * (self.speed / 6.0));
        }
    }

    /// Orbits the camera around `pivot` while keeping the distance constant.
    pub fn orbit(&mut self, pivot: Vec3, mouse_delta: Vec2) {
        if mouse_delta.length_squared() <= f32::EPSILON {
            return;
        }
        let dist = self.position.distance(pivot).max(0.5);
        self.yaw += mouse_delta.x * self.sensitivity;
        let max_pitch = 89.0_f32.to_radians();
        self.pitch = (self.pitch - mouse_delta.y * self.sensitivity).clamp(-max_pitch, max_pitch);
        self.position = pivot - self.forward() * dist;
    }

    /// Pans the camera laterally along its local right and up axes.
    pub fn pan(&mut self, mouse_delta: Vec2, reference_distance: f32) {
        if mouse_delta.length_squared() <= f32::EPSILON {
            return;
        }
        let scale = if self.is_2d {
            self.ortho_half_height * 0.0025
        } else {
            reference_distance.max(1.0) * 0.0015
        };
        let right = self.right();
        let up = self.up();
        self.position += (-right * mouse_delta.x + up * mouse_delta.y) * scale;
    }

    /// Computes a world-space ray `(origin, direction)` from normalized viewport UV coordinates
    /// where `(0, 0)` is top-left and `(1, 1)` is bottom-right.
    pub fn screen_ray(&self, uv: Vec2, aspect: f32) -> (Vec3, Vec3) {
        let ndc_x = uv.x * 2.0 - 1.0;
        let ndc_y = 1.0 - uv.y * 2.0;
        let inv_vp = self.view_projection_matrix(aspect).inverse();

        let near_world = inv_vp.project_point3(Vec3::new(ndc_x, ndc_y, 0.0));
        let far_world = inv_vp.project_point3(Vec3::new(ndc_x, ndc_y, 1.0));
        let dir = (far_world - near_world).normalize_or_zero();
        if self.is_2d {
            (near_world, dir)
        } else {
            (self.position, dir)
        }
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

    #[test]
    fn center_screen_ray_matches_camera_forward() {
        let cam = FlyCamera::default();
        let (origin, dir) = cam.screen_ray(Vec2::new(0.5, 0.5), 16.0 / 9.0);
        assert!((origin - cam.position).length() < 1e-5);
        assert!((dir - cam.forward()).length() < 1e-3);
    }

    #[test]
    fn focus_on_frames_target_at_expected_distance() {
        let mut cam = FlyCamera::default();
        let target = Vec3::new(3.0, 2.0, -1.0);
        cam.focus_on(target, 1.0);
        let dist = cam.position.distance(target);
        assert!((dist - 2.6).abs() < 1e-4);
    }

    #[test]
    fn ortho_2d_mode_maps_depth_and_emits_parallel_rays() {
        let cam = FlyCamera {
            is_2d: true,
            ortho_half_height: 4.0,
            ..Default::default()
        };
        let proj = cam.projection_matrix(16.0 / 9.0);
        let near_clip = proj * glam::Vec4::new(0.0, 0.0, -cam.near, 1.0);
        let far_clip = proj * glam::Vec4::new(0.0, 0.0, -cam.far, 1.0);
        assert!((near_clip.z / near_clip.w - 0.0).abs() < 1e-4);
        assert!((far_clip.z / far_clip.w - 1.0).abs() < 1e-4);

        let (_, d1) = cam.screen_ray(Vec2::new(0.2, 0.2), 16.0 / 9.0);
        let (_, d2) = cam.screen_ray(Vec2::new(0.8, 0.8), 16.0 / 9.0);
        assert!((d1 - d2).length() < 1e-4);
    }

    #[test]
    fn zoom_adjusts_ortho_height_in_2d_and_dollies_in_3d() {
        let mut cam_2d = FlyCamera {
            is_2d: true,
            ortho_half_height: 5.0,
            ..Default::default()
        };
        cam_2d.zoom(100.0);
        assert!(cam_2d.ortho_half_height < 5.0);

        let mut cam_3d = FlyCamera::default();
        let start_pos = cam_3d.position;
        cam_3d.zoom(100.0);
        assert!(cam_3d.position.distance(start_pos) > 0.5);
    }

    #[test]
    fn orbit_preserves_distance_to_pivot() {
        let mut cam = FlyCamera::default();
        let pivot = Vec3::new(0.0, 1.0, 0.0);
        let initial_dist = cam.position.distance(pivot);
        cam.orbit(pivot, Vec2::new(120.0, -40.0));
        let new_dist = cam.position.distance(pivot);
        assert!((new_dist - initial_dist).abs() < 1e-4);
    }

    #[test]
    fn pan_moves_camera_orthogonally_to_forward() {
        let mut cam = FlyCamera::default();
        let start = cam.position;
        let forward = cam.forward();
        cam.pan(Vec2::new(100.0, 50.0), 8.0);
        let delta = cam.position - start;
        assert!(delta.length() > 0.01);
        assert!(delta.dot(forward).abs() < 1e-4);
    }
}
