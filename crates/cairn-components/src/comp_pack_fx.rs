//! Visual effects component pack.
//!
//! Provides standalone, serde-serializable ECS components for common real-time
//! visual effects:
//! - [`TrailRendererComponent`]
//! - [`LineRendererComponent`]
//! - [`BeamEffectComponent`]
//! - [`LensFlareComponent`]
//! - [`HeatDistortionComponent`]
//! - [`HitFlashComponent`]

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Alignment mode used when extruding a trail ribbon into geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrailAlignment {
    /// Ribbon always faces the active camera.
    #[default]
    View,
    /// Ribbon aligns to the emitter's local up axis.
    Local,
}

/// A single sampled control point stored inside a [`TrailRendererComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TrailNode {
    /// World-space position of the sample.
    pub position: Vec3,
    /// Elapsed age of this sample in seconds.
    pub age: f32,
    /// Width of the ribbon at the moment the sample was emitted.
    pub width: f32,
    /// Color tint at the moment the sample was emitted.
    pub color: Vec4,
}

/// Renders a continuous ribbon trail behind a moving transform.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrailRendererComponent {
    /// Whether the trail is rendered.
    pub enabled: bool,
    /// Whether new trail nodes are emitted as the owner moves.
    pub emitting: bool,
    /// Lifetime of each emitted node in seconds.
    pub lifetime: f32,
    /// Minimum distance from the previous node before emitting a new one.
    pub min_vertex_distance: f32,
    /// Hard cap on stored trail nodes to bound memory and mesh generation cost.
    pub max_nodes: usize,
    /// Ribbon width at the newest node (`t = 0`).
    pub start_width: f32,
    /// Ribbon width at the oldest node (`t = 1`).
    pub end_width: f32,
    /// RGBA color at the newest node (`t = 0`).
    pub start_color: Vec4,
    /// RGBA color at the oldest node (`t = 1`).
    pub end_color: Vec4,
    /// Ribbon billboarding/alignment mode.
    pub alignment: TrailAlignment,
    /// If `true`, UVs stretch across the full trail length; otherwise they tile.
    pub texture_mode_stretch: bool,
    /// Optional material asset identifier.
    pub material_id: String,
    /// Active trail nodes ordered from oldest (index `0`) to newest (last).
    pub nodes: Vec<TrailNode>,
}

impl Default for TrailRendererComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            emitting: true,
            lifetime: 0.5,
            min_vertex_distance: 0.1,
            max_nodes: 128,
            start_width: 0.25,
            end_width: 0.0,
            start_color: Vec4::ONE,
            end_color: Vec4::new(1.0, 1.0, 1.0, 0.0),
            alignment: TrailAlignment::View,
            texture_mode_stretch: true,
            material_id: String::new(),
            nodes: Vec::new(),
        }
    }
}

impl TrailRendererComponent {
    /// Creates a new trail renderer with the given lifetime and width ramp.
    pub fn new(lifetime: f32, start_width: f32, end_width: f32) -> Self {
        Self {
            lifetime: lifetime.max(0.0),
            start_width: start_width.max(0.0),
            end_width: end_width.max(0.0),
            ..Self::default()
        }
    }

    /// Emits a new trail point if emission is enabled and the minimum vertex
    /// distance threshold has been exceeded. Returns `true` if a node was added.
    pub fn emit_point(&mut self, position: Vec3) -> bool {
        if !self.enabled || !self.emitting || self.max_nodes == 0 {
            return false;
        }
        if let Some(last) = self.nodes.last() {
            if last.position.distance(position) < self.min_vertex_distance.max(0.0) {
                return false;
            }
        }
        if self.nodes.len() >= self.max_nodes {
            let overflow = self.nodes.len() + 1 - self.max_nodes;
            self.nodes.drain(0..overflow);
        }
        self.nodes.push(TrailNode {
            position,
            age: 0.0,
            width: self.start_width,
            color: self.start_color,
        });
        true
    }

    /// Advances node ages by `dt` seconds, updates interpolated width/color,
    /// and removes expired nodes.
    pub fn tick(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let lifetime = self.lifetime.max(0.0);
        for node in &mut self.nodes {
            node.age += dt;
            let t = if lifetime > 0.0 {
                (node.age / lifetime).clamp(0.0, 1.0)
            } else {
                1.0
            };
            node.width = self.start_width + (self.end_width - self.start_width) * t;
            node.color = self.start_color.lerp(self.end_color, t);
        }
        self.nodes.retain(|node| node.age < lifetime);
    }

    /// Removes all active trail nodes.
    pub fn clear(&mut self) {
        self.nodes.clear();
    }

    /// Returns the number of currently active trail nodes.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Computes the total arc length across all active trail segments.
    pub fn total_length(&self) -> f32 {
        self.nodes
            .windows(2)
            .map(|pair| pair[0].position.distance(pair[1].position))
            .sum()
    }

    /// Evaluates the trail width ramp at normalized age `t` in `[0.0, 1.0]`.
    pub fn sample_width(&self, t: f32) -> f32 {
        let clamped = t.clamp(0.0, 1.0);
        self.start_width + (self.end_width - self.start_width) * clamped
    }

    /// Evaluates the trail color ramp at normalized age `t` in `[0.0, 1.0]`.
    pub fn sample_color(&self, t: f32) -> Vec4 {
        self.start_color.lerp(self.end_color, t.clamp(0.0, 1.0))
    }
}

/// UV mapping mode for a [`LineRendererComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LineTextureMode {
    /// Stretch the texture once over the entire polyline.
    #[default]
    Stretch,
    /// Tile the texture along world-space arc length.
    Tile,
    /// Map the texture independently onto each segment.
    DistributePerSegment,
}

/// Renders a polyline through an ordered list of control points.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineRendererComponent {
    /// Whether the line is rendered.
    pub enabled: bool,
    /// Ordered control points defining the line.
    pub positions: Vec<Vec3>,
    /// Whether the last point connects back to the first point.
    pub looped: bool,
    /// Whether `positions` are interpreted in world space instead of local space.
    pub use_world_space: bool,
    /// Line width at the start (`t = 0`).
    pub start_width: f32,
    /// Line width at the end (`t = 1`).
    pub end_width: f32,
    /// RGBA color at the start (`t = 0`).
    pub start_color: Vec4,
    /// RGBA color at the end (`t = 1`).
    pub end_color: Vec4,
    /// Extra vertices inserted to round corners.
    pub corner_vertices: u32,
    /// Extra vertices inserted to round end caps.
    pub cap_vertices: u32,
    /// Texture coordinate mapping mode.
    pub texture_mode: LineTextureMode,
    /// Optional material asset identifier.
    pub material_id: String,
}

impl Default for LineRendererComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            positions: Vec::new(),
            looped: false,
            use_world_space: true,
            start_width: 0.1,
            end_width: 0.1,
            start_color: Vec4::ONE,
            end_color: Vec4::ONE,
            corner_vertices: 0,
            cap_vertices: 0,
            texture_mode: LineTextureMode::Stretch,
            material_id: String::new(),
        }
    }
}

impl LineRendererComponent {
    /// Creates an empty line renderer with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the line's control points.
    pub fn set_positions(&mut self, positions: Vec<Vec3>) {
        self.positions = positions;
    }

    /// Appends a control point to the end of the line.
    pub fn push_position(&mut self, position: Vec3) {
        self.positions.push(position);
    }

    /// Removes all control points.
    pub fn clear(&mut self) {
        self.positions.clear();
    }

    /// Returns the number of rendered segments, accounting for `looped`.
    pub fn segment_count(&self) -> usize {
        if self.positions.len() < 2 {
            return 0;
        }
        if self.looped {
            self.positions.len()
        } else {
            self.positions.len() - 1
        }
    }

    /// Returns the total arc length of all segments.
    pub fn total_length(&self) -> f32 {
        let segments = self.segment_count();
        if segments == 0 {
            return 0.0;
        }
        let n = self.positions.len();
        (0..segments)
            .map(|i| self.positions[i].distance(self.positions[(i + 1) % n]))
            .sum()
    }

    /// Computes the axis-aligned bounding box `(min, max)` of the control points.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let first = *self.positions.first()?;
        let mut min = first;
        let mut max = first;
        for &p in &self.positions[1..] {
            min = min.min(p);
            max = max.max(p);
        }
        Some((min, max))
    }

    /// Samples a point along the polyline at normalized arc-length parameter `t` in `[0.0, 1.0]`.
    pub fn sample_point(&self, t: f32) -> Option<Vec3> {
        let first = *self.positions.first()?;
        let segments = self.segment_count();
        if segments == 0 {
            return Some(first);
        }
        let total = self.total_length();
        if total <= f32::EPSILON {
            return Some(first);
        }
        let target = t.clamp(0.0, 1.0) * total;
        let n = self.positions.len();
        let mut accumulated = 0.0;
        for i in 0..segments {
            let a = self.positions[i];
            let b = self.positions[(i + 1) % n];
            let seg_len = a.distance(b);
            if accumulated + seg_len >= target && seg_len > f32::EPSILON {
                let local_t = (target - accumulated) / seg_len;
                return Some(a.lerp(b, local_t));
            }
            accumulated += seg_len;
        }
        if self.looped {
            Some(first)
        } else {
            self.positions.last().copied()
        }
    }

    /// Evaluates the line width at normalized parameter `t` in `[0.0, 1.0]`.
    pub fn sample_width(&self, t: f32) -> f32 {
        let clamped = t.clamp(0.0, 1.0);
        self.start_width + (self.end_width - self.start_width) * clamped
    }

    /// Evaluates the line color at normalized parameter `t` in `[0.0, 1.0]`.
    pub fn sample_color(&self, t: f32) -> Vec4 {
        self.start_color.lerp(self.end_color, t.clamp(0.0, 1.0))
    }
}

/// Blending mode for a [`BeamEffectComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BeamBlendMode {
    /// Additive light-emitting blend.
    #[default]
    Additive,
    /// Standard alpha blend.
    Alpha,
    /// Soft screen blend.
    Screen,
}

/// Renders an energy, laser, or lightning beam between two endpoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeamEffectComponent {
    /// Whether the beam is active and rendered.
    pub enabled: bool,
    /// Beam origin point.
    pub start: Vec3,
    /// Beam termination point.
    pub end: Vec3,
    /// Outer beam width in world units.
    pub width: f32,
    /// Inner bright core width as a fraction of `width` in `[0.0, 1.0]`.
    pub core_width_ratio: f32,
    /// Outer glow RGBA color.
    pub color: Vec4,
    /// Inner core RGBA color.
    pub core_color: Vec4,
    /// Base emissive intensity multiplier.
    pub intensity: f32,
    /// Sinusoidal pulse frequency in cycles per second.
    pub pulse_speed: f32,
    /// Sinusoidal pulse modulation amplitude (relative to base intensity).
    pub pulse_amplitude: f32,
    /// Lateral noise displacement amplitude (useful for lightning/arcs).
    pub noise_amplitude: f32,
    /// Spatial frequency of lateral noise along the beam.
    pub noise_frequency: f32,
    /// UV scroll speed along the beam axis in cycles per second.
    pub uv_scroll_speed: f32,
    /// Number of longitudinal subdivisions for curved or noisy beams.
    pub subdivisions: u32,
    /// Blend mode used by the renderer.
    pub blend_mode: BeamBlendMode,
    /// Accumulated elapsed time in seconds.
    pub elapsed: f32,
    /// Accumulated UV scroll offset along the beam axis.
    pub uv_offset: f32,
}

impl Default for BeamEffectComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            start: Vec3::ZERO,
            end: Vec3::new(0.0, 0.0, 10.0),
            width: 0.2,
            core_width_ratio: 0.35,
            color: Vec4::new(0.2, 0.6, 1.0, 1.0),
            core_color: Vec4::ONE,
            intensity: 2.0,
            pulse_speed: 2.0,
            pulse_amplitude: 0.25,
            noise_amplitude: 0.0,
            noise_frequency: 1.0,
            uv_scroll_speed: 1.5,
            subdivisions: 8,
            blend_mode: BeamBlendMode::Additive,
            elapsed: 0.0,
            uv_offset: 0.0,
        }
    }
}

impl BeamEffectComponent {
    /// Creates a new beam between `start` and `end`.
    pub fn new(start: Vec3, end: Vec3) -> Self {
        Self {
            start,
            end,
            ..Self::default()
        }
    }

    /// Updates both endpoints of the beam.
    pub fn set_endpoints(&mut self, start: Vec3, end: Vec3) {
        self.start = start;
        self.end = end;
    }

    /// Advances beam animation state by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.enabled || dt <= 0.0 {
            return;
        }
        self.elapsed += dt;
        self.uv_offset = (self.uv_offset + self.uv_scroll_speed * dt).rem_euclid(1.0);
    }

    /// Returns the straight-line length of the beam.
    pub fn length(&self) -> f32 {
        self.start.distance(self.end)
    }

    /// Returns the unit direction vector from `start` to `end`, or `Vec3::Z` if degenerate.
    pub fn direction(&self) -> Vec3 {
        let delta = self.end - self.start;
        if delta.length_squared() > f32::EPSILON {
            delta.normalize()
        } else {
            Vec3::Z
        }
    }

    /// Returns the effective emissive intensity including pulse modulation.
    pub fn current_intensity(&self) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let wave = (self.elapsed * self.pulse_speed * TAU).sin();
        (self.intensity * (1.0 + wave * self.pulse_amplitude)).max(0.0)
    }

    /// Returns the inner core width in world units.
    pub fn core_width(&self) -> f32 {
        self.width.max(0.0) * self.core_width_ratio.clamp(0.0, 1.0)
    }

    /// Linearly samples a position along the beam axis at `t` in `[0.0, 1.0]`.
    pub fn sample_point(&self, t: f32) -> Vec3 {
        self.start.lerp(self.end, t.clamp(0.0, 1.0))
    }
}

/// An individual optical ghost/halo element belonging to a [`LensFlareComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FlareElement {
    /// Position along the axis from the light (`0.0`) through screen center (`1.0`) and beyond.
    pub offset: f32,
    /// Relative screen-space scale of this element.
    pub scale: f32,
    /// RGBA color tint for this element.
    pub color: Vec4,
    /// In-plane rotation in degrees.
    pub rotation_deg: f32,
    /// Index into the flare atlas/texture array.
    pub texture_slot: u32,
}

impl Default for FlareElement {
    fn default() -> Self {
        Self {
            offset: 0.0,
            scale: 1.0,
            color: Vec4::ONE,
            rotation_deg: 0.0,
            texture_slot: 0,
        }
    }
}

/// Renders screen-space optical lens flare ghosts and halos for bright light sources.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LensFlareComponent {
    /// Whether the flare effect is active.
    pub enabled: bool,
    /// Peak brightness multiplier.
    pub brightness: f32,
    /// Speed at which `current_visibility` approaches the target occlusion value.
    pub fade_speed: f32,
    /// World-space radius used for visibility/occlusion queries.
    pub occlusion_radius: f32,
    /// Whether to perform occlusion fading.
    pub use_occlusion: bool,
    /// Exponent controlling how sharply brightness falls off away from view center.
    pub angular_falloff: f32,
    /// Global color multiplier applied to all flare elements.
    pub color_tint: Vec4,
    /// Ordered list of ghost/halo elements.
    pub elements: Vec<FlareElement>,
    /// Smoothed occlusion visibility in `[0.0, 1.0]`.
    pub current_visibility: f32,
}

impl Default for LensFlareComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            brightness: 1.0,
            fade_speed: 6.0,
            occlusion_radius: 0.25,
            use_occlusion: true,
            angular_falloff: 2.0,
            color_tint: Vec4::ONE,
            elements: vec![
                FlareElement {
                    offset: 0.0,
                    scale: 1.0,
                    color: Vec4::ONE,
                    rotation_deg: 0.0,
                    texture_slot: 0,
                },
                FlareElement {
                    offset: 0.6,
                    scale: 0.35,
                    color: Vec4::new(0.8, 0.9, 1.0, 0.6),
                    rotation_deg: 0.0,
                    texture_slot: 1,
                },
                FlareElement {
                    offset: 1.4,
                    scale: 0.5,
                    color: Vec4::new(1.0, 0.85, 0.7, 0.4),
                    rotation_deg: 0.0,
                    texture_slot: 2,
                },
            ],
            current_visibility: 1.0,
        }
    }
}

impl LensFlareComponent {
    /// Creates a new lens flare with the given peak brightness.
    pub fn new(brightness: f32) -> Self {
        Self {
            brightness: brightness.max(0.0),
            ..Self::default()
        }
    }

    /// Adds a flare ghost/halo element.
    pub fn add_element(&mut self, element: FlareElement) {
        self.elements.push(element);
    }

    /// Smoothly moves `current_visibility` toward `target_visibility` over `dt` seconds.
    pub fn update_visibility(&mut self, target_visibility: f32, dt: f32) {
        let target = target_visibility.clamp(0.0, 1.0);
        if dt <= 0.0 {
            return;
        }
        let max_delta = self.fade_speed.max(0.0) * dt;
        let diff = target - self.current_visibility;
        if diff.abs() <= max_delta {
            self.current_visibility = target;
        } else {
            self.current_visibility += diff.signum() * max_delta;
        }
        self.current_visibility = self.current_visibility.clamp(0.0, 1.0);
    }

    /// Computes effective brightness given the cosine of the angle between the
    /// camera forward vector and the direction to the flare source.
    pub fn effective_brightness(&self, view_cos_angle: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let cos_clamped = view_cos_angle.clamp(0.0, 1.0);
        let angular = cos_clamped.powf(self.angular_falloff.max(0.0));
        let vis = if self.use_occlusion {
            self.current_visibility.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.brightness.max(0.0) * angular * vis
    }

    /// Projects a flare element into NDC screen space given the light's NDC position
    /// (where `(0.0, 0.0)` is the center of the viewport).
    pub fn compute_element_screen_pos(
        &self,
        light_ndc: Vec2,
        element_index: usize,
    ) -> Option<Vec2> {
        let element = self.elements.get(element_index)?;
        Some(light_ndc * (1.0 - element.offset))
    }
}

/// Bounding volume shape for a [`HeatDistortionComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DistortionShape {
    /// Spherical distortion field defined by `radius`.
    #[default]
    Sphere,
    /// Axis-aligned box defined by `box_extents` (half-extents).
    Box,
    /// Vertical cylinder centered at origin with `radius` and `box_extents.y` half-height.
    Cylinder,
    /// Rising cone expanding along `+Y`.
    Cone,
}

/// Applies screen-space refractive heat haze distortion within a local volume.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeatDistortionComponent {
    /// Whether distortion is active.
    pub enabled: bool,
    /// Volume shape defining where distortion is applied.
    pub shape: DistortionShape,
    /// Peak screen-space refraction intensity.
    pub strength: f32,
    /// Volume radius in world units (for sphere, cylinder, and cone shapes).
    pub radius: f32,
    /// Half-extents for box shape (or `y` half-height for cylinder/cone).
    pub box_extents: Vec3,
    /// UV scroll velocity of the distortion normal map.
    pub scroll_speed: Vec2,
    /// Tiling scale of the distortion noise texture.
    pub noise_scale: f32,
    /// Distance from camera at which distance fading begins.
    pub fade_start_distance: f32,
    /// Distance from camera at which distortion fades completely to zero.
    pub fade_end_distance: f32,
    /// Normalized heat intensity multiplier (e.g., `0.0` cool to `1.0` hot).
    pub temperature: f32,
    /// Current accumulated UV offset for scrolling noise.
    pub uv_offset: Vec2,
}

impl Default for HeatDistortionComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            shape: DistortionShape::Sphere,
            strength: 0.04,
            radius: 2.0,
            box_extents: Vec3::splat(1.5),
            scroll_speed: Vec2::new(0.1, 0.75),
            noise_scale: 1.5,
            fade_start_distance: 20.0,
            fade_end_distance: 50.0,
            temperature: 1.0,
            uv_offset: Vec2::ZERO,
        }
    }
}

impl HeatDistortionComponent {
    /// Creates a new spherical heat distortion volume.
    pub fn new(strength: f32, radius: f32) -> Self {
        Self {
            strength: strength.max(0.0),
            radius: radius.max(0.0),
            ..Self::default()
        }
    }

    /// Advances the noise UV scroll offset by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.enabled || dt <= 0.0 {
            return;
        }
        self.uv_offset = (self.uv_offset + self.scroll_speed * dt).rem_euclid(Vec2::ONE);
    }

    /// Computes camera-distance attenuation factor in `[0.0, 1.0]`.
    pub fn distance_attenuation(&self, distance: f32) -> f32 {
        if distance <= self.fade_start_distance {
            return 1.0;
        }
        if distance >= self.fade_end_distance {
            return 0.0;
        }
        let span = self.fade_end_distance - self.fade_start_distance;
        if span <= f32::EPSILON {
            return 0.0;
        }
        1.0 - ((distance - self.fade_start_distance) / span).clamp(0.0, 1.0)
    }

    /// Computes the effective distortion strength at `distance` from the camera.
    pub fn effective_strength(&self, distance: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        self.strength.max(0.0) * self.temperature.max(0.0) * self.distance_attenuation(distance)
    }

    /// Tests whether a local-space point lies inside the distortion volume.
    pub fn contains_local_point(&self, local_point: Vec3) -> bool {
        match self.shape {
            DistortionShape::Sphere => {
                let r = self.radius.max(0.0);
                local_point.length_squared() <= r * r
            }
            DistortionShape::Box => {
                let e = self.box_extents.max(Vec3::ZERO);
                local_point.x.abs() <= e.x
                    && local_point.y.abs() <= e.y
                    && local_point.z.abs() <= e.z
            }
            DistortionShape::Cylinder => {
                let r = self.radius.max(0.0);
                let half_h = self.box_extents.y.max(0.0);
                let radial_sq = local_point.x * local_point.x + local_point.z * local_point.z;
                local_point.y.abs() <= half_h && radial_sq <= r * r
            }
            DistortionShape::Cone => {
                let half_h = self.box_extents.y.max(0.0);
                if local_point.y.abs() > half_h || half_h <= f32::EPSILON {
                    return false;
                }
                let t = (local_point.y + half_h) / (2.0 * half_h);
                let r = self.radius.max(0.0) * t;
                let radial_sq = local_point.x * local_point.x + local_point.z * local_point.z;
                radial_sq <= r * r
            }
        }
    }
}

/// Intensity falloff curve for a [`HitFlashComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HitFlashCurve {
    /// Constant linear fade from peak to zero.
    Linear,
    /// Fast initial hold that eases smoothly toward zero.
    #[default]
    EaseOut,
    /// Full intensity until the duration ends.
    Step,
    /// Oscillates between peak and zero `pulse_count` times.
    Pulse,
}

/// Drives a brief emissive/albedo color flash when an entity takes damage or feedback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitFlashComponent {
    /// Whether the component responds to triggers and ticks.
    pub enabled: bool,
    /// Flash overlay color (RGBA).
    pub flash_color: Vec4,
    /// Total duration of a single flash in seconds.
    pub duration: f32,
    /// Maximum flash blend intensity.
    pub peak_intensity: f32,
    /// Falloff curve applied across the flash lifetime.
    pub curve: HitFlashCurve,
    /// Number of pulses used when `curve` is [`HitFlashCurve::Pulse`].
    pub pulse_count: u32,
    /// If `true`, re-triggering while active extends remaining time; otherwise resets.
    pub stack_on_retrigger: bool,
    /// Remaining flash time in seconds.
    pub remaining: f32,
    /// Whether a flash is currently playing.
    pub active: bool,
    /// Lifetime counter of how many times the flash has been triggered.
    pub trigger_count: u32,
}

impl Default for HitFlashComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            flash_color: Vec4::ONE,
            duration: 0.15,
            peak_intensity: 1.0,
            curve: HitFlashCurve::EaseOut,
            pulse_count: 2,
            stack_on_retrigger: false,
            remaining: 0.0,
            active: false,
            trigger_count: 0,
        }
    }
}

impl HitFlashComponent {
    /// Creates a new hit-flash component with the given color and duration.
    pub fn new(flash_color: Vec4, duration: f32) -> Self {
        Self {
            flash_color,
            duration: duration.max(0.0),
            ..Self::default()
        }
    }

    /// Triggers a flash using the component's configured color and duration.
    pub fn trigger(&mut self) {
        if !self.enabled || self.duration <= 0.0 {
            return;
        }
        if self.stack_on_retrigger && self.active {
            self.remaining += self.duration;
        } else {
            self.remaining = self.duration;
        }
        self.active = true;
        self.trigger_count = self.trigger_count.saturating_add(1);
    }

    /// Overrides the color and duration and immediately triggers a flash.
    pub fn trigger_with(&mut self, color: Vec4, duration: f32) {
        self.flash_color = color;
        self.duration = duration.max(0.0);
        self.trigger();
    }

    /// Immediately stops any active flash.
    pub fn cancel(&mut self) {
        self.remaining = 0.0;
        self.active = false;
    }

    /// Advances the active flash timer by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.active || dt <= 0.0 {
            return;
        }
        self.remaining -= dt;
        if self.remaining <= 0.0 {
            self.remaining = 0.0;
            self.active = false;
        }
    }

    /// Returns `true` if a flash is currently in progress.
    pub fn is_active(&self) -> bool {
        self.enabled && self.active && self.remaining > 0.0
    }

    /// Returns normalized progress in `[0.0, 1.0]` (`0.0` at trigger, `1.0` when done).
    pub fn progress(&self) -> f32 {
        if !self.is_active() || self.duration <= 0.0 {
            return 1.0;
        }
        (1.0 - (self.remaining / self.duration)).clamp(0.0, 1.0)
    }

    /// Evaluates the current flash intensity according to `curve`.
    pub fn current_intensity(&self) -> f32 {
        if !self.is_active() {
            return 0.0;
        }
        let p = self.progress();
        let factor = match self.curve {
            HitFlashCurve::Linear => 1.0 - p,
            HitFlashCurve::EaseOut => (1.0 - p) * (1.0 - p),
            HitFlashCurve::Step => 1.0,
            HitFlashCurve::Pulse => {
                let cycles = self.pulse_count.max(1) as f32;
                (p * cycles * TAU).cos().mul_add(0.5, 0.5)
            }
        };
        (self.peak_intensity.max(0.0) * factor).max(0.0)
    }

    /// Returns the flash color with alpha scaled by the current intensity.
    pub fn current_blend_color(&self) -> Vec4 {
        let intensity = self.current_intensity();
        Vec4::new(
            self.flash_color.x,
            self.flash_color.y,
            self.flash_color.z,
            (self.flash_color.w * intensity).clamp(0.0, 1.0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn trail_renderer_emit_tick_and_expire() {
        let mut trail = TrailRendererComponent::new(1.0, 0.5, 0.0);
        trail.min_vertex_distance = 0.5;
        trail.max_nodes = 3;

        assert!(trail.emit_point(Vec3::ZERO));
        assert!(!trail.emit_point(Vec3::new(0.2, 0.0, 0.0)));
        assert!(trail.emit_point(Vec3::new(1.0, 0.0, 0.0)));
        assert!(trail.emit_point(Vec3::new(2.0, 0.0, 0.0)));
        assert_eq!(trail.node_count(), 3);
        assert!(approx(trail.total_length(), 2.0));

        // Exceed max_nodes drops oldest node.
        assert!(trail.emit_point(Vec3::new(3.0, 0.0, 0.0)));
        assert_eq!(trail.node_count(), 3);
        assert_eq!(trail.nodes[0].position, Vec3::new(1.0, 0.0, 0.0));

        trail.tick(0.5);
        assert!(approx(trail.nodes[0].width, 0.25));
        assert!(approx(trail.nodes[0].color.w, 0.5));

        trail.tick(0.6);
        assert_eq!(trail.node_count(), 0);
        assert!(approx(trail.sample_width(0.5), 0.25));
        assert!(approx(trail.sample_color(1.0).w, 0.0));
    }

    #[test]
    fn line_renderer_segments_bounds_and_sampling() {
        let mut line = LineRendererComponent::new();
        line.set_positions(vec![
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
        ]);
        assert_eq!(line.segment_count(), 2);
        assert!(approx(line.total_length(), 4.0));
        assert_eq!(line.bounds(), Some((Vec3::ZERO, Vec3::new(2.0, 2.0, 0.0))));
        let mid = line.sample_point(0.5).unwrap();
        assert!(mid.distance(Vec3::new(2.0, 0.0, 0.0)) < 1e-4);

        line.looped = true;
        assert_eq!(line.segment_count(), 3);
        assert!(approx(line.total_length(), 4.0 + 8.0_f32.sqrt()));
    }

    #[test]
    fn beam_effect_animation_and_geometry() {
        let mut beam = BeamEffectComponent::new(Vec3::ZERO, Vec3::new(0.0, 0.0, 5.0));
        beam.pulse_speed = 1.0;
        beam.pulse_amplitude = 0.5;
        beam.intensity = 2.0;

        assert!(approx(beam.length(), 5.0));
        assert_eq!(beam.direction(), Vec3::Z);
        assert!(approx(
            beam.core_width(),
            beam.width * beam.core_width_ratio
        ));
        assert_eq!(beam.sample_point(0.4), Vec3::new(0.0, 0.0, 2.0));

        // At quarter cycle sin(pi/2) = 1.0 => intensity = 2.0 * (1 + 0.5) = 3.0.
        beam.tick(0.25);
        assert!(approx(beam.current_intensity(), 3.0));
        assert!(beam.uv_offset > 0.0 && beam.uv_offset < 1.0);
    }

    #[test]
    fn lens_flare_visibility_and_projection() {
        let mut flare = LensFlareComponent::new(2.0);
        flare.fade_speed = 2.0;
        flare.current_visibility = 1.0;
        flare.angular_falloff = 2.0;

        flare.update_visibility(0.0, 0.25);
        assert!(approx(flare.current_visibility, 0.5));
        assert!(approx(flare.effective_brightness(1.0), 1.0));
        assert!(approx(flare.effective_brightness(0.5), 0.25));

        let pos = flare
            .compute_element_screen_pos(Vec2::new(0.5, 0.5), 1)
            .unwrap();
        assert!(pos.distance(Vec2::new(0.2, 0.2)) < 1e-4);
        assert!(flare.compute_element_screen_pos(Vec2::ZERO, 99).is_none());
    }

    #[test]
    fn heat_distortion_attenuation_and_shapes() {
        let mut heat = HeatDistortionComponent::new(0.1, 2.0);
        heat.fade_start_distance = 10.0;
        heat.fade_end_distance = 20.0;

        assert!(approx(heat.distance_attenuation(5.0), 1.0));
        assert!(approx(heat.distance_attenuation(15.0), 0.5));
        assert!(approx(heat.distance_attenuation(25.0), 0.0));
        assert!(approx(heat.effective_strength(15.0), 0.05));

        assert!(heat.contains_local_point(Vec3::new(1.0, 1.0, 1.0)));
        assert!(!heat.contains_local_point(Vec3::new(3.0, 0.0, 0.0)));

        heat.shape = DistortionShape::Box;
        heat.box_extents = Vec3::new(1.0, 2.0, 3.0);
        assert!(heat.contains_local_point(Vec3::new(0.5, 1.5, 2.5)));
        assert!(!heat.contains_local_point(Vec3::new(1.5, 0.0, 0.0)));

        heat.tick(0.5);
        assert!(heat.uv_offset.x >= 0.0 && heat.uv_offset.y >= 0.0);
    }

    #[test]
    fn hit_flash_curves_and_lifecycle() {
        let mut flash = HitFlashComponent::new(Vec4::new(1.0, 0.2, 0.2, 1.0), 0.4);
        flash.curve = HitFlashCurve::Linear;

        assert!(!flash.is_active());
        assert!(approx(flash.current_intensity(), 0.0));

        flash.trigger();
        assert!(flash.is_active());
        assert_eq!(flash.trigger_count, 1);
        assert!(approx(flash.current_intensity(), 1.0));

        flash.tick(0.2);
        assert!(approx(flash.progress(), 0.5));
        assert!(approx(flash.current_intensity(), 0.5));
        assert!(approx(flash.current_blend_color().w, 0.5));

        flash.tick(0.3);
        assert!(!flash.is_active());
        assert!(approx(flash.current_intensity(), 0.0));
    }

    #[test]
    fn all_components_serde_roundtrip() {
        let trail_json = serde_json::to_string(&TrailRendererComponent::default()).unwrap();
        let _: TrailRendererComponent = serde_json::from_str(&trail_json).unwrap();

        let line_json = serde_json::to_string(&LineRendererComponent::default()).unwrap();
        let _: LineRendererComponent = serde_json::from_str(&line_json).unwrap();

        let beam_json = serde_json::to_string(&BeamEffectComponent::default()).unwrap();
        let _: BeamEffectComponent = serde_json::from_str(&beam_json).unwrap();

        let flare_json = serde_json::to_string(&LensFlareComponent::default()).unwrap();
        let _: LensFlareComponent = serde_json::from_str(&flare_json).unwrap();

        let heat_json = serde_json::to_string(&HeatDistortionComponent::default()).unwrap();
        let _: HeatDistortionComponent = serde_json::from_str(&heat_json).unwrap();

        let flash_json = serde_json::to_string(&HitFlashComponent::default()).unwrap();
        let _: HitFlashComponent = serde_json::from_str(&flash_json).unwrap();
    }
}
