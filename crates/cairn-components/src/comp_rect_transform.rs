//! 2D UI layout transform component using anchor-relative positioning.
//!
//! Coordinates follow a bottom-left origin `(0.0, 0.0)` to top-right `(1.0, 1.0)`
//! convention for normalized anchors and pivots (matching Y-up 2D/UI layouts).

use std::fmt;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Axis-aligned 2D rectangle defined by minimum and maximum corners.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect2D {
    /// Bottom-left corner.
    pub min: Vec2,
    /// Top-right corner.
    pub max: Vec2,
}

impl Rect2D {
    /// Creates a new rectangle from minimum and maximum corners.
    pub const fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    /// Creates a rectangle from its bottom-left corner and size.
    pub fn from_pos_size(min: Vec2, size: Vec2) -> Self {
        Self {
            min,
            max: min + size,
        }
    }

    /// Creates a rectangle centered at `center` with the given `size`.
    pub fn from_center_size(center: Vec2, size: Vec2) -> Self {
        let half = size * 0.5;
        Self {
            min: center - half,
            max: center + half,
        }
    }

    /// Returns the size (`max - min`) of the rectangle.
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }

    /// Returns the horizontal extent (`max.x - min.x`).
    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    /// Returns the vertical extent (`max.y - min.y`).
    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    /// Returns the center point of the rectangle.
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Evaluates a normalized coordinate `t` in `[0, 1]^2` inside this rectangle.
    pub fn normalized_point(&self, t: Vec2) -> Vec2 {
        self.min + self.size() * t
    }

    /// Returns `true` if `point` lies inside or on the boundary of this rectangle.
    pub fn contains(&self, point: Vec2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    /// Returns `true` if `min <= max` on both axes.
    pub fn is_valid(&self) -> bool {
        self.max.x >= self.min.x && self.max.y >= self.min.y
    }

    /// Returns a copy with `min` and `max` ordered per axis.
    pub fn normalized(&self) -> Self {
        Self {
            min: self.min.min(self.max),
            max: self.min.max(self.max),
        }
    }

    /// Shrinks the rectangle inward by the given margins.
    pub fn inset(&self, left: f32, bottom: f32, right: f32, top: f32) -> Self {
        Self {
            min: self.min + Vec2::new(left, bottom),
            max: self.max - Vec2::new(right, top),
        }
    }

    /// Expands the rectangle outward on both sides by `margin`.
    pub fn expand(&self, margin: Vec2) -> Self {
        Self {
            min: self.min - margin,
            max: self.max + margin,
        }
    }

    /// Returns the four corners in counter-clockwise order starting at `min`.
    pub fn corners(&self) -> [Vec2; 4] {
        [
            self.min,
            Vec2::new(self.max.x, self.min.y),
            self.max,
            Vec2::new(self.min.x, self.max.y),
        ]
    }
}

/// Common anchor presets for [`RectTransformComponent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AnchorPreset {
    /// Fixed to top-left `(0, 1)`.
    TopLeft,
    /// Fixed to top-center `(0.5, 1)`.
    TopCenter,
    /// Fixed to top-right `(1, 1)`.
    TopRight,
    /// Fixed to middle-left `(0, 0.5)`.
    MiddleLeft,
    /// Fixed to center `(0.5, 0.5)`.
    #[default]
    Center,
    /// Fixed to middle-right `(1, 0.5)`.
    MiddleRight,
    /// Fixed to bottom-left `(0, 0)`.
    BottomLeft,
    /// Fixed to bottom-center `(0.5, 0)`.
    BottomCenter,
    /// Fixed to bottom-right `(1, 0)`.
    BottomRight,
    /// Stretches horizontally along the top edge.
    StretchHorizontalTop,
    /// Stretches horizontally along the vertical center.
    StretchHorizontalCenter,
    /// Stretches horizontally along the bottom edge.
    StretchHorizontalBottom,
    /// Stretches vertically along the left edge.
    StretchVerticalLeft,
    /// Stretches vertically along the horizontal center.
    StretchVerticalCenter,
    /// Stretches vertically along the right edge.
    StretchVerticalRight,
    /// Stretches to fill the entire parent rectangle.
    StretchAll,
}

impl AnchorPreset {
    /// Returns the `(anchor_min, anchor_max)` pair for this preset.
    pub const fn anchors(self) -> (Vec2, Vec2) {
        match self {
            Self::TopLeft => (Vec2::new(0.0, 1.0), Vec2::new(0.0, 1.0)),
            Self::TopCenter => (Vec2::new(0.5, 1.0), Vec2::new(0.5, 1.0)),
            Self::TopRight => (Vec2::new(1.0, 1.0), Vec2::new(1.0, 1.0)),
            Self::MiddleLeft => (Vec2::new(0.0, 0.5), Vec2::new(0.0, 0.5)),
            Self::Center => (Vec2::new(0.5, 0.5), Vec2::new(0.5, 0.5)),
            Self::MiddleRight => (Vec2::new(1.0, 0.5), Vec2::new(1.0, 0.5)),
            Self::BottomLeft => (Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)),
            Self::BottomCenter => (Vec2::new(0.5, 0.0), Vec2::new(0.5, 0.0)),
            Self::BottomRight => (Vec2::new(1.0, 0.0), Vec2::new(1.0, 0.0)),
            Self::StretchHorizontalTop => (Vec2::new(0.0, 1.0), Vec2::new(1.0, 1.0)),
            Self::StretchHorizontalCenter => (Vec2::new(0.0, 0.5), Vec2::new(1.0, 0.5)),
            Self::StretchHorizontalBottom => (Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)),
            Self::StretchVerticalLeft => (Vec2::new(0.0, 0.0), Vec2::new(0.0, 1.0)),
            Self::StretchVerticalCenter => (Vec2::new(0.5, 0.0), Vec2::new(0.5, 1.0)),
            Self::StretchVerticalRight => (Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0)),
            Self::StretchAll => (Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)),
        }
    }
}

/// Resolved layout data for a [`RectTransformComponent`] within a parent rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ResolvedRect {
    /// Unrotated, unscaled layout rectangle in parent space.
    pub rect: Rect2D,
    /// World/parent-space position of the pivot point.
    pub pivot_position: Vec2,
    /// Parent-space position of `anchor_min`.
    pub anchor_min_pos: Vec2,
    /// Parent-space position of `anchor_max`.
    pub anchor_max_pos: Vec2,
    /// Z rotation in radians around `pivot_position`.
    pub rotation: f32,
    /// Scale applied around `pivot_position`.
    pub scale: Vec2,
}

impl ResolvedRect {
    /// Transforms a point from parent-space unrotated coordinates into parent space
    /// with `scale` and `rotation` applied around `pivot_position`.
    pub fn apply_pivot_transform(&self, point: Vec2) -> Vec2 {
        let local = (point - self.pivot_position) * self.scale;
        let (sin, cos) = self.rotation.sin_cos();
        let rotated = Vec2::new(local.x * cos - local.y * sin, local.x * sin + local.y * cos);
        self.pivot_position + rotated
    }

    /// Inverts [`Self::apply_pivot_transform`], returning `None` if either scale
    /// component is zero or nearly zero.
    pub fn inverse_pivot_transform(&self, point: Vec2) -> Option<Vec2> {
        if self.scale.x.abs() <= f32::EPSILON || self.scale.y.abs() <= f32::EPSILON {
            return None;
        }
        let rel = point - self.pivot_position;
        let (sin, cos) = (-self.rotation).sin_cos();
        let unrotated = Vec2::new(rel.x * cos - rel.y * sin, rel.x * sin + rel.y * cos);
        Some(self.pivot_position + unrotated / self.scale)
    }

    /// Returns the four corners of `rect` with `scale` and `rotation` applied.
    pub fn transformed_corners(&self) -> [Vec2; 4] {
        self.rect.corners().map(|c| self.apply_pivot_transform(c))
    }

    /// Returns the axis-aligned bounding rectangle enclosing [`Self::transformed_corners`].
    pub fn transformed_bounds(&self) -> Rect2D {
        let corners = self.transformed_corners();
        let mut min = corners[0];
        let mut max = corners[0];
        for c in &corners[1..] {
            min = min.min(*c);
            max = max.max(*c);
        }
        Rect2D::new(min, max)
    }
}

/// Errors returned by [`solve_hierarchy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RectLayoutError {
    /// A node references a parent index outside `0..nodes.len()`.
    InvalidParentIndex {
        /// Index of the node with the bad parent reference.
        node: usize,
        /// Out-of-bounds parent index.
        parent: usize,
    },
    /// A cycle was detected while walking parent links.
    CycleDetected {
        /// A node index participating in the cycle.
        node: usize,
    },
}

impl fmt::Display for RectLayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParentIndex { node, parent } => {
                write!(
                    f,
                    "rect node {node} references invalid parent index {parent}"
                )
            }
            Self::CycleDetected { node } => {
                write!(f, "cycle detected in rect hierarchy involving node {node}")
            }
        }
    }
}

impl std::error::Error for RectLayoutError {}

/// Anchor-relative 2D layout component for UI elements.
///
/// The resolved rectangle against a `parent: Rect2D` is computed as:
/// - `offset_min = anchored_position - size_delta * pivot`
/// - `offset_max = anchored_position + size_delta * (Vec2::ONE - pivot)`
/// - `min = parent.normalized_point(anchor_min) + offset_min`
/// - `max = parent.normalized_point(anchor_max) + offset_max`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RectTransformComponent {
    /// Normalized bottom-left anchor point within the parent rectangle.
    pub anchor_min: Vec2,
    /// Normalized top-right anchor point within the parent rectangle.
    pub anchor_max: Vec2,
    /// Normalized pivot point within this rectangle.
    pub pivot: Vec2,
    /// Offset of the pivot point relative to the anchor reference point.
    pub anchored_position: Vec2,
    /// Size delta added to the anchored span `(anchor_max - anchor_min) * parent.size()`.
    pub size_delta: Vec2,
    /// Local Z rotation in radians around the pivot.
    pub rotation: f32,
    /// Local scale around the pivot.
    pub scale: Vec2,
    /// Whether this component is active.
    pub enabled: bool,
}

impl Default for RectTransformComponent {
    fn default() -> Self {
        Self {
            anchor_min: Vec2::splat(0.5),
            anchor_max: Vec2::splat(0.5),
            pivot: Vec2::splat(0.5),
            anchored_position: Vec2::ZERO,
            size_delta: Vec2::new(100.0, 100.0),
            rotation: 0.0,
            scale: Vec2::ONE,
            enabled: true,
        }
    }
}

impl RectTransformComponent {
    /// Creates a new [`RectTransformComponent`] with default centered 100x100 settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets `anchor_min` and `anchor_max` and returns `self`.
    pub fn with_anchors(mut self, anchor_min: Vec2, anchor_max: Vec2) -> Self {
        self.anchor_min = anchor_min;
        self.anchor_max = anchor_max;
        self
    }

    /// Applies an [`AnchorPreset`] and returns `self`.
    pub fn with_anchor_preset(mut self, preset: AnchorPreset) -> Self {
        self.set_anchor_preset(preset);
        self
    }

    /// Sets `pivot` and returns `self`.
    pub fn with_pivot(mut self, pivot: Vec2) -> Self {
        self.pivot = pivot;
        self
    }

    /// Sets `anchored_position` and returns `self`.
    pub fn with_anchored_position(mut self, pos: Vec2) -> Self {
        self.anchored_position = pos;
        self
    }

    /// Sets `size_delta` and returns `self`.
    pub fn with_size_delta(mut self, size_delta: Vec2) -> Self {
        self.size_delta = size_delta;
        self
    }

    /// Sets offsets relative to the anchor corners and returns `self`.
    pub fn with_offsets(mut self, offset_min: Vec2, offset_max: Vec2) -> Self {
        self.set_offsets(offset_min, offset_max);
        self
    }

    /// Sets `rotation` (in radians) and returns `self`.
    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = radians;
        self
    }

    /// Sets `scale` and returns `self`.
    pub fn with_scale(mut self, scale: Vec2) -> Self {
        self.scale = scale;
        self
    }

    /// Applies an [`AnchorPreset`] to `anchor_min` and `anchor_max`.
    pub fn set_anchor_preset(&mut self, preset: AnchorPreset) {
        let (min, max) = preset.anchors();
        self.anchor_min = min;
        self.anchor_max = max;
    }

    /// Returns the offset from `anchor_min` to the resolved `min` corner.
    pub fn offset_min(&self) -> Vec2 {
        self.anchored_position - self.size_delta * self.pivot
    }

    /// Returns the offset from `anchor_max` to the resolved `max` corner.
    pub fn offset_max(&self) -> Vec2 {
        self.anchored_position + self.size_delta * (Vec2::ONE - self.pivot)
    }

    /// Updates `size_delta` and `anchored_position` from explicit anchor corner offsets.
    pub fn set_offsets(&mut self, offset_min: Vec2, offset_max: Vec2) {
        self.size_delta = offset_max - offset_min;
        self.anchored_position = offset_min + self.size_delta * self.pivot;
    }

    /// Sets inset margins from the anchor rectangle edges (`left`, `bottom`, `right`, `top`).
    pub fn set_inset_margins(&mut self, left: f32, bottom: f32, right: f32, top: f32) {
        self.set_offsets(Vec2::new(left, bottom), Vec2::new(-right, -top));
    }

    /// Adjusts `size_delta` so the resolved rectangle has the given `size` inside `parent`.
    pub fn set_size_with_parent(&mut self, size: Vec2, parent: Rect2D) {
        let anchor_span = (self.anchor_max - self.anchor_min) * parent.size();
        self.size_delta = size - anchor_span;
    }

    /// Returns `true` if the anchors span a non-zero horizontal range.
    pub fn is_stretched_x(&self) -> bool {
        (self.anchor_max.x - self.anchor_min.x).abs() > f32::EPSILON
    }

    /// Returns `true` if the anchors span a non-zero vertical range.
    pub fn is_stretched_y(&self) -> bool {
        (self.anchor_max.y - self.anchor_min.y).abs() > f32::EPSILON
    }

    /// Normalizes anchor ordering (`anchor_min <= anchor_max`) and replaces non-finite
    /// values with finite defaults.
    pub fn sanitize(&mut self) {
        let fix_vec = |v: Vec2, fallback: Vec2| {
            Vec2::new(
                if v.x.is_finite() { v.x } else { fallback.x },
                if v.y.is_finite() { v.y } else { fallback.y },
            )
        };
        let a_min = fix_vec(self.anchor_min, Vec2::splat(0.5));
        let a_max = fix_vec(self.anchor_max, Vec2::splat(0.5));
        self.anchor_min = a_min.min(a_max);
        self.anchor_max = a_min.max(a_max);
        self.pivot = fix_vec(self.pivot, Vec2::splat(0.5));
        self.anchored_position = fix_vec(self.anchored_position, Vec2::ZERO);
        self.size_delta = fix_vec(self.size_delta, Vec2::ZERO);
        self.rotation = if self.rotation.is_finite() {
            self.rotation
        } else {
            0.0
        };
        self.scale = fix_vec(self.scale, Vec2::ONE);
    }

    /// Solves the unrotated, unscaled layout rectangle against `parent`.
    pub fn resolve(&self, parent: Rect2D) -> Rect2D {
        let anchor_min_pos = parent.normalized_point(self.anchor_min);
        let anchor_max_pos = parent.normalized_point(self.anchor_max);
        Rect2D::new(
            anchor_min_pos + self.offset_min(),
            anchor_max_pos + self.offset_max(),
        )
    }

    /// Returns the pivot position in parent space.
    pub fn pivot_position(&self, parent: Rect2D) -> Vec2 {
        let rect = self.resolve(parent);
        rect.normalized_point(self.pivot)
    }

    /// Solves the full layout result including anchor points, pivot position, rotation, and scale.
    pub fn resolve_layout(&self, parent: Rect2D) -> ResolvedRect {
        let anchor_min_pos = parent.normalized_point(self.anchor_min);
        let anchor_max_pos = parent.normalized_point(self.anchor_max);
        let rect = Rect2D::new(
            anchor_min_pos + self.offset_min(),
            anchor_max_pos + self.offset_max(),
        );
        let pivot_position = rect.normalized_point(self.pivot);
        ResolvedRect {
            rect,
            pivot_position,
            anchor_min_pos,
            anchor_max_pos,
            rotation: self.rotation,
            scale: self.scale,
        }
    }
}

/// Solves an entire hierarchy of `(parent_index, transform)` entries relative to `root_rect`.
///
/// Entries may appear in any order. Root entries use `None` as their parent index.
/// Returns [`RectLayoutError::InvalidParentIndex`] if a parent index is out of bounds,
/// or [`RectLayoutError::CycleDetected`] if parent links form a cycle.
pub fn solve_hierarchy(
    root_rect: Rect2D,
    nodes: &[(Option<usize>, &RectTransformComponent)],
) -> Result<Vec<Rect2D>, RectLayoutError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum State {
        Unvisited,
        Visiting,
        Resolved,
    }

    fn resolve_index(
        idx: usize,
        root_rect: Rect2D,
        nodes: &[(Option<usize>, &RectTransformComponent)],
        states: &mut [State],
        out: &mut [Rect2D],
    ) -> Result<Rect2D, RectLayoutError> {
        match states[idx] {
            State::Resolved => return Ok(out[idx]),
            State::Visiting => return Err(RectLayoutError::CycleDetected { node: idx }),
            State::Unvisited => {}
        }

        states[idx] = State::Visiting;
        let (parent_idx, transform) = nodes[idx];
        let parent_rect = match parent_idx {
            None => root_rect,
            Some(p) if p >= nodes.len() => {
                return Err(RectLayoutError::InvalidParentIndex {
                    node: idx,
                    parent: p,
                });
            }
            Some(p) => resolve_index(p, root_rect, nodes, states, out)?,
        };

        let resolved = transform.resolve(parent_rect);
        out[idx] = resolved;
        states[idx] = State::Resolved;
        Ok(resolved)
    }

    let len = nodes.len();
    let mut states = vec![State::Unvisited; len];
    let mut out = vec![Rect2D::default(); len];

    for i in 0..len {
        if states[i] == State::Unvisited {
            resolve_index(i, root_rect, nodes, &mut states, &mut out)?;
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    fn approx_eq(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    fn approx_vec2(a: Vec2, b: Vec2) {
        assert!(approx_eq(a.x, b.x), "x mismatch: {a:?} vs {b:?}");
        assert!(approx_eq(a.y, b.y), "y mismatch: {a:?} vs {b:?}");
    }

    fn approx_rect(a: Rect2D, b: Rect2D) {
        approx_vec2(a.min, b.min);
        approx_vec2(a.max, b.max);
    }

    #[test]
    fn default_centered_rect_resolves_correctly() {
        let parent = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(800.0, 600.0));
        let comp = RectTransformComponent::default();

        let rect = comp.resolve(parent);
        approx_rect(
            rect,
            Rect2D::new(Vec2::new(350.0, 250.0), Vec2::new(450.0, 350.0)),
        );
        approx_vec2(comp.pivot_position(parent), Vec2::new(400.0, 300.0));
        assert!(!comp.is_stretched_x());
        assert!(!comp.is_stretched_y());
    }

    #[test]
    fn fixed_anchor_with_custom_pivot_and_position() {
        let parent = Rect2D::from_pos_size(Vec2::new(100.0, 50.0), Vec2::new(400.0, 300.0));
        let comp = RectTransformComponent::new()
            .with_anchor_preset(AnchorPreset::TopLeft)
            .with_pivot(Vec2::new(0.0, 1.0))
            .with_anchored_position(Vec2::new(20.0, -10.0))
            .with_size_delta(Vec2::new(120.0, 40.0));

        // Top-left of parent is (100, 350); pivot at (120, 340).
        let rect = comp.resolve(parent);
        approx_rect(
            rect,
            Rect2D::new(Vec2::new(120.0, 300.0), Vec2::new(240.0, 340.0)),
        );
        approx_vec2(comp.pivot_position(parent), Vec2::new(120.0, 340.0));
    }

    #[test]
    fn stretch_all_with_inset_margins() {
        let parent = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(1000.0, 500.0));
        let mut comp = RectTransformComponent::new().with_anchor_preset(AnchorPreset::StretchAll);
        comp.set_inset_margins(10.0, 20.0, 30.0, 40.0);

        let rect = comp.resolve(parent);
        approx_rect(
            rect,
            Rect2D::new(Vec2::new(10.0, 20.0), Vec2::new(970.0, 460.0)),
        );
        approx_vec2(comp.offset_min(), Vec2::new(10.0, 20.0));
        approx_vec2(comp.offset_max(), Vec2::new(-30.0, -40.0));
        assert!(comp.is_stretched_x());
        assert!(comp.is_stretched_y());
    }

    #[test]
    fn offsets_round_trip_with_arbitrary_pivot() {
        let mut comp = RectTransformComponent::new()
            .with_anchor_preset(AnchorPreset::StretchAll)
            .with_pivot(Vec2::new(0.25, 0.75));
        let off_min = Vec2::new(12.0, 8.0);
        let off_max = Vec2::new(-18.0, -24.0);
        comp.set_offsets(off_min, off_max);

        approx_vec2(comp.offset_min(), off_min);
        approx_vec2(comp.offset_max(), off_max);
    }

    #[test]
    fn set_size_with_parent_handles_stretched_anchors() {
        let parent = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(800.0, 600.0));
        let mut comp = RectTransformComponent::new()
            .with_anchor_preset(AnchorPreset::StretchHorizontalTop)
            .with_pivot(Vec2::new(0.5, 1.0));
        comp.set_size_with_parent(Vec2::new(600.0, 80.0), parent);

        let rect = comp.resolve(parent);
        approx_vec2(rect.size(), Vec2::new(600.0, 80.0));
    }

    #[test]
    fn rotated_and_scaled_resolved_rect_transforms() {
        let parent = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(200.0, 200.0));
        let comp = RectTransformComponent::new()
            .with_size_delta(Vec2::new(100.0, 40.0))
            .with_rotation(FRAC_PI_2)
            .with_scale(Vec2::new(2.0, 1.0));

        let resolved = comp.resolve_layout(parent);
        let p = Vec2::new(150.0, 100.0); // +50 on X from pivot (100, 100)
        let tp = resolved.apply_pivot_transform(p);
        // Scaled to +100 on X, rotated +90 deg -> +100 on Y from pivot.
        approx_vec2(tp, Vec2::new(100.0, 200.0));

        let back = resolved.inverse_pivot_transform(tp).unwrap();
        approx_vec2(back, p);

        let bounds = resolved.transformed_bounds();
        approx_vec2(bounds.size(), Vec2::new(40.0, 200.0));
    }

    #[test]
    fn inverse_pivot_transform_returns_none_on_zero_scale() {
        let parent = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(100.0, 100.0));
        let comp = RectTransformComponent::new().with_scale(Vec2::new(0.0, 1.0));
        let resolved = comp.resolve_layout(parent);
        assert!(resolved.inverse_pivot_transform(Vec2::ZERO).is_none());
    }

    #[test]
    fn solve_hierarchy_handles_out_of_order_parents() {
        let root = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(1000.0, 800.0));
        let mut panel = RectTransformComponent::new().with_anchor_preset(AnchorPreset::StretchAll);
        panel.set_inset_margins(50.0, 50.0, 50.0, 50.0);
        let button = RectTransformComponent::new()
            .with_anchor_preset(AnchorPreset::BottomRight)
            .with_pivot(Vec2::new(1.0, 0.0))
            .with_anchored_position(Vec2::new(-10.0, 10.0))
            .with_size_delta(Vec2::new(120.0, 40.0));

        // Child listed before parent.
        let nodes = vec![(Some(1), &button), (None, &panel)];
        let solved = solve_hierarchy(root, &nodes).unwrap();

        approx_rect(
            solved[1],
            Rect2D::new(Vec2::new(50.0, 50.0), Vec2::new(950.0, 750.0)),
        );
        approx_rect(
            solved[0],
            Rect2D::new(Vec2::new(820.0, 60.0), Vec2::new(940.0, 100.0)),
        );
    }

    #[test]
    fn solve_hierarchy_detects_cycles_and_invalid_parents() {
        let root = Rect2D::from_pos_size(Vec2::ZERO, Vec2::new(100.0, 100.0));
        let comp = RectTransformComponent::default();

        let bad_parent = vec![(Some(5), &comp)];
        assert_eq!(
            solve_hierarchy(root, &bad_parent),
            Err(RectLayoutError::InvalidParentIndex { node: 0, parent: 5 })
        );

        let cycle = vec![(Some(1), &comp), (Some(0), &comp)];
        assert!(matches!(
            solve_hierarchy(root, &cycle),
            Err(RectLayoutError::CycleDetected { .. })
        ));
    }

    #[test]
    fn sanitize_orders_anchors_and_replaces_non_finite() {
        let mut comp = RectTransformComponent {
            anchor_min: Vec2::new(0.8, 0.9),
            anchor_max: Vec2::new(0.2, 0.1),
            pivot: Vec2::new(f32::NAN, 0.5),
            anchored_position: Vec2::new(f32::INFINITY, 10.0),
            size_delta: Vec2::new(50.0, f32::NEG_INFINITY),
            rotation: f32::NAN,
            scale: Vec2::new(f32::NAN, 2.0),
            enabled: true,
        };
        comp.sanitize();

        approx_vec2(comp.anchor_min, Vec2::new(0.2, 0.1));
        approx_vec2(comp.anchor_max, Vec2::new(0.8, 0.9));
        approx_vec2(comp.pivot, Vec2::new(0.5, 0.5));
        approx_vec2(comp.anchored_position, Vec2::new(0.0, 10.0));
        approx_vec2(comp.size_delta, Vec2::new(50.0, 0.0));
        assert_eq!(comp.rotation, 0.0);
        approx_vec2(comp.scale, Vec2::new(1.0, 2.0));
    }

    #[test]
    fn rect2d_helpers_and_edge_cases() {
        let r = Rect2D::new(Vec2::new(10.0, 20.0), Vec2::new(5.0, 0.0));
        assert!(!r.is_valid());
        let n = r.normalized();
        assert!(n.is_valid());
        approx_rect(n, Rect2D::new(Vec2::new(5.0, 0.0), Vec2::new(10.0, 20.0)));
        assert!(n.contains(Vec2::new(7.5, 10.0)));
        assert!(!n.contains(Vec2::new(11.0, 10.0)));

        let expanded = n.expand(Vec2::new(2.0, 3.0));
        approx_rect(
            expanded,
            Rect2D::new(Vec2::new(3.0, -3.0), Vec2::new(12.0, 23.0)),
        );
        let inset = expanded.inset(2.0, 3.0, 2.0, 3.0);
        approx_rect(inset, n);
    }

    #[test]
    fn serde_json_round_trip() {
        let comp = RectTransformComponent::new()
            .with_anchor_preset(AnchorPreset::StretchHorizontalBottom)
            .with_pivot(Vec2::new(0.5, 0.0))
            .with_anchored_position(Vec2::new(0.0, 16.0))
            .with_size_delta(Vec2::new(-32.0, 48.0))
            .with_rotation(0.25)
            .with_scale(Vec2::new(1.5, 1.5));

        let json = serde_json::to_string(&comp).unwrap();
        let decoded: RectTransformComponent = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, comp);
    }
}
