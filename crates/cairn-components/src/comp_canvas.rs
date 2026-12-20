//! UI Canvas component supporting screen-space overlay, screen-space camera,
//! and world-space rendering modes with configurable resolution scaling and
//! draw-order sorting.

use std::cmp::Ordering;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Rendering mode determining how a [`CanvasComponent`] is positioned and projected.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CanvasRenderMode {
    /// Drawn directly on top of the viewport after all 3D scene rendering.
    ScreenSpaceOverlay,
    /// Positioned on a plane at `plane_distance` in front of the specified camera entity.
    ScreenSpaceCamera {
        /// Optional entity ID of the camera that renders this canvas.
        camera_entity_id: Option<u64>,
        /// Distance from the camera's near plane along its forward axis.
        plane_distance: f32,
    },
    /// Embedded as a quad directly inside the 3D world.
    WorldSpace {
        /// Dimensions of the canvas in world units (width, height).
        world_size: Vec2,
        /// Number of UI logical pixels mapped to one world unit.
        pixels_per_unit: f32,
    },
}

impl Default for CanvasRenderMode {
    fn default() -> Self {
        Self::ScreenSpaceOverlay
    }
}

impl CanvasRenderMode {
    /// Returns `true` for [`Self::ScreenSpaceOverlay`] and [`Self::ScreenSpaceCamera`].
    #[must_use]
    pub const fn is_screen_space(self) -> bool {
        matches!(
            self,
            Self::ScreenSpaceOverlay | Self::ScreenSpaceCamera { .. }
        )
    }

    /// Returns `true` for [`Self::WorldSpace`].
    #[must_use]
    pub const fn is_world_space(self) -> bool {
        matches!(self, Self::WorldSpace { .. })
    }

    /// Base draw-order priority for the render mode (world < camera < overlay).
    #[must_use]
    pub const fn order_priority(self) -> u8 {
        match self {
            Self::WorldSpace { .. } => 0,
            Self::ScreenSpaceCamera { .. } => 1,
            Self::ScreenSpaceOverlay => 2,
        }
    }
}

/// Strategy used to compute the effective pixel scale factor of a canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CanvasScaleMode {
    /// UI elements keep the same size in pixels regardless of viewport size.
    ConstantPixelSize,
    /// UI elements scale proportionally relative to `reference_resolution`.
    #[default]
    ScaleWithScreenSize,
    /// UI elements keep a consistent physical size using display DPI.
    ConstantPhysicalSize,
}

/// Component defining the root layout, coordinate projection, scaling policy,
/// and sorting order of a UI canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasComponent {
    /// Whether the canvas is active for layout, rendering, and input.
    pub enabled: bool,
    /// Projection / placement mode for the canvas.
    pub render_mode: CanvasRenderMode,
    /// Scaling strategy applied to child UI elements.
    pub scale_mode: CanvasScaleMode,
    /// Target logical resolution used by [`CanvasScaleMode::ScaleWithScreenSize`].
    pub reference_resolution: Vec2,
    /// Blend factor in `[0.0, 1.0]` between matching width (`0.0`) and height (`1.0`).
    pub match_width_or_height: f32,
    /// Base scale multiplier applied to the computed scale factor.
    pub scale_factor: f32,
    /// Primary sorting layer (lower layers render behind higher layers).
    pub sorting_layer: u16,
    /// Secondary draw order within a sorting layer (higher values render on top).
    pub sort_order: i32,
    /// Whether screen-space positions snap to integer pixel boundaries.
    pub pixel_perfect: bool,
    /// Whether this canvas participates in pointer raycasting.
    pub blocks_raycasts: bool,
    /// Whether this canvas overrides inherited sorting from a parent canvas.
    pub override_sorting: bool,
    /// Reference DPI used by [`CanvasScaleMode::ConstantPhysicalSize`].
    pub reference_dpi: f32,
}

impl Default for CanvasComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            render_mode: CanvasRenderMode::ScreenSpaceOverlay,
            scale_mode: CanvasScaleMode::ScaleWithScreenSize,
            reference_resolution: Vec2::new(1920.0, 1080.0),
            match_width_or_height: 0.5,
            scale_factor: 1.0,
            sorting_layer: 0,
            sort_order: 0,
            pixel_perfect: false,
            blocks_raycasts: true,
            override_sorting: false,
            reference_dpi: 96.0,
        }
    }
}

impl CanvasComponent {
    /// Creates a new canvas with sensible defaults.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a screen-space overlay canvas targeting `reference_resolution`.
    #[must_use]
    pub fn screen_space_overlay(reference_resolution: Vec2) -> Self {
        Self {
            render_mode: CanvasRenderMode::ScreenSpaceOverlay,
            reference_resolution: sanitize_positive_vec2(
                reference_resolution,
                Vec2::new(1920.0, 1080.0),
            ),
            ..Self::default()
        }
    }

    /// Creates a screen-space camera canvas bound to an optional camera entity.
    #[must_use]
    pub fn screen_space_camera(
        camera_entity_id: Option<u64>,
        plane_distance: f32,
        reference_resolution: Vec2,
    ) -> Self {
        Self {
            render_mode: CanvasRenderMode::ScreenSpaceCamera {
                camera_entity_id,
                plane_distance: sanitize_positive_f32(plane_distance, 100.0),
            },
            reference_resolution: sanitize_positive_vec2(
                reference_resolution,
                Vec2::new(1920.0, 1080.0),
            ),
            ..Self::default()
        }
    }

    /// Creates a world-space canvas with the given dimensions and pixel density.
    #[must_use]
    pub fn world_space(world_size: Vec2, pixels_per_unit: f32) -> Self {
        Self {
            render_mode: CanvasRenderMode::WorldSpace {
                world_size: sanitize_positive_vec2(world_size, Vec2::new(1.0, 1.0)),
                pixels_per_unit: sanitize_positive_f32(pixels_per_unit, 100.0),
            },
            scale_mode: CanvasScaleMode::ConstantPixelSize,
            ..Self::default()
        }
    }

    /// Builder method setting the secondary `sort_order`.
    #[must_use]
    pub const fn with_sort_order(mut self, sort_order: i32) -> Self {
        self.sort_order = sort_order;
        self
    }

    /// Builder method setting the `sorting_layer` and `sort_order`.
    #[must_use]
    pub const fn with_sorting(mut self, sorting_layer: u16, sort_order: i32) -> Self {
        self.sorting_layer = sorting_layer;
        self.sort_order = sort_order;
        self
    }

    /// Builder method setting `match_width_or_height`, clamped to `[0.0, 1.0]`.
    #[must_use]
    pub fn with_match_width_or_height(mut self, factor: f32) -> Self {
        self.match_width_or_height = sanitize_unit_factor(factor, 0.5);
        self
    }

    /// Builder method setting `reference_resolution`, ensuring positive finite components.
    #[must_use]
    pub fn with_reference_resolution(mut self, resolution: Vec2) -> Self {
        self.reference_resolution = sanitize_positive_vec2(resolution, self.reference_resolution);
        self
    }

    /// Sanitizes numeric fields in-place so invalid values (NaN, infinity,
    /// non-positive dimensions/scales) cannot propagate into layout math.
    pub fn validate(&mut self) {
        self.reference_resolution =
            sanitize_positive_vec2(self.reference_resolution, Vec2::new(1920.0, 1080.0));
        self.match_width_or_height = sanitize_unit_factor(self.match_width_or_height, 0.5);
        self.scale_factor = sanitize_positive_f32(self.scale_factor, 1.0);
        self.reference_dpi = sanitize_positive_f32(self.reference_dpi, 96.0);

        match &mut self.render_mode {
            CanvasRenderMode::ScreenSpaceOverlay => {}
            CanvasRenderMode::ScreenSpaceCamera { plane_distance, .. } => {
                *plane_distance = sanitize_positive_f32(*plane_distance, 100.0);
            }
            CanvasRenderMode::WorldSpace {
                world_size,
                pixels_per_unit,
            } => {
                *world_size = sanitize_positive_vec2(*world_size, Vec2::new(1.0, 1.0));
                *pixels_per_unit = sanitize_positive_f32(*pixels_per_unit, 100.0);
            }
        }
    }

    /// Computes the effective scale factor from canvas logical units to viewport
    /// pixels (or world units per logical pixel in [`CanvasRenderMode::WorldSpace`]).
    #[must_use]
    pub fn compute_scale_factor(&self, viewport_size: Vec2, screen_dpi: f32) -> f32 {
        let base_scale = sanitize_positive_f32(self.scale_factor, 1.0);

        if let CanvasRenderMode::WorldSpace {
            pixels_per_unit, ..
        } = self.render_mode
        {
            let ppu = sanitize_positive_f32(pixels_per_unit, 100.0);
            return (1.0 / ppu) * base_scale;
        }

        match self.scale_mode {
            CanvasScaleMode::ConstantPixelSize => base_scale,
            CanvasScaleMode::ConstantPhysicalSize => {
                let dpi = sanitize_positive_f32(screen_dpi, 96.0);
                let ref_dpi = sanitize_positive_f32(self.reference_dpi, 96.0);
                (dpi / ref_dpi) * base_scale
            }
            CanvasScaleMode::ScaleWithScreenSize => {
                let vp = sanitize_positive_vec2(viewport_size, self.reference_resolution);
                let ref_res =
                    sanitize_positive_vec2(self.reference_resolution, Vec2::new(1920.0, 1080.0));
                let t = sanitize_unit_factor(self.match_width_or_height, 0.5);

                // Log-space interpolation avoids aspect-ratio distortion when
                // blending between width and height scale factors.
                let log_width = (vp.x / ref_res.x).log2();
                let log_height = (vp.y / ref_res.y).log2();
                let log_weighted = log_width + (log_height - log_width) * t;
                2.0_f32.powf(log_weighted) * base_scale
            }
        }
    }

    /// Returns the logical canvas size (in UI units) for the given viewport and DPI.
    #[must_use]
    pub fn effective_canvas_size(&self, viewport_size: Vec2, screen_dpi: f32) -> Vec2 {
        if let CanvasRenderMode::WorldSpace {
            world_size,
            pixels_per_unit,
        } = self.render_mode
        {
            let size = sanitize_positive_vec2(world_size, Vec2::new(1.0, 1.0));
            let ppu = sanitize_positive_f32(pixels_per_unit, 100.0);
            return size * ppu;
        }

        let vp = sanitize_positive_vec2(viewport_size, Vec2::new(1.0, 1.0));
        let scale = self.compute_scale_factor(vp, screen_dpi);
        vp / scale
    }

    /// Converts a viewport pixel coordinate into logical canvas space.
    #[must_use]
    pub fn screen_to_canvas(&self, screen_pos: Vec2, viewport_size: Vec2, screen_dpi: f32) -> Vec2 {
        let scale = self.compute_scale_factor(viewport_size, screen_dpi);
        screen_pos / scale
    }

    /// Converts a logical canvas coordinate into viewport pixel space.
    ///
    /// When `pixel_perfect` is enabled, the result is rounded to the nearest
    /// integer pixel coordinate.
    #[must_use]
    pub fn canvas_to_screen(&self, canvas_pos: Vec2, viewport_size: Vec2, screen_dpi: f32) -> Vec2 {
        let scale = self.compute_scale_factor(viewport_size, screen_dpi);
        let screen = canvas_pos * scale;
        if self.pixel_perfect {
            screen.round()
        } else {
            screen
        }
    }

    /// Returns the composite sorting key `(sorting_layer, sort_order, mode_priority)`.
    #[must_use]
    pub const fn sort_key(&self) -> (u16, i32, u8) {
        (
            self.sorting_layer,
            self.sort_order,
            self.render_mode.order_priority(),
        )
    }

    /// Compares the draw order of two canvases (back-to-front).
    #[must_use]
    pub fn cmp_draw_order(&self, other: &Self) -> Ordering {
        self.sort_key().cmp(&other.sort_key())
    }
}

/// Sorts a slice of canvases in back-to-front rendering order.
pub fn sort_canvases(canvases: &mut [CanvasComponent]) {
    canvases.sort_by(CanvasComponent::cmp_draw_order);
}

#[inline]
fn sanitize_unit_factor(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

#[inline]
fn sanitize_positive_f32(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

#[inline]
fn sanitize_positive_vec2(value: Vec2, fallback: Vec2) -> Vec2 {
    Vec2::new(
        sanitize_positive_f32(value.x, fallback.x),
        sanitize_positive_f32(value.y, fallback.y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < EPS
    }

    #[test]
    fn default_values_are_sensible() {
        let canvas = CanvasComponent::default();
        assert!(canvas.enabled);
        assert_eq!(canvas.render_mode, CanvasRenderMode::ScreenSpaceOverlay);
        assert_eq!(canvas.scale_mode, CanvasScaleMode::ScaleWithScreenSize);
        assert_eq!(canvas.reference_resolution, Vec2::new(1920.0, 1080.0));
        assert!(approx_eq(canvas.match_width_or_height, 0.5));
        assert!(approx_eq(canvas.scale_factor, 1.0));
        assert_eq!(canvas.sort_order, 0);
        assert_eq!(canvas.sorting_layer, 0);
        assert!(!canvas.pixel_perfect);
        assert!(canvas.blocks_raycasts);
    }

    #[test]
    fn render_mode_predicates_and_priorities() {
        let overlay = CanvasRenderMode::ScreenSpaceOverlay;
        let camera = CanvasRenderMode::ScreenSpaceCamera {
            camera_entity_id: Some(7),
            plane_distance: 50.0,
        };
        let world = CanvasRenderMode::WorldSpace {
            world_size: Vec2::new(4.0, 2.0),
            pixels_per_unit: 100.0,
        };

        assert!(overlay.is_screen_space());
        assert!(!overlay.is_world_space());
        assert!(camera.is_screen_space());
        assert!(!camera.is_world_space());
        assert!(!world.is_screen_space());
        assert!(world.is_world_space());

        assert!(world.order_priority() < camera.order_priority());
        assert!(camera.order_priority() < overlay.order_priority());
    }

    #[test]
    fn scale_with_screen_size_exact_reference() {
        let canvas = CanvasComponent::screen_space_overlay(Vec2::new(1920.0, 1080.0));
        let scale = canvas.compute_scale_factor(Vec2::new(1920.0, 1080.0), 96.0);
        assert!(approx_eq(scale, 1.0));
        assert_eq!(
            canvas.effective_canvas_size(Vec2::new(1920.0, 1080.0), 96.0),
            Vec2::new(1920.0, 1080.0)
        );
    }

    #[test]
    fn scale_with_screen_size_width_height_and_blend() {
        let ref_res = Vec2::new(1000.0, 500.0);
        let viewport = Vec2::new(2000.0, 2000.0);

        // width ratio = 2.0, height ratio = 4.0
        let match_w =
            CanvasComponent::screen_space_overlay(ref_res).with_match_width_or_height(0.0);
        let match_h =
            CanvasComponent::screen_space_overlay(ref_res).with_match_width_or_height(1.0);
        let match_mid =
            CanvasComponent::screen_space_overlay(ref_res).with_match_width_or_height(0.5);

        assert!(approx_eq(match_w.compute_scale_factor(viewport, 96.0), 2.0));
        assert!(approx_eq(match_h.compute_scale_factor(viewport, 96.0), 4.0));
        // Geometric mean in log space: sqrt(2.0 * 4.0) = sqrt(8.0)
        assert!(approx_eq(
            match_mid.compute_scale_factor(viewport, 96.0),
            8.0_f32.sqrt()
        ));
    }

    #[test]
    fn constant_pixel_and_physical_size_scaling() {
        let mut canvas = CanvasComponent::default();
        canvas.scale_mode = CanvasScaleMode::ConstantPixelSize;
        canvas.scale_factor = 1.5;
        assert!(approx_eq(
            canvas.compute_scale_factor(Vec2::new(800.0, 600.0), 192.0),
            1.5
        ));

        canvas.scale_mode = CanvasScaleMode::ConstantPhysicalSize;
        canvas.reference_dpi = 96.0;
        // 192 / 96 = 2.0, multiplied by scale_factor 1.5 = 3.0
        assert!(approx_eq(
            canvas.compute_scale_factor(Vec2::new(800.0, 600.0), 192.0),
            3.0
        ));
    }

    #[test]
    fn world_space_scale_and_effective_size() {
        let canvas = CanvasComponent::world_space(Vec2::new(4.0, 2.5), 200.0);
        assert!(approx_eq(
            canvas.compute_scale_factor(Vec2::new(1920.0, 1080.0), 96.0),
            1.0 / 200.0
        ));
        let logical = canvas.effective_canvas_size(Vec2::new(1920.0, 1080.0), 96.0);
        assert!(approx_eq(logical.x, 800.0));
        assert!(approx_eq(logical.y, 500.0));
    }

    #[test]
    fn coordinate_conversion_and_pixel_perfect() {
        let mut canvas = CanvasComponent::screen_space_overlay(Vec2::new(1000.0, 500.0))
            .with_match_width_or_height(0.0);
        let vp = Vec2::new(1500.0, 750.0); // scale = 1.5

        let screen = canvas.canvas_to_screen(Vec2::new(100.3, 50.3), vp, 96.0);
        assert!(approx_eq(screen.x, 150.45));
        assert!(approx_eq(screen.y, 75.45));

        let roundtrip = canvas.screen_to_canvas(screen, vp, 96.0);
        assert!(approx_eq(roundtrip.x, 100.3));
        assert!(approx_eq(roundtrip.y, 50.3));

        canvas.pixel_perfect = true;
        let snapped = canvas.canvas_to_screen(Vec2::new(100.3, 50.3), vp, 96.0);
        assert_eq!(snapped, Vec2::new(150.0, 75.0));
    }

    #[test]
    fn sort_order_comparison_and_sorting() {
        let mut canvases = vec![
            CanvasComponent::screen_space_overlay(Vec2::new(1920.0, 1080.0)).with_sorting(1, 5),
            CanvasComponent::world_space(Vec2::new(2.0, 2.0), 100.0).with_sorting(0, 10),
            CanvasComponent::screen_space_camera(Some(1), 25.0, Vec2::new(1920.0, 1080.0))
                .with_sorting(0, 10),
            CanvasComponent::screen_space_overlay(Vec2::new(1920.0, 1080.0)).with_sorting(0, -1),
        ];

        sort_canvases(&mut canvases);

        assert_eq!(canvases[0].sort_order, -1);
        assert!(canvases[1].render_mode.is_world_space());
        assert!(matches!(
            canvases[2].render_mode,
            CanvasRenderMode::ScreenSpaceCamera { .. }
        ));
        assert_eq!(canvases[3].sorting_layer, 1);
    }

    #[test]
    fn validate_sanitizes_invalid_edge_cases() {
        let mut canvas = CanvasComponent {
            reference_resolution: Vec2::new(f32::NAN, -10.0),
            match_width_or_height: f32::INFINITY,
            scale_factor: 0.0,
            reference_dpi: -96.0,
            render_mode: CanvasRenderMode::WorldSpace {
                world_size: Vec2::new(0.0, f32::NEG_INFINITY),
                pixels_per_unit: f32::NAN,
            },
            ..CanvasComponent::default()
        };

        canvas.validate();

        assert_eq!(canvas.reference_resolution, Vec2::new(1920.0, 1080.0));
        assert!(approx_eq(canvas.match_width_or_height, 0.5));
        assert!(approx_eq(canvas.scale_factor, 1.0));
        assert!(approx_eq(canvas.reference_dpi, 96.0));
        assert_eq!(
            canvas.render_mode,
            CanvasRenderMode::WorldSpace {
                world_size: Vec2::new(1.0, 1.0),
                pixels_per_unit: 100.0,
            }
        );

        let scale = canvas.compute_scale_factor(Vec2::ZERO, 0.0);
        assert!(scale.is_finite() && scale > 0.0);
    }

    #[test]
    fn match_factor_clamps_bounds() {
        let low = CanvasComponent::default().with_match_width_or_height(-2.0);
        let high = CanvasComponent::default().with_match_width_or_height(3.0);
        let nan = CanvasComponent::default().with_match_width_or_height(f32::NAN);

        assert!(approx_eq(low.match_width_or_height, 0.0));
        assert!(approx_eq(high.match_width_or_height, 1.0));
        assert!(approx_eq(nan.match_width_or_height, 0.5));
    }

    #[test]
    fn serde_json_round_trip() {
        let original =
            CanvasComponent::screen_space_camera(Some(42), 75.5, Vec2::new(1280.0, 720.0))
                .with_sorting(2, -3)
                .with_match_width_or_height(0.25);

        let json = serde_json::to_string(&original).expect("serialize canvas");
        let restored: CanvasComponent = serde_json::from_str(&json).expect("deserialize canvas");

        assert_eq!(original, restored);
    }
}
