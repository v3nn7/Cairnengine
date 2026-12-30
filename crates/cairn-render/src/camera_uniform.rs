use bytemuck::{Pod, Zeroable};
use cairn_scene::{FlyCamera, Scene};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShadingMode {
    #[default]
    Shaded,
    Wireframe,
    ShadedWire,
    Unlit,
    Normals,
    ViewDepth,
    IndirectDiffuse,
    SunVisibility,
}

impl ShadingMode {
    /// Forward surface diagnostics have no meaningful sky or editor grid sample.
    pub fn is_surface_debug(self) -> bool {
        matches!(
            self,
            Self::Normals | Self::ViewDepth | Self::IndirectDiffuse | Self::SunVisibility
        )
    }

    pub const ALL: [Self; 8] = [
        Self::Shaded,
        Self::Wireframe,
        Self::ShadedWire,
        Self::Unlit,
        Self::Normals,
        Self::ViewDepth,
        Self::IndirectDiffuse,
        Self::SunVisibility,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::Shaded => Self::Wireframe,
            Self::Wireframe => Self::ShadedWire,
            Self::ShadedWire => Self::Unlit,
            Self::Unlit => Self::Normals,
            Self::Normals => Self::ViewDepth,
            Self::ViewDepth => Self::IndirectDiffuse,
            Self::IndirectDiffuse => Self::SunVisibility,
            Self::SunVisibility => Self::Shaded,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shaded => "Shaded",
            Self::Wireframe => "Wireframe",
            Self::ShadedWire => "Shaded+Wire",
            Self::Unlit => "Unlit",
            Self::Normals => "Normals",
            Self::ViewDepth => "View depth",
            Self::IndirectDiffuse => "Diffuse GI",
            Self::SunVisibility => "Sun visibility",
        }
    }

    pub fn as_f32(self) -> f32 {
        match self {
            Self::Shaded => 0.0,
            Self::Wireframe => 1.0,
            Self::ShadedWire => 2.0,
            Self::Unlit => 3.0,
            Self::Normals => 4.0,
            Self::ViewDepth => 5.0,
            Self::IndirectDiffuse => 6.0,
            Self::SunVisibility => 7.0,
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
    /// `[shading_mode, point_light_count, refl_box_count, show_grid]`
    pub debug_flags: [f32; 4],
    /// Primary point/spot slots `[world_x, world_y, world_z, range]`. Extras use tiled storage.
    pub point_light_pos: [[f32; 4]; 4],
    /// Colors for the primary point/spot slots `[r, g, b, intensity]`.
    pub point_light_color: [[f32; 4]; 4],
    /// Inverse model matrices for up to 16 scene reflector boxes (unit cube `[-0.5, 0.5]^3` in local space).
    pub refl_box_inv: [[[f32; 4]; 4]; 16],
    /// Albedo RGB + roughness in W for each reflector box.
    pub refl_box_color: [[f32; 4]; 16],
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
        Self::from_camera_and_scene_with_options(camera, scene, aspect, shading_mode, true)
    }

    pub fn from_camera_and_scene_with_options(
        camera: &FlyCamera,
        scene: &Scene,
        aspect: f32,
        shading_mode: ShadingMode,
        show_grid: bool,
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
        let mut point_light_pos = [[0.0_f32; 4]; 4];
        let mut point_light_color = [[0.0_f32; 4]; 4];
        let mut light_count = 0usize;
        for ent in &scene.entities {
            if light_count >= 4 {
                break;
            }
            if ent.light.is_none() || !scene.is_effectively_visible(ent.id) {
                continue;
            }
            if let Some(light) = &ent.light
                && light.kind != cairn_scene::LightKind::Directional
            {
                let wp = scene.world_position(ent.id);
                point_light_pos[light_count] = [wp.x, wp.y, wp.z, light.range.max(0.1)];
                point_light_color[light_count] = [
                    light.color[0],
                    light.color[1],
                    light.color[2],
                    light.intensity.max(0.0),
                ];
                light_count += 1;
            }
        }

        let mut refl_box_inv = [[[0.0_f32; 4]; 4]; 16];
        let mut refl_box_color = [[0.0_f32; 4]; 16];
        let mut refl_count = 0usize;
        for ent in &scene.entities {
            if refl_count >= 16 {
                break;
            }
            if ent.has_mesh_renderer
                && !ent.tag.eq_ignore_ascii_case("water")
                && !ent.tag.eq_ignore_ascii_case("IrradianceVolume")
                && ent.mesh == cairn_scene::MeshKind::Cube
                // Imported mesh entities also carry the default Cube enum. Their GLB
                // silhouette must not cast or reflect an additional invisible unit cube.
                && ent.mesh_path.as_deref().is_none_or(|path| path.trim().is_empty())
                // Panes neither block light nor reflect as solid boxes.
                && ent.opacity >= 1.0
                && ent.scale.y > 0.15
                && scene.is_effectively_visible(ent.id)
            {
                let model = scene.world_matrix(ent.id);
                let inv = model.inverse();
                if inv.is_finite() {
                    refl_box_inv[refl_count] = inv.to_cols_array_2d();
                    refl_box_color[refl_count] = [
                        ent.color[0],
                        ent.color[1],
                        ent.color[2],
                        ent.roughness.clamp(0.0, 1.0),
                    ];
                    refl_count += 1;
                }
            }
        }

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
            debug_flags: [
                shading_mode.as_f32(),
                light_count as f32,
                refl_count as f32,
                if show_grid { 1.0 } else { 0.0 },
            ],
            point_light_pos,
            point_light_color,
            refl_box_inv,
            refl_box_color,
        }
    }
}

#[cfg(test)]
#[path = "render_debugger_pixel_test.rs"]
mod debugger_pixels;

#[cfg(test)]
mod tests {
    use super::{CameraUniform, ShadingMode};
    use cairn_scene::{FlyCamera, Scene};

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
        let mut current = ShadingMode::Shaded;
        for (index, expected) in ShadingMode::ALL.into_iter().enumerate() {
            assert_eq!(current, expected);
            let u = CameraUniform::from_camera_and_scene_with_mode(&cam, &scene, 1.0, current);
            assert_eq!(u.debug_flags[0], index as f32);
            assert_eq!(current.is_surface_debug(), index >= 4);
            current = current.next();
        }
        assert_eq!(current, ShadingMode::Shaded);
    }

    #[test]
    fn imported_mesh_does_not_occlude_as_an_invisible_unit_cube() {
        let camera = FlyCamera::default();
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        let id = scene.add_cube("arch", glam::Vec3::ZERO);
        assert_eq!(
            CameraUniform::from_camera_and_scene(&camera, &scene, 1.0).debug_flags[2],
            1.0
        );
        scene
            .entities
            .iter_mut()
            .find(|e| e.id == id)
            .unwrap()
            .mesh_path = Some("assets/arch.glb".into());
        assert_eq!(
            CameraUniform::from_camera_and_scene(&camera, &scene, 1.0).debug_flags[2],
            0.0
        );
    }

    #[test]
    fn point_lights_are_packed_into_camera_uniform() {
        let cam = FlyCamera::default();
        let mut scene = Scene::default_demo();
        let lid = scene.add_empty("Warm Light", None);
        if let Some(ent) = scene.entities.iter_mut().find(|e| e.id == lid) {
            ent.position = glam::Vec3::new(2.0, 3.0, 1.0);
            ent.light = Some(cairn_scene::LightComponent {
                kind: cairn_scene::LightKind::Point,
                color: [1.0, 0.6, 0.2],
                intensity: 3.5,
                range: 12.0,
            });
        }
        let u = CameraUniform::from_camera_and_scene(&cam, &scene, 16.0 / 9.0);
        assert_eq!(u.debug_flags[1], 1.0);
        assert_eq!(u.point_light_pos[0], [2.0, 3.0, 1.0, 12.0]);
        assert_eq!(u.point_light_color[0], [1.0, 0.6, 0.2, 3.5]);
    }
}
