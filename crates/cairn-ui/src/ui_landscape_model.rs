//! Pure-Rust editor view-model for interactive heightfield terrain sculpting and layer painting.
//!
//! Provides Raise, Lower, Smooth, Flatten, and Paint brush modes with configurable radial
//! falloff curves, world/elevation bounds clamping, normalized splat-layer weights, and
//! atomic stroke-based undo/redo snapshots. Has no UI toolkit dependencies.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Minimum allowed grid dimension along either terrain axis.
const MIN_GRID_DIM: usize = 2;
/// Minimum allowed world spacing between adjacent heightfield vertices.
const MIN_CELL_SIZE: f32 = 0.05;
/// Minimum allowed brush radius in world units.
const MIN_BRUSH_RADIUS: f32 = 0.05;
/// Default maximum number of retained undo stroke snapshots.
const DEFAULT_MAX_UNDO_STEPS: usize = 64;
/// Threshold below which a delta is treated as a no-op when recording undo snapshots.
const CHANGE_EPSILON: f32 = 1e-6;

/// Active terrain sculpting or layer-painting operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BrushMode {
    /// Increases vertex elevation within the brush footprint.
    #[default]
    Raise,
    /// Decreases vertex elevation within the brush footprint.
    Lower,
    /// Blends vertex elevation toward the average of its grid neighbors.
    Smooth,
    /// Blends vertex elevation toward `BrushSettings::flatten_target`.
    Flatten,
    /// Paints weight into `BrushSettings::active_layer` while re-normalizing other layers.
    Paint,
}

impl BrushMode {
    /// Returns a human-readable label for editor display.
    pub fn label(self) -> &'static str {
        match self {
            Self::Raise => "Raise",
            Self::Lower => "Lower",
            Self::Smooth => "Smooth",
            Self::Flatten => "Flatten",
            Self::Paint => "Paint",
        }
    }

    /// Returns all supported brush modes in toolbar display order.
    pub fn all() -> [Self; 5] {
        [
            Self::Raise,
            Self::Lower,
            Self::Smooth,
            Self::Flatten,
            Self::Paint,
        ]
    }
}

/// Radial attenuation curve evaluated over normalized distance `d` in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BrushFalloff {
    /// Cubic Hermite ease-out (`3t^2 - 2t^3`).
    #[default]
    Smoothstep,
    /// Linear ramp from `1.0` at center to `0.0` at edge.
    Linear,
    /// Smooth bell curve fading near zero at the brush edge.
    Gaussian,
    /// Hard-edged flat disc with full strength inside the radius.
    Constant,
}

impl BrushFalloff {
    /// Evaluates falloff weight in `[0.0, 1.0]` for a normalized distance `dist / radius`.
    pub fn evaluate(self, normalized_dist: f32) -> f32 {
        if normalized_dist >= 1.0 || !normalized_dist.is_finite() {
            return 0.0;
        }
        if normalized_dist <= 0.0 {
            return 1.0;
        }
        let t = 1.0 - normalized_dist;
        match self {
            Self::Smoothstep => t * t * (3.0 - 2.0 * t),
            Self::Linear => t,
            Self::Gaussian => {
                // Shifted/rescaled Gaussian so weight reaches 0.0 exactly at normalized_dist == 1.0.
                const K: f32 = 4.5;
                let g = (-K * normalized_dist * normalized_dist).exp();
                let edge = (-K).exp();
                ((g - edge) / (1.0 - edge)).clamp(0.0, 1.0)
            }
            Self::Constant => 1.0,
        }
    }
}

/// Inclusive vertical elevation limits applied to sculpted terrain heights.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeightBounds {
    /// Minimum allowed vertex elevation in world units.
    pub min: f32,
    /// Maximum allowed vertex elevation in world units.
    pub max: f32,
}

impl Default for HeightBounds {
    fn default() -> Self {
        Self {
            min: -100.0,
            max: 100.0,
        }
    }
}

impl HeightBounds {
    /// Creates normalized height bounds, swapping `min` and `max` if reversed.
    pub fn new(min: f32, max: f32) -> Self {
        let a = if min.is_finite() { min } else { -100.0 };
        let b = if max.is_finite() { max } else { 100.0 };
        if a <= b {
            Self { min: a, max: b }
        } else {
            Self { min: b, max: a }
        }
    }

    /// Clamps an elevation value into `[self.min, self.max]`, replacing non-finite inputs with `self.min`.
    pub fn clamp(self, value: f32) -> f32 {
        if !value.is_finite() {
            return self.min;
        }
        value.clamp(self.min, self.max)
    }

    /// Returns `true` if `value` lies inclusively within `[self.min, self.max]`.
    pub fn contains(self, value: f32) -> bool {
        value.is_finite() && value >= self.min && value <= self.max
    }
}

/// Configurable brush parameters for the terrain sculptor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrushSettings {
    /// Active sculpting or painting operation.
    pub mode: BrushMode,
    /// Brush influence radius in world units.
    pub radius: f32,
    /// Intensity multiplier (units/sec for Raise/Lower, blend rate for Smooth/Flatten/Paint).
    pub strength: f32,
    /// Radial attenuation curve.
    pub falloff: BrushFalloff,
    /// Target elevation used when `mode == BrushMode::Flatten`.
    pub flatten_target: f32,
    /// Target splat-layer index used when `mode == BrushMode::Paint`.
    pub active_layer: usize,
    /// Maximum number of stroke snapshots retained on the undo stack.
    pub max_undo_steps: usize,
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            mode: BrushMode::Raise,
            radius: 4.0,
            strength: 2.0,
            falloff: BrushFalloff::Smoothstep,
            flatten_target: 0.0,
            active_layer: 0,
            max_undo_steps: DEFAULT_MAX_UNDO_STEPS,
        }
    }
}

impl BrushSettings {
    /// Clamps numeric brush fields into valid finite ranges.
    pub fn sanitized(&mut self) {
        self.radius = if self.radius.is_finite() {
            self.radius.max(MIN_BRUSH_RADIUS)
        } else {
            MIN_BRUSH_RADIUS
        };
        self.strength = if self.strength.is_finite() {
            self.strength.max(0.0)
        } else {
            0.0
        };
        if !self.flatten_target.is_finite() {
            self.flatten_target = 0.0;
        }
        self.max_undo_steps = self.max_undo_steps.max(1);
    }
}

/// Metadata describing a paintable terrain material layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerrainLayer {
    /// Human-readable layer name (e.g. `"Grass"`, `"Rock"`).
    pub name: String,
    /// RGBA color hint for editor UI swatches.
    pub color_hint: [f32; 4],
    /// UV tiling factor for shader binding.
    pub tiling: f32,
}

impl TerrainLayer {
    /// Creates a new terrain layer definition.
    pub fn new(name: impl Into<String>, color_hint: [f32; 4], tiling: f32) -> Self {
        Self {
            name: name.into(),
            color_hint,
            tiling: if tiling.is_finite() {
                tiling.max(0.01)
            } else {
                1.0
            },
        }
    }
}

/// Recorded elevation change for a single grid cell within a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeightDelta {
    /// Flattened cell index (`z * width + x`).
    pub index: usize,
    /// Elevation prior to the stroke.
    pub before: f32,
    /// Elevation after the stroke.
    pub after: f32,
}

/// Recorded splat-layer weight change for a single `(layer, cell)` pair within a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeightDelta {
    /// Layer index into `LandscapeSculptorModel::layers`.
    pub layer: usize,
    /// Flattened cell index (`z * width + x`).
    pub index: usize,
    /// Weight prior to the stroke.
    pub before: f32,
    /// Weight after the stroke.
    pub after: f32,
}

/// Reversible snapshot capturing all height and layer-weight edits made by one stroke.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrokeSnapshot {
    /// Display label for undo/redo history lists.
    pub label: String,
    /// Brush mode used during the stroke.
    pub mode: BrushMode,
    /// Height changes applied during the stroke.
    pub height_deltas: Vec<HeightDelta>,
    /// Layer weight changes applied during the stroke.
    pub weight_deltas: Vec<WeightDelta>,
}

impl StrokeSnapshot {
    /// Returns `true` if the stroke produced no recorded height or weight changes.
    pub fn is_empty(&self) -> bool {
        self.height_deltas.is_empty() && self.weight_deltas.is_empty()
    }

    /// Returns the total number of individual cell edits stored in this snapshot.
    pub fn change_count(&self) -> usize {
        self.height_deltas.len() + self.weight_deltas.len()
    }
}

/// In-progress stroke accumulator recording original cell values before first modification.
#[derive(Debug, Clone)]
struct ActiveStroke {
    mode: BrushMode,
    original_heights: BTreeMap<usize, f32>,
    original_weights: BTreeMap<(usize, usize), f32>,
}

impl ActiveStroke {
    fn new(mode: BrushMode) -> Self {
        Self {
            mode,
            original_heights: BTreeMap::new(),
            original_weights: BTreeMap::new(),
        }
    }

    fn record_height(&mut self, index: usize, before: f32) {
        self.original_heights.entry(index).or_insert(before);
    }

    fn record_weight(&mut self, layer: usize, index: usize, before: f32) {
        self.original_weights
            .entry((layer, index))
            .or_insert(before);
    }
}

/// Pure-Rust editor view-model for sculpting a heightfield terrain and painting splat layers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandscapeSculptorModel {
    /// Number of heightfield vertices along the X axis.
    pub width: usize,
    /// Number of heightfield vertices along the Z axis.
    pub depth: usize,
    /// World-space spacing between adjacent vertices.
    pub cell_size: f32,
    /// Row-major vertex elevations (`z * width + x`).
    pub heights: Vec<f32>,
    /// Registered terrain material layers.
    pub layers: Vec<TerrainLayer>,
    /// Per-layer row-major blend weights normalized to sum to `1.0` per cell.
    pub layer_weights: Vec<Vec<f32>>,
    /// Elevation bounds enforced on all height edits.
    pub bounds: HeightBounds,
    /// Current brush configuration.
    pub brush: BrushSettings,
    /// Undo history stack (most recent snapshot at the end).
    pub undo_stack: Vec<StrokeSnapshot>,
    /// Redo history stack (most recently undone snapshot at the end).
    pub redo_stack: Vec<StrokeSnapshot>,
    /// Current cursor hover position in terrain world space, if any.
    pub cursor_world_pos: Option<Vec2>,
    /// Whether the terrain has unsaved modifications since creation or `mark_clean`.
    dirty: bool,
    /// Transient accumulator for an in-progress multi-dab stroke.
    #[serde(skip)]
    active_stroke: Option<ActiveStroke>,
}

impl LandscapeSculptorModel {
    /// Creates a flat terrain sculptor model with default elevation bounds and 4 starter layers.
    pub fn new(width: usize, depth: usize, cell_size: f32) -> Self {
        let w = width.max(MIN_GRID_DIM);
        let d = depth.max(MIN_GRID_DIM);
        let cs = if cell_size.is_finite() {
            cell_size.max(MIN_CELL_SIZE)
        } else {
            1.0
        };
        let cell_count = w * d;

        let layers = vec![
            TerrainLayer::new("Grass", [0.28, 0.56, 0.24, 1.0], 8.0),
            TerrainLayer::new("Rock", [0.46, 0.45, 0.43, 1.0], 6.0),
            TerrainLayer::new("Sand", [0.76, 0.69, 0.48, 1.0], 10.0),
            TerrainLayer::new("Snow", [0.92, 0.94, 0.97, 1.0], 8.0),
        ];
        let mut layer_weights = vec![vec![0.0; cell_count]; layers.len()];
        if let Some(base) = layer_weights.first_mut() {
            base.fill(1.0);
        }

        Self {
            width: w,
            depth: d,
            cell_size: cs,
            heights: vec![0.0; cell_count],
            layers,
            layer_weights,
            bounds: HeightBounds::default(),
            brush: BrushSettings::default(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            cursor_world_pos: None,
            dirty: false,
            active_stroke: None,
        }
    }

    /// Builder-style helper to set elevation bounds and clamp existing heights.
    pub fn with_bounds(mut self, bounds: HeightBounds) -> Self {
        self.set_bounds(bounds);
        self
    }

    /// Updates elevation bounds and clamps all existing vertex heights into the new range.
    pub fn set_bounds(&mut self, bounds: HeightBounds) {
        self.bounds = HeightBounds::new(bounds.min, bounds.max);
        let mut changed = false;
        for h in &mut self.heights {
            let clamped = self.bounds.clamp(*h);
            if (clamped - *h).abs() > CHANGE_EPSILON {
                *h = clamped;
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
        }
    }

    /// Returns the world-space extent `(max_x, max_z)` covered by the terrain grid.
    pub fn world_bounds_max(&self) -> Vec2 {
        Vec2::new(
            (self.width - 1) as f32 * self.cell_size,
            (self.depth - 1) as f32 * self.cell_size,
        )
    }

    /// Clamps a world-space XZ coordinate into the terrain's valid footprint.
    pub fn clamp_world_pos(&self, world_pos: Vec2) -> Vec2 {
        let max = self.world_bounds_max();
        let x = if world_pos.x.is_finite() {
            world_pos.x.clamp(0.0, max.x)
        } else {
            0.0
        };
        let z = if world_pos.y.is_finite() {
            world_pos.y.clamp(0.0, max.y)
        } else {
            0.0
        };
        Vec2::new(x, z)
    }

    /// Returns `true` if grid coordinates `(x, z)` lie inside the terrain dimensions.
    pub fn in_grid_bounds(&self, x: usize, z: usize) -> bool {
        x < self.width && z < self.depth
    }

    /// Converts grid coordinates `(x, z)` into a flat index if in bounds.
    pub fn cell_index(&self, x: usize, z: usize) -> Option<usize> {
        self.in_grid_bounds(x, z).then_some(z * self.width + x)
    }

    /// Returns the elevation at grid coordinates `(x, z)`, or `None` if out of bounds.
    pub fn height_at(&self, x: usize, z: usize) -> Option<f32> {
        self.cell_index(x, z).map(|idx| self.heights[idx])
    }

    /// Sets the elevation at grid coordinates `(x, z)` clamped to `self.bounds`.
    /// Returns the clamped height written, or `None` if out of bounds.
    pub fn set_height_clamped(&mut self, x: usize, z: usize, value: f32) -> Option<f32> {
        let idx = self.cell_index(x, z)?;
        let clamped = self.bounds.clamp(value);
        if (self.heights[idx] - clamped).abs() > CHANGE_EPSILON {
            self.heights[idx] = clamped;
            self.dirty = true;
        }
        Some(clamped)
    }

    /// Bilinearly samples terrain elevation at world XZ position (clamped to terrain bounds).
    pub fn sample_height(&self, world_pos: Vec2) -> f32 {
        let clamped = self.clamp_world_pos(world_pos);
        let gx = (clamped.x / self.cell_size).clamp(0.0, (self.width - 1) as f32);
        let gz = (clamped.y / self.cell_size).clamp(0.0, (self.depth - 1) as f32);
        let x0 = gx.floor() as usize;
        let z0 = gz.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let z1 = (z0 + 1).min(self.depth - 1);
        let tx = gx - x0 as f32;
        let tz = gz - z0 as f32;

        let h00 = self.heights[z0 * self.width + x0];
        let h10 = self.heights[z0 * self.width + x1];
        let h01 = self.heights[z1 * self.width + x0];
        let h11 = self.heights[z1 * self.width + x1];
        let hx0 = h00 + (h10 - h00) * tx;
        let hx1 = h01 + (h11 - h01) * tx;
        hx0 + (hx1 - hx0) * tz
    }

    /// Estimates the normalized world-space surface normal via central differences.
    pub fn sample_normal(&self, world_pos: Vec2) -> Vec3 {
        let e = self.cell_size;
        let hl = self.sample_height(world_pos - Vec2::X * e);
        let hr = self.sample_height(world_pos + Vec2::X * e);
        let hd = self.sample_height(world_pos - Vec2::Y * e);
        let hu = self.sample_height(world_pos + Vec2::Y * e);
        Vec3::new(hl - hr, 2.0 * e, hd - hu).normalize_or(Vec3::Y)
    }

    /// Adds a new paintable layer (initialized to weight `0.0`) and returns its index.
    pub fn add_layer(&mut self, layer: TerrainLayer) -> usize {
        let cell_count = self.width * self.depth;
        self.layers.push(layer);
        self.layer_weights.push(vec![0.0; cell_count]);
        self.layers.len() - 1
    }

    /// Sets `brush.active_layer` if `index` refers to an existing layer.
    pub fn set_active_layer(&mut self, index: usize) -> bool {
        if index < self.layers.len() {
            self.brush.active_layer = index;
            true
        } else {
            false
        }
    }

    /// Returns the paint weight for `layer` at grid cell `(x, z)`, or `None` if out of bounds.
    pub fn layer_weight_at(&self, layer: usize, x: usize, z: usize) -> Option<f32> {
        let idx = self.cell_index(x, z)?;
        self.layer_weights.get(layer).map(|w| w[idx])
    }

    /// Returns the index of the layer with the highest weight at grid cell `(x, z)`.
    pub fn dominant_layer_at(&self, x: usize, z: usize) -> Option<usize> {
        let idx = self.cell_index(x, z)?;
        self.layer_weights
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a[idx].total_cmp(&b[idx]))
            .map(|(layer_idx, _)| layer_idx)
    }

    /// Updates the hovered brush cursor position (clamped to terrain bounds when `Some`).
    pub fn set_cursor(&mut self, world_pos: Option<Vec2>) {
        self.cursor_world_pos = world_pos.map(|p| self.clamp_world_pos(p));
    }

    /// Samples the terrain height at `world_pos` and stores it in `brush.flatten_target`.
    pub fn sample_flatten_target_at(&mut self, world_pos: Vec2) -> f32 {
        let h = self.bounds.clamp(self.sample_height(world_pos));
        self.brush.flatten_target = h;
        h
    }

    /// Begins a new multi-dab undo stroke using the current `brush.mode`.
    /// Returns `false` if a stroke is already active.
    pub fn begin_stroke(&mut self) -> bool {
        if self.active_stroke.is_some() {
            return false;
        }
        self.brush.sanitized();
        self.active_stroke = Some(ActiveStroke::new(self.brush.mode));
        true
    }

    /// Returns `true` if a stroke is currently active.
    pub fn is_stroke_active(&self) -> bool {
        self.active_stroke.is_some()
    }

    /// Applies one brush dab centered at `center_world` (clamped to terrain bounds).
    ///
    /// If no stroke is active, the terrain is modified directly without recording undo history;
    /// prefer [`begin_stroke`](Self::begin_stroke) + [`end_stroke`](Self::end_stroke) or
    /// [`apply_stroke`](Self::apply_stroke) for reversible edits.
    ///
    /// Returns the number of grid cells modified.
    pub fn apply_dab(&mut self, center_world: Vec2, dt: f32) -> usize {
        self.brush.sanitized();
        if !dt.is_finite() || dt <= 0.0 || self.brush.strength <= 0.0 {
            return 0;
        }

        let center = self.clamp_world_pos(center_world);
        self.cursor_world_pos = Some(center);
        let radius = self.brush.radius;
        let strength = self.brush.strength;
        let falloff = self.brush.falloff;
        let mode = self
            .active_stroke
            .as_ref()
            .map_or(self.brush.mode, |s| s.mode);

        let min_x = ((center.x - radius) / self.cell_size).floor().max(0.0) as usize;
        let max_x = ((center.x + radius) / self.cell_size)
            .ceil()
            .min((self.width - 1) as f32) as usize;
        let min_z = ((center.y - radius) / self.cell_size).floor().max(0.0) as usize;
        let max_z = ((center.y + radius) / self.cell_size)
            .ceil()
            .min((self.depth - 1) as f32) as usize;

        match mode {
            BrushMode::Raise | BrushMode::Lower => {
                let sign = if mode == BrushMode::Raise { 1.0 } else { -1.0 };
                let mut modified = 0;
                for z in min_z..=max_z {
                    for x in min_x..=max_x {
                        let w = self.eval_cell_falloff(x, z, center, radius, falloff);
                        if w <= 0.0 {
                            continue;
                        }
                        let idx = z * self.width + x;
                        let before = self.heights[idx];
                        let after = self.bounds.clamp(before + sign * strength * dt * w);
                        if (after - before).abs() > CHANGE_EPSILON {
                            if let Some(stroke) = self.active_stroke.as_mut() {
                                stroke.record_height(idx, before);
                            }
                            self.heights[idx] = after;
                            modified += 1;
                        }
                    }
                }
                if modified > 0 && self.active_stroke.is_none() {
                    self.dirty = true;
                }
                modified
            }
            BrushMode::Smooth => {
                // Sample neighbor averages from a read-only snapshot so smoothing is order-independent.
                let mut pending = Vec::new();
                for z in min_z..=max_z {
                    for x in min_x..=max_x {
                        let w = self.eval_cell_falloff(x, z, center, radius, falloff);
                        if w <= 0.0 {
                            continue;
                        }
                        let idx = z * self.width + x;
                        let before = self.heights[idx];
                        let avg = self.neighbor_average(x, z);
                        let blend = (strength * dt * w).clamp(0.0, 1.0);
                        let after = self.bounds.clamp(before + (avg - before) * blend);
                        if (after - before).abs() > CHANGE_EPSILON {
                            pending.push((idx, before, after));
                        }
                    }
                }
                let modified = pending.len();
                for (idx, before, after) in pending {
                    if let Some(stroke) = self.active_stroke.as_mut() {
                        stroke.record_height(idx, before);
                    }
                    self.heights[idx] = after;
                }
                if modified > 0 && self.active_stroke.is_none() {
                    self.dirty = true;
                }
                modified
            }
            BrushMode::Flatten => {
                let target = self.bounds.clamp(self.brush.flatten_target);
                let mut modified = 0;
                for z in min_z..=max_z {
                    for x in min_x..=max_x {
                        let w = self.eval_cell_falloff(x, z, center, radius, falloff);
                        if w <= 0.0 {
                            continue;
                        }
                        let idx = z * self.width + x;
                        let before = self.heights[idx];
                        let blend = (strength * dt * w).clamp(0.0, 1.0);
                        let after = self.bounds.clamp(before + (target - before) * blend);
                        if (after - before).abs() > CHANGE_EPSILON {
                            if let Some(stroke) = self.active_stroke.as_mut() {
                                stroke.record_height(idx, before);
                            }
                            self.heights[idx] = after;
                            modified += 1;
                        }
                    }
                }
                if modified > 0 && self.active_stroke.is_none() {
                    self.dirty = true;
                }
                modified
            }
            BrushMode::Paint => {
                let layer_count = self.layer_weights.len();
                if layer_count == 0 {
                    return 0;
                }
                let target_layer = self.brush.active_layer.min(layer_count - 1);
                let mut modified = 0;
                for z in min_z..=max_z {
                    for x in min_x..=max_x {
                        let w = self.eval_cell_falloff(x, z, center, radius, falloff);
                        if w <= 0.0 {
                            continue;
                        }
                        let idx = z * self.width + x;
                        let before_target = self.layer_weights[target_layer][idx];
                        let blend = (strength * dt * w).clamp(0.0, 1.0);
                        let new_target =
                            (before_target + (1.0 - before_target) * blend).clamp(0.0, 1.0);
                        if (new_target - before_target).abs() <= CHANGE_EPSILON {
                            continue;
                        }

                        // Record all layers for this cell before normalizing.
                        if let Some(stroke) = self.active_stroke.as_mut() {
                            for (layer, weights) in self.layer_weights.iter().enumerate() {
                                stroke.record_weight(layer, idx, weights[idx]);
                            }
                        }

                        let remaining = 1.0 - new_target;
                        let other_sum: f32 = (0..layer_count)
                            .filter(|&l| l != target_layer)
                            .map(|l| self.layer_weights[l][idx])
                            .sum();

                        self.layer_weights[target_layer][idx] = new_target;
                        if layer_count > 1 {
                            if other_sum > CHANGE_EPSILON {
                                let scale = remaining / other_sum;
                                for (l, weights) in self.layer_weights.iter_mut().enumerate() {
                                    if l != target_layer {
                                        weights[idx] *= scale;
                                    }
                                }
                            } else {
                                let share = remaining / (layer_count - 1) as f32;
                                for (l, weights) in self.layer_weights.iter_mut().enumerate() {
                                    if l != target_layer {
                                        weights[idx] = share;
                                    }
                                }
                            }
                        }
                        modified += 1;
                    }
                }
                if modified > 0 && self.active_stroke.is_none() {
                    self.dirty = true;
                }
                modified
            }
        }
    }

    /// Commits the active stroke as an undo snapshot if any cells changed.
    /// Clears the redo stack when a non-empty snapshot is pushed.
    pub fn end_stroke(&mut self) -> Option<StrokeSnapshot> {
        let active = self.active_stroke.take()?;

        let mut height_deltas = Vec::new();
        for (idx, before) in active.original_heights {
            let after = self.heights[idx];
            if (after - before).abs() > CHANGE_EPSILON {
                height_deltas.push(HeightDelta {
                    index: idx,
                    before,
                    after,
                });
            }
        }

        let mut weight_deltas = Vec::new();
        for ((layer, idx), before) in active.original_weights {
            let after = self.layer_weights[layer][idx];
            if (after - before).abs() > CHANGE_EPSILON {
                weight_deltas.push(WeightDelta {
                    layer,
                    index: idx,
                    before,
                    after,
                });
            }
        }

        let snapshot = StrokeSnapshot {
            label: active.mode.label().to_string(),
            mode: active.mode,
            height_deltas,
            weight_deltas,
        };

        if snapshot.is_empty() {
            return None;
        }

        self.redo_stack.clear();
        let max_steps = self.brush.max_undo_steps.max(1);
        if self.undo_stack.len() >= max_steps {
            let overflow = self.undo_stack.len() + 1 - max_steps;
            self.undo_stack.drain(0..overflow);
        }
        self.undo_stack.push(snapshot.clone());
        self.dirty = true;
        Some(snapshot)
    }

    /// Cancels the active stroke and restores all modified cells to their pre-stroke values.
    pub fn cancel_stroke(&mut self) -> bool {
        let Some(active) = self.active_stroke.take() else {
            return false;
        };
        for (idx, before) in active.original_heights {
            if idx < self.heights.len() {
                self.heights[idx] = self.bounds.clamp(before);
            }
        }
        for ((layer, idx), before) in active.original_weights {
            if let Some(weights) = self.layer_weights.get_mut(layer)
                && idx < weights.len()
            {
                weights[idx] = before;
            }
        }
        true
    }

    /// Convenience helper performing a single atomic `begin_stroke` -> `apply_dab` -> `end_stroke`.
    pub fn apply_stroke(&mut self, center_world: Vec2, dt: f32) -> Option<StrokeSnapshot> {
        if self.active_stroke.is_some() {
            self.apply_dab(center_world, dt);
            return None;
        }
        self.begin_stroke();
        self.apply_dab(center_world, dt);
        self.end_stroke()
    }

    /// Reverts the most recent committed stroke snapshot.
    /// Returns `false` if no undo snapshot is available or a stroke is currently active.
    pub fn undo(&mut self) -> bool {
        if self.active_stroke.is_some() {
            return false;
        }
        let Some(snapshot) = self.undo_stack.pop() else {
            return false;
        };
        for delta in &snapshot.height_deltas {
            if delta.index < self.heights.len() {
                self.heights[delta.index] = self.bounds.clamp(delta.before);
            }
        }
        for delta in &snapshot.weight_deltas {
            if let Some(weights) = self.layer_weights.get_mut(delta.layer)
                && delta.index < weights.len()
            {
                weights[delta.index] = delta.before;
            }
        }
        self.redo_stack.push(snapshot);
        self.dirty = true;
        true
    }

    /// Re-applies the most recently undone stroke snapshot.
    /// Returns `false` if no redo snapshot is available or a stroke is currently active.
    pub fn redo(&mut self) -> bool {
        if self.active_stroke.is_some() {
            return false;
        }
        let Some(snapshot) = self.redo_stack.pop() else {
            return false;
        };
        for delta in &snapshot.height_deltas {
            if delta.index < self.heights.len() {
                self.heights[delta.index] = self.bounds.clamp(delta.after);
            }
        }
        for delta in &snapshot.weight_deltas {
            if let Some(weights) = self.layer_weights.get_mut(delta.layer)
                && delta.index < weights.len()
            {
                weights[delta.index] = delta.after;
            }
        }
        self.undo_stack.push(snapshot);
        self.dirty = true;
        true
    }

    /// Returns `true` if at least one stroke can be undone.
    pub fn can_undo(&self) -> bool {
        self.active_stroke.is_none() && !self.undo_stack.is_empty()
    }

    /// Returns `true` if at least one stroke can be redone.
    pub fn can_redo(&self) -> bool {
        self.active_stroke.is_none() && !self.redo_stack.is_empty()
    }

    /// Clears both undo and redo history stacks.
    pub fn clear_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Returns the `(min_height, max_height)` currently present across the terrain grid.
    pub fn height_range(&self) -> (f32, f32) {
        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        for &h in &self.heights {
            min_h = min_h.min(h);
            max_h = max_h.max(h);
        }
        (min_h, max_h)
    }

    /// Returns `true` if the model has unacknowledged edits.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Clears the dirty flag (e.g. after saving to disk).
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Serializes the model state to JSON.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Deserializes a model state from JSON.
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }

    fn eval_cell_falloff(
        &self,
        x: usize,
        z: usize,
        center: Vec2,
        radius: f32,
        falloff: BrushFalloff,
    ) -> f32 {
        let wx = x as f32 * self.cell_size;
        let wz = z as f32 * self.cell_size;
        let dist = Vec2::new(wx - center.x, wz - center.y).length();
        if dist >= radius {
            return 0.0;
        }
        falloff.evaluate(dist / radius)
    }

    fn neighbor_average(&self, x: usize, z: usize) -> f32 {
        let x0 = x.saturating_sub(1);
        let x1 = (x + 1).min(self.width - 1);
        let z0 = z.saturating_sub(1);
        let z1 = (z + 1).min(self.depth - 1);
        let mut sum = 0.0;
        let mut count = 0.0;
        for nz in z0..=z1 {
            for nx in x0..=x1 {
                sum += self.heights[nz * self.width + nx];
                count += 1.0;
            }
        }
        sum / count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn falloff_curves_respect_endpoints_and_monotonicity() {
        for falloff in [
            BrushFalloff::Smoothstep,
            BrushFalloff::Linear,
            BrushFalloff::Gaussian,
            BrushFalloff::Constant,
        ] {
            assert!(approx(falloff.evaluate(0.0), 1.0, 1e-5));
            assert!(approx(falloff.evaluate(1.0), 0.0, 1e-5));
            assert_eq!(falloff.evaluate(1.5), 0.0);
            assert_eq!(falloff.evaluate(f32::NAN), 0.0);
        }

        assert!(BrushFalloff::Linear.evaluate(0.25) > BrushFalloff::Linear.evaluate(0.75));
        assert!(BrushFalloff::Smoothstep.evaluate(0.25) > BrushFalloff::Smoothstep.evaluate(0.75));
        assert!(BrushFalloff::Gaussian.evaluate(0.25) > BrushFalloff::Gaussian.evaluate(0.75));
        assert_eq!(BrushFalloff::Constant.evaluate(0.9), 1.0);
    }

    #[test]
    fn raise_and_lower_with_radial_falloff_and_bounds_clamp() {
        let mut model =
            LandscapeSculptorModel::new(11, 11, 1.0).with_bounds(HeightBounds::new(-1.0, 2.0));
        model.brush.mode = BrushMode::Raise;
        model.brush.radius = 3.0;
        model.brush.strength = 4.0;
        model.brush.falloff = BrushFalloff::Smoothstep;

        let snap = model
            .apply_stroke(Vec2::new(5.0, 5.0), 0.25)
            .expect("snapshot");
        assert_eq!(snap.mode, BrushMode::Raise);
        assert!(model.is_dirty());

        let center = model.height_at(5, 5).unwrap();
        let mid = model.height_at(6, 5).unwrap();
        let edge = model.height_at(8, 5).unwrap();
        assert!(center > mid && mid > 0.0);
        assert_eq!(edge, 0.0);

        // Repeated raise clamps at upper bound 2.0.
        model.apply_stroke(Vec2::new(5.0, 5.0), 2.0);
        assert!(approx(model.height_at(5, 5).unwrap(), 2.0, 1e-5));

        // Lower clamps at lower bound -1.0.
        model.brush.mode = BrushMode::Lower;
        model.apply_stroke(Vec2::new(5.0, 5.0), 5.0);
        assert!(approx(model.height_at(5, 5).unwrap(), -1.0, 1e-5));
    }

    #[test]
    fn smooth_reduces_spike_height_toward_neighbors() {
        let mut model = LandscapeSculptorModel::new(9, 9, 1.0);
        model.set_height_clamped(4, 4, 8.0);
        let initial_peak = model.height_at(4, 4).unwrap();

        model.brush.mode = BrushMode::Smooth;
        model.brush.radius = 2.5;
        model.brush.strength = 1.0;
        model.brush.falloff = BrushFalloff::Constant;

        let snap = model
            .apply_stroke(Vec2::new(4.0, 4.0), 0.5)
            .expect("snapshot");
        assert!(!snap.is_empty());
        assert!(model.height_at(4, 4).unwrap() < initial_peak);
        assert!(model.height_at(4, 3).unwrap() > 0.0);
    }

    #[test]
    fn flatten_converges_to_sampled_target_height() {
        let mut model = LandscapeSculptorModel::new(9, 9, 1.0);
        model.set_height_clamped(2, 2, 5.0);
        let target = model.sample_flatten_target_at(Vec2::new(2.0, 2.0));
        assert!(approx(target, 5.0, 1e-5));

        model.brush.mode = BrushMode::Flatten;
        model.brush.radius = 3.0;
        model.brush.strength = 4.0;
        model.brush.falloff = BrushFalloff::Constant;

        model.apply_stroke(Vec2::new(4.0, 4.0), 1.0);
        assert!(approx(model.height_at(4, 4).unwrap(), 5.0, 1e-5));
        assert!(approx(model.height_at(5, 4).unwrap(), 5.0, 1e-5));
    }

    #[test]
    fn paint_layers_normalizes_weights_and_updates_dominant_layer() {
        let mut model = LandscapeSculptorModel::new(7, 7, 1.0);
        assert_eq!(model.dominant_layer_at(3, 3), Some(0));
        assert!(model.set_active_layer(1));
        assert!(!model.set_active_layer(99));

        model.brush.mode = BrushMode::Paint;
        model.brush.radius = 2.5;
        model.brush.strength = 1.0;
        model.brush.falloff = BrushFalloff::Linear;

        let snap = model
            .apply_stroke(Vec2::new(3.0, 3.0), 0.8)
            .expect("snapshot");
        assert!(!snap.weight_deltas.is_empty());
        assert_eq!(model.dominant_layer_at(3, 3), Some(1));

        for z in 0..model.depth {
            for x in 0..model.width {
                let sum: f32 = (0..model.layers.len())
                    .map(|l| model.layer_weight_at(l, x, z).unwrap())
                    .sum();
                assert!(approx(sum, 1.0, 1e-4));
            }
        }
    }

    #[test]
    fn multi_dab_stroke_undo_redo_and_cancel() {
        let mut model = LandscapeSculptorModel::new(9, 9, 1.0);
        model.brush.mode = BrushMode::Raise;
        model.brush.radius = 2.0;
        model.brush.strength = 2.0;

        assert!(model.begin_stroke());
        assert!(!model.begin_stroke());
        model.apply_dab(Vec2::new(2.0, 2.0), 0.5);
        model.apply_dab(Vec2::new(6.0, 6.0), 0.5);
        assert!(!model.undo()); // Blocked while stroke is active.

        let snap = model.end_stroke().expect("committed stroke");
        assert_eq!(model.undo_stack.len(), 1);
        assert!(snap.change_count() > 0);
        let h1 = model.height_at(2, 2).unwrap();
        let h2 = model.height_at(6, 6).unwrap();
        assert!(h1 > 0.0 && h2 > 0.0);

        assert!(model.undo());
        assert_eq!(model.height_at(2, 2).unwrap(), 0.0);
        assert_eq!(model.height_at(6, 6).unwrap(), 0.0);
        assert!(model.can_redo());

        assert!(model.redo());
        assert!(approx(model.height_at(2, 2).unwrap(), h1, 1e-5));
        assert!(approx(model.height_at(6, 6).unwrap(), h2, 1e-5));

        // Cancel restores pre-stroke state without adding undo history.
        model.begin_stroke();
        model.apply_dab(Vec2::new(4.0, 4.0), 1.0);
        assert!(model.height_at(4, 4).unwrap() > 0.0);
        assert!(model.cancel_stroke());
        assert_eq!(model.height_at(4, 4).unwrap(), 0.0);
        assert_eq!(model.undo_stack.len(), 1);
    }

    #[test]
    fn undo_history_respects_max_steps_and_clears_redo_on_new_stroke() {
        let mut model = LandscapeSculptorModel::new(5, 5, 1.0);
        model.brush.max_undo_steps = 2;
        model.brush.mode = BrushMode::Raise;
        model.brush.radius = 1.5;
        model.brush.strength = 1.0;

        model.apply_stroke(Vec2::new(1.0, 1.0), 1.0);
        model.apply_stroke(Vec2::new(2.0, 2.0), 1.0);
        model.apply_stroke(Vec2::new(3.0, 3.0), 1.0);
        assert_eq!(model.undo_stack.len(), 2);

        assert!(model.undo());
        assert!(model.can_redo());
        model.apply_stroke(Vec2::new(2.0, 2.0), 0.5);
        assert!(!model.can_redo());
    }

    #[test]
    fn world_bounds_clamp_and_json_roundtrip() {
        let mut model = LandscapeSculptorModel::new(6, 6, 2.0);
        assert_eq!(model.world_bounds_max(), Vec2::new(10.0, 10.0));
        assert_eq!(
            model.clamp_world_pos(Vec2::new(-5.0, 42.0)),
            Vec2::new(0.0, 10.0)
        );
        assert_eq!(
            model.clamp_world_pos(Vec2::new(f32::NAN, f32::INFINITY)),
            Vec2::new(0.0, 0.0)
        );

        // Out-of-bounds brush center clamps to corner (10.0, 10.0).
        model.brush.mode = BrushMode::Raise;
        model.brush.radius = 3.0;
        model.brush.strength = 2.0;
        model.apply_stroke(Vec2::new(100.0, 100.0), 1.0);
        assert!(model.height_at(5, 5).unwrap() > 0.0);

        let json = model.to_json().expect("serialize");
        let restored = LandscapeSculptorModel::from_json(&json).expect("deserialize");
        assert_eq!(restored.width, model.width);
        assert_eq!(restored.depth, model.depth);
        assert_eq!(restored.undo_stack.len(), model.undo_stack.len());
        assert!(approx(
            restored.height_at(5, 5).unwrap(),
            model.height_at(5, 5).unwrap(),
            1e-5
        ));
    }

    #[test]
    fn sample_normal_and_height_range() {
        let mut model = LandscapeSculptorModel::new(5, 5, 1.0);
        assert!((model.sample_normal(Vec2::new(2.0, 2.0)) - Vec3::Y).length() < 1e-4);
        assert_eq!(model.height_range(), (0.0, 0.0));

        model.set_height_clamped(0, 2, -2.0);
        model.set_height_clamped(4, 2, 2.0);
        assert_eq!(model.height_range(), (-2.0, 2.0));
        let n = model.sample_normal(Vec2::new(2.0, 2.0));
        assert!(n.y > 0.0);
    }
}
