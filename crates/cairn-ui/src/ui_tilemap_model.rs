//! Pure-Rust 2D multi-layer tilemap painter view-model.
//!
//! Provides brush, rectangle, 4-connected flood-fill, and erase operations across
//! multiple layers, automatic 4-bit cardinal autotile bitmask updates, and
//! accumulated dirty-region tracking for incremental rendering.

use std::collections::VecDeque;
use std::fmt;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Identifier referencing a tile inside a tileset.
pub type TileId = u32;

/// 4-bit cardinal autotile mask bit: matching tile exists to the north (`y - 1`).
pub const AUTOTILE_NORTH: u8 = 1 << 0;
/// 4-bit cardinal autotile mask bit: matching tile exists to the east (`x + 1`).
pub const AUTOTILE_EAST: u8 = 1 << 1;
/// 4-bit cardinal autotile mask bit: matching tile exists to the south (`y + 1`).
pub const AUTOTILE_SOUTH: u8 = 1 << 2;
/// 4-bit cardinal autotile mask bit: matching tile exists to the west (`x - 1`).
pub const AUTOTILE_WEST: u8 = 1 << 3;

/// Errors returned by [`TilemapModel`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TilemapError {
    /// Grid width or height was zero.
    InvalidDimensions { width: u32, height: u32 },
    /// Referenced layer index does not exist.
    LayerNotFound(usize),
    /// Attempted to mutate a locked layer.
    LayerLocked(usize),
    /// Tile coordinate lies outside the map bounds.
    OutOfBounds {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
}

impl fmt::Display for TilemapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid tilemap dimensions {width}x{height}")
            }
            Self::LayerNotFound(index) => write!(f, "tilemap layer {index} not found"),
            Self::LayerLocked(index) => write!(f, "tilemap layer {index} is locked"),
            Self::OutOfBounds {
                x,
                y,
                width,
                height,
            } => write!(f, "tile ({x}, {y}) out of bounds for {width}x{height} map"),
        }
    }
}

impl std::error::Error for TilemapError {}

/// Right-angle clockwise tile rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TileRotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

/// Active editor painting tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TilePaintTool {
    #[default]
    Brush,
    Rect,
    FloodFill,
    Erase,
}

/// Brush configuration applied when painting tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TileBrush {
    /// Tileset identifier to paint.
    pub tile_id: TileId,
    /// Square brush radius in tiles (`0` = 1x1, `1` = 3x3, etc.).
    pub radius: u32,
    /// Horizontal flip flag.
    pub flip_x: bool,
    /// Vertical flip flag.
    pub flip_y: bool,
    /// Clockwise 90-degree rotation step.
    pub rotation: TileRotation,
}

impl TileBrush {
    /// Creates a 1x1 brush for `tile_id` with no transforms.
    pub fn new(tile_id: TileId) -> Self {
        Self {
            tile_id,
            radius: 0,
            flip_x: false,
            flip_y: false,
            rotation: TileRotation::Deg0,
        }
    }

    /// Converts this brush's appearance into a [`TileCell`] with an uncomputed mask.
    pub fn to_cell(self) -> TileCell {
        TileCell {
            tile_id: self.tile_id,
            flip_x: self.flip_x,
            flip_y: self.flip_y,
            rotation: self.rotation,
            autotile_mask: 0,
        }
    }
}

/// A single placed tile inside a [`TileLayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TileCell {
    /// Tileset identifier.
    pub tile_id: TileId,
    /// Horizontal flip flag.
    pub flip_x: bool,
    /// Vertical flip flag.
    pub flip_y: bool,
    /// Clockwise 90-degree rotation step.
    pub rotation: TileRotation,
    /// 4-bit cardinal neighbor mask (`AUTOTILE_NORTH | EAST | SOUTH | WEST`).
    pub autotile_mask: u8,
}

impl TileCell {
    /// Creates a new tile cell with no transforms and a zeroed autotile mask.
    pub fn new(tile_id: TileId) -> Self {
        Self {
            tile_id,
            flip_x: false,
            flip_y: false,
            rotation: TileRotation::Deg0,
            autotile_mask: 0,
        }
    }

    /// Returns `true` if two cells share identical painted appearance (ignoring autotile mask).
    pub fn same_appearance(self, other: Self) -> bool {
        self.tile_id == other.tile_id
            && self.flip_x == other.flip_x
            && self.flip_y == other.flip_y
            && self.rotation == other.rotation
    }
}

/// Inclusive axis-aligned rectangle in tile coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileRect {
    pub min_x: u32,
    pub min_y: u32,
    pub max_x: u32,
    pub max_y: u32,
}

impl TileRect {
    /// Creates a single-cell rectangle at `(x, y)`.
    pub fn single(x: u32, y: u32) -> Self {
        Self {
            min_x: x,
            min_y: y,
            max_x: x,
            max_y: y,
        }
    }

    /// Creates a normalized inclusive rectangle from two opposite corners.
    pub fn from_corners(ax: u32, ay: u32, bx: u32, by: u32) -> Self {
        Self {
            min_x: ax.min(bx),
            min_y: ay.min(by),
            max_x: ax.max(bx),
            max_y: ay.max(by),
        }
    }

    /// Width of the rectangle in tiles.
    pub fn width(self) -> u32 {
        self.max_x.saturating_sub(self.min_x).saturating_add(1)
    }

    /// Height of the rectangle in tiles.
    pub fn height(self) -> u32 {
        self.max_y.saturating_sub(self.min_y).saturating_add(1)
    }

    /// Returns `true` if `(x, y)` lies inside this rectangle (inclusive).
    pub fn contains(self, x: u32, y: u32) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    /// Returns the smallest rectangle enclosing both `self` and `other`.
    pub fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    /// Expands `self` to include `(x, y)`.
    pub fn include(&mut self, x: u32, y: u32) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y);
    }

    /// Clamps the rectangle to fit inside `0..width` and `0..height`.
    pub fn clamp_to(self, width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let max_w = width - 1;
        let max_h = height - 1;
        if self.min_x > max_w || self.min_y > max_h {
            return None;
        }
        Some(Self {
            min_x: self.min_x.min(max_w),
            min_y: self.min_y.min(max_h),
            max_x: self.max_x.min(max_w),
            max_y: self.max_y.min(max_h),
        })
    }
}

/// Summary of a painting operation for UI feedback and incremental updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TileStrokeResult {
    /// Number of tile cells whose placed content changed.
    pub modified_cells: usize,
    /// Bounding dirty region affected (including neighbors whose autotile mask changed).
    pub dirty_rect: Option<TileRect>,
}

/// A single layer inside a [`TilemapModel`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileLayer {
    /// Unique stable identifier assigned when the layer is created.
    pub id: u64,
    /// Human-readable layer name.
    pub name: String,
    /// Whether this layer is visible in the viewport.
    pub visible: bool,
    /// When `true`, painting operations reject edits to this layer.
    pub locked: bool,
    /// Layer opacity in `0.0..=1.0`.
    pub opacity: f32,
    /// Sorting order hint (lower draws behind higher).
    pub z_order: i32,
    width: u32,
    height: u32,
    cells: Vec<Option<TileCell>>,
    #[serde(skip)]
    dirty: Option<TileRect>,
}

impl TileLayer {
    /// Creates an empty tile layer with the given dimensions.
    pub fn new(id: u64, name: impl Into<String>, width: u32, height: u32, z_order: i32) -> Self {
        let len = (width as usize) * (height as usize);
        Self {
            id,
            name: name.into(),
            visible: true,
            locked: false,
            opacity: 1.0,
            z_order,
            width,
            height,
            cells: vec![None; len],
            dirty: None,
        }
    }

    /// Width of the layer in tiles.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height of the layer in tiles.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Returns the flat row-major cell slice.
    pub fn cells(&self) -> &[Option<TileCell>] {
        &self.cells
    }

    /// Returns the tile at `(x, y)`, or `None` if empty or out of bounds.
    pub fn get(&self, x: u32, y: u32) -> Option<TileCell> {
        let idx = self.index(x, y)?;
        self.cells[idx]
    }

    /// Returns the accumulated dirty region for this layer, if any.
    pub fn dirty_region(&self) -> Option<TileRect> {
        self.dirty
    }

    /// Returns and clears the accumulated dirty region for this layer.
    pub fn take_dirty_region(&mut self) -> Option<TileRect> {
        self.dirty.take()
    }

    /// Clears the dirty flag without returning the region.
    pub fn clear_dirty(&mut self) {
        self.dirty = None;
    }

    /// Computes the 4-bit cardinal autotile mask for the cell at `(x, y)`.
    ///
    /// Returns `0` if `(x, y)` is empty or out of bounds.
    pub fn compute_autotile_mask(&self, x: u32, y: u32) -> u8 {
        let Some(cell) = self.get(x, y) else {
            return 0;
        };
        let target_id = cell.tile_id;
        let mut mask = 0u8;

        if y > 0 && self.matches_id(x, y - 1, target_id) {
            mask |= AUTOTILE_NORTH;
        }
        if x + 1 < self.width && self.matches_id(x + 1, y, target_id) {
            mask |= AUTOTILE_EAST;
        }
        if y + 1 < self.height && self.matches_id(x, y + 1, target_id) {
            mask |= AUTOTILE_SOUTH;
        }
        if x > 0 && self.matches_id(x - 1, y, target_id) {
            mask |= AUTOTILE_WEST;
        }

        mask
    }

    /// Recomputes autotile masks for every occupied cell in the layer.
    pub fn recompute_all_autotiles(&mut self) -> Option<TileRect> {
        let mut changed_rect: Option<TileRect> = None;
        for y in 0..self.height {
            for x in 0..self.width {
                if self.refresh_mask_at(x, y) {
                    changed_rect = Some(match changed_rect {
                        Some(mut rect) => {
                            rect.include(x, y);
                            rect
                        }
                        None => TileRect::single(x, y),
                    });
                }
            }
        }
        if let Some(rect) = changed_rect {
            self.mark_dirty(rect);
        }
        changed_rect
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x < self.width && y < self.height {
            Some((y as usize) * (self.width as usize) + (x as usize))
        } else {
            None
        }
    }

    fn matches_id(&self, x: u32, y: u32, tile_id: TileId) -> bool {
        self.get(x, y).is_some_and(|c| c.tile_id == tile_id)
    }

    fn mark_dirty(&mut self, rect: TileRect) {
        self.dirty = Some(match self.dirty {
            Some(existing) => existing.union(rect),
            None => rect,
        });
    }

    fn refresh_mask_at(&mut self, x: u32, y: u32) -> bool {
        let Some(idx) = self.index(x, y) else {
            return false;
        };
        if self.cells[idx].is_none() {
            return false;
        }
        let new_mask = self.compute_autotile_mask(x, y);
        if let Some(cell) = &mut self.cells[idx]
            && cell.autotile_mask != new_mask
        {
            cell.autotile_mask = new_mask;
            return true;
        }
        false
    }

    fn set_cell_raw(&mut self, x: u32, y: u32, new_cell: Option<TileCell>) -> bool {
        let Some(idx) = self.index(x, y) else {
            return false;
        };
        let unchanged = match (self.cells[idx], new_cell) {
            (None, None) => true,
            (Some(a), Some(b)) => a.same_appearance(b),
            _ => false,
        };
        if unchanged {
            return false;
        }
        self.cells[idx] = new_cell;
        true
    }

    fn update_autotiles_and_dirty(
        &mut self,
        x: u32,
        y: u32,
        stroke_dirty: &mut Option<TileRect>,
    ) {
        let mut local_rect = TileRect::single(x, y);
        self.refresh_mask_at(x, y);

        let neighbors = [
            y.checked_sub(1).map(|ny| (x, ny)),
            (x + 1 < self.width).then_some((x + 1, y)),
            (y + 1 < self.height).then_some((x, y + 1)),
            x.checked_sub(1).map(|nx| (nx, y)),
        ];

        for (nx, ny) in neighbors.into_iter().flatten() {
            if self.refresh_mask_at(nx, ny) {
                local_rect.include(nx, ny);
            }
        }

        self.mark_dirty(local_rect);
        *stroke_dirty = Some(match *stroke_dirty {
            Some(existing) => existing.union(local_rect),
            None => local_rect,
        });
    }
}

/// Multi-layer 2D tilemap painter view-model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TilemapModel {
    width: u32,
    height: u32,
    tile_size: Vec2,
    layers: Vec<TileLayer>,
    active_layer: usize,
    active_tool: TilePaintTool,
    brush: TileBrush,
    next_layer_id: u64,
}

impl TilemapModel {
    /// Creates a new tilemap with a single default `"Base"` layer.
    pub fn new(width: u32, height: u32, tile_size: Vec2) -> Result<Self, TilemapError> {
        if width == 0 || height == 0 {
            return Err(TilemapError::InvalidDimensions { width, height });
        }
        let base_layer = TileLayer::new(1, "Base", width, height, 0);
        Ok(Self {
            width,
            height,
            tile_size,
            layers: vec![base_layer],
            active_layer: 0,
            active_tool: TilePaintTool::Brush,
            brush: TileBrush::default(),
            next_layer_id: 2,
        })
    }

    /// Map width in tiles.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Map height in tiles.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// World-space dimensions of a single tile.
    pub fn tile_size(&self) -> Vec2 {
        self.tile_size
    }

    /// Updates the world-space dimensions of a single tile.
    pub fn set_tile_size(&mut self, tile_size: Vec2) {
        self.tile_size = tile_size;
    }

    /// Converts tile coordinates to the tile's world-space origin (min corner).
    pub fn grid_to_world(&self, x: u32, y: u32) -> Vec2 {
        Vec2::new(x as f32 * self.tile_size.x, y as f32 * self.tile_size.y)
    }

    /// Converts a world-space position into in-bounds tile coordinates, if any.
    pub fn world_to_grid(&self, pos: Vec2) -> Option<(u32, u32)> {
        if self.tile_size.x <= 0.0 || self.tile_size.y <= 0.0 {
            return None;
        }
        let gx = (pos.x / self.tile_size.x).floor();
        let gy = (pos.y / self.tile_size.y).floor();
        if gx < 0.0 || gy < 0.0 {
            return None;
        }
        let x = gx as u32;
        let y = gy as u32;
        (x < self.width && y < self.height).then_some((x, y))
    }

    /// Returns the number of layers in this map.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Returns a slice of all layers.
    pub fn layers(&self) -> &[TileLayer] {
        &self.layers
    }

    /// Returns an immutable reference to the layer at `index`.
    pub fn layer(&self, index: usize) -> Option<&TileLayer> {
        self.layers.get(index)
    }

    /// Returns a mutable reference to the layer at `index`.
    pub fn layer_mut(&mut self, index: usize) -> Option<&mut TileLayer> {
        self.layers.get_mut(index)
    }

    /// Index of the currently active layer.
    pub fn active_layer_index(&self) -> usize {
        self.active_layer
    }

    /// Returns an immutable reference to the currently active layer.
    pub fn active_layer(&self) -> Option<&TileLayer> {
        self.layers.get(self.active_layer)
    }

    /// Sets the active layer index.
    pub fn set_active_layer(&mut self, index: usize) -> Result<(), TilemapError> {
        if index >= self.layers.len() {
            return Err(TilemapError::LayerNotFound(index));
        }
        self.active_layer = index;
        Ok(())
    }

    /// Appends a new empty layer and returns its index.
    pub fn add_layer(&mut self, name: impl Into<String>) -> usize {
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        let z_order = self.layers.len() as i32;
        self.layers
            .push(TileLayer::new(id, name, self.width, self.height, z_order));
        self.layers.len() - 1
    }

    /// Removes and returns the layer at `index`, updating `active_layer` if needed.
    pub fn remove_layer(&mut self, index: usize) -> Result<TileLayer, TilemapError> {
        if index >= self.layers.len() {
            return Err(TilemapError::LayerNotFound(index));
        }
        let removed = self.layers.remove(index);
        if self.layers.is_empty() {
            self.active_layer = 0;
        } else if self.active_layer >= self.layers.len() {
            self.active_layer = self.layers.len() - 1;
        } else if index < self.active_layer {
            self.active_layer -= 1;
        }
        Ok(removed)
    }

    /// Moves a layer from `from` to `to`, keeping `active_layer` tracking the same layer.
    pub fn move_layer(&mut self, from: usize, to: usize) -> Result<(), TilemapError> {
        if from >= self.layers.len() {
            return Err(TilemapError::LayerNotFound(from));
        }
        if to >= self.layers.len() {
            return Err(TilemapError::LayerNotFound(to));
        }
        if from == to {
            return Ok(());
        }
        let active_id = self.layers.get(self.active_layer).map(|l| l.id);
        let layer = self.layers.remove(from);
        self.layers.insert(to, layer);
        for (idx, l) in self.layers.iter_mut().enumerate() {
            l.z_order = idx as i32;
            if active_id == Some(l.id) {
                self.active_layer = idx;
            }
        }
        Ok(())
    }

    /// Sets visibility for the layer at `index`.
    pub fn set_layer_visible(&mut self, index: usize, visible: bool) -> Result<(), TilemapError> {
        let layer = self
            .layers
            .get_mut(index)
            .ok_or(TilemapError::LayerNotFound(index))?;
        layer.visible = visible;
        Ok(())
    }

    /// Sets lock state for the layer at `index`.
    pub fn set_layer_locked(&mut self, index: usize, locked: bool) -> Result<(), TilemapError> {
        let layer = self
            .layers
            .get_mut(index)
            .ok_or(TilemapError::LayerNotFound(index))?;
        layer.locked = locked;
        Ok(())
    }

    /// Sets opacity (clamped to `0.0..=1.0`) for the layer at `index`.
    pub fn set_layer_opacity(&mut self, index: usize, opacity: f32) -> Result<(), TilemapError> {
        let layer = self
            .layers
            .get_mut(index)
            .ok_or(TilemapError::LayerNotFound(index))?;
        layer.opacity = opacity.clamp(0.0, 1.0);
        Ok(())
    }

    /// Renames the layer at `index`.
    pub fn rename_layer(
        &mut self,
        index: usize,
        name: impl Into<String>,
    ) -> Result<(), TilemapError> {
        let layer = self
            .layers
            .get_mut(index)
            .ok_or(TilemapError::LayerNotFound(index))?;
        layer.name = name.into();
        Ok(())
    }

    /// Returns the currently selected painting tool.
    pub fn tool(&self) -> TilePaintTool {
        self.active_tool
    }

    /// Selects the active painting tool.
    pub fn set_tool(&mut self, tool: TilePaintTool) {
        self.active_tool = tool;
    }

    /// Returns the current brush configuration.
    pub fn brush(&self) -> TileBrush {
        self.brush
    }

    /// Returns a mutable reference to the current brush configuration.
    pub fn brush_mut(&mut self) -> &mut TileBrush {
        &mut self.brush
    }

    /// Replaces the current brush configuration.
    pub fn set_brush(&mut self, brush: TileBrush) {
        self.brush = brush;
    }

    /// Returns the tile at `(x, y)` on `layer_index`.
    pub fn get_tile(
        &self,
        layer_index: usize,
        x: u32,
        y: u32,
    ) -> Result<Option<TileCell>, TilemapError> {
        let layer = self
            .layers
            .get(layer_index)
            .ok_or(TilemapError::LayerNotFound(layer_index))?;
        self.ensure_in_bounds(x, y)?;
        Ok(layer.get(x, y))
    }

    /// Sets a single cell on `layer_index`, updating autotile masks and dirty regions.
    pub fn set_tile(
        &mut self,
        layer_index: usize,
        x: u32,
        y: u32,
        cell: Option<TileCell>,
    ) -> Result<TileStrokeResult, TilemapError> {
        self.ensure_in_bounds(x, y)?;
        let layer = self.mutable_unlocked_layer(layer_index)?;
        let mut dirty_rect = None;
        let modified = usize::from(layer.set_cell_raw(x, y, cell));
        if modified > 0 {
            layer.update_autotiles_and_dirty(x, y, &mut dirty_rect);
        }
        Ok(TileStrokeResult {
            modified_cells: modified,
            dirty_rect,
        })
    }

    /// Applies the currently selected tool at `(x, y)` on the active layer.
    pub fn apply_tool(&mut self, x: u32, y: u32) -> Result<TileStrokeResult, TilemapError> {
        match self.active_tool {
            TilePaintTool::Brush => self.paint_brush(x, y),
            TilePaintTool::Rect => self.paint_rect((x, y), (x, y)),
            TilePaintTool::FloodFill => self.flood_fill(x, y),
            TilePaintTool::Erase => self.erase_brush(x, y),
        }
    }

    /// Paints the active brush centered at `(cx, cy)` onto the active layer.
    pub fn paint_brush(&mut self, cx: u32, cy: u32) -> Result<TileStrokeResult, TilemapError> {
        self.ensure_in_bounds(cx, cy)?;
        let brush = self.brush;
        let rect = Self::brush_rect(cx, cy, brush.radius, self.width, self.height);
        self.fill_rect_internal(self.active_layer, rect, Some(brush.to_cell()))
    }

    /// Erases tiles under the active brush footprint centered at `(cx, cy)` on the active layer.
    pub fn erase_brush(&mut self, cx: u32, cy: u32) -> Result<TileStrokeResult, TilemapError> {
        self.ensure_in_bounds(cx, cy)?;
        let rect = Self::brush_rect(cx, cy, self.brush.radius, self.width, self.height);
        self.fill_rect_internal(self.active_layer, rect, None)
    }

    /// Paints a filled axis-aligned rectangle on the active layer using the active brush.
    pub fn paint_rect(
        &mut self,
        a: (u32, u32),
        b: (u32, u32),
    ) -> Result<TileStrokeResult, TilemapError> {
        self.ensure_in_bounds(a.0, a.1)?;
        self.ensure_in_bounds(b.0, b.1)?;
        let rect = TileRect::from_corners(a.0, a.1, b.0, b.1);
        let cell = self.brush.to_cell();
        self.fill_rect_internal(self.active_layer, rect, Some(cell))
    }

    /// Erases all tiles inside the inclusive rectangle defined by `a` and `b` on the active layer.
    pub fn erase_rect(
        &mut self,
        a: (u32, u32),
        b: (u32, u32),
    ) -> Result<TileStrokeResult, TilemapError> {
        self.ensure_in_bounds(a.0, a.1)?;
        self.ensure_in_bounds(b.0, b.1)?;
        let rect = TileRect::from_corners(a.0, a.1, b.0, b.1);
        self.fill_rect_internal(self.active_layer, rect, None)
    }

    /// Performs a 4-connected flood fill starting at `(start_x, start_y)` on the active layer.
    pub fn flood_fill(
        &mut self,
        start_x: u32,
        start_y: u32,
    ) -> Result<TileStrokeResult, TilemapError> {
        self.ensure_in_bounds(start_x, start_y)?;
        let width = self.width;
        let height = self.height;
        let replacement = self.brush.to_cell();
        let active_idx = self.active_layer;
        let layer = self.mutable_unlocked_layer(active_idx)?;

        let origin = layer.get(start_x, start_y);
        if origin.is_some_and(|c| c.same_appearance(replacement)) {
            return Ok(TileStrokeResult::default());
        }

        let target_id = origin.map(|c| c.tile_id);
        let mut queue = VecDeque::new();
        let mut visited = vec![false; (width as usize) * (height as usize)];
        let start_idx = (start_y as usize) * (width as usize) + (start_x as usize);
        visited[start_idx] = true;
        queue.push_back((start_x, start_y));

        let mut modified_coords = Vec::new();
        while let Some((x, y)) = queue.pop_front() {
            let matches_origin = match (layer.get(x, y), target_id) {
                (None, None) => true,
                (Some(c), Some(id)) => c.tile_id == id,
                _ => false,
            };
            if !matches_origin {
                continue;
            }

            if layer.set_cell_raw(x, y, Some(replacement)) {
                modified_coords.push((x, y));
            }

            let neighbors = [
                y.checked_sub(1).map(|ny| (x, ny)),
                (x + 1 < width).then_some((x + 1, y)),
                (y + 1 < height).then_some((x, y + 1)),
                x.checked_sub(1).map(|nx| (nx, y)),
            ];
            for (nx, ny) in neighbors.into_iter().flatten() {
                let nidx = (ny as usize) * (width as usize) + (nx as usize);
                if !visited[nidx] {
                    visited[nidx] = true;
                    queue.push_back((nx, ny));
                }
            }
        }

        let mut dirty_rect = None;
        for &(x, y) in &modified_coords {
            layer.update_autotiles_and_dirty(x, y, &mut dirty_rect);
        }

        Ok(TileStrokeResult {
            modified_cells: modified_coords.len(),
            dirty_rect,
        })
    }

    /// Clears all tiles on `layer_index` and marks the full affected region dirty.
    pub fn clear_layer(&mut self, layer_index: usize) -> Result<TileStrokeResult, TilemapError> {
        let width = self.width;
        let height = self.height;
        let rect = TileRect::from_corners(0, 0, width - 1, height - 1);
        self.fill_rect_internal(layer_index, rect, None)
    }

    /// Recomputes autotile masks for every cell on `layer_index`.
    pub fn recompute_layer_autotiles(
        &mut self,
        layer_index: usize,
    ) -> Result<Option<TileRect>, TilemapError> {
        let layer = self
            .layers
            .get_mut(layer_index)
            .ok_or(TilemapError::LayerNotFound(layer_index))?;
        Ok(layer.recompute_all_autotiles())
    }

    /// Returns the accumulated dirty region for `layer_index`.
    pub fn dirty_region(&self, layer_index: usize) -> Option<TileRect> {
        self.layers.get(layer_index).and_then(TileLayer::dirty_region)
    }

    /// Takes and clears the accumulated dirty region for `layer_index`.
    pub fn take_dirty_region(&mut self, layer_index: usize) -> Option<TileRect> {
        self.layers
            .get_mut(layer_index)
            .and_then(TileLayer::take_dirty_region)
    }

    /// Returns the union of dirty regions across all layers, if any layer is dirty.
    pub fn combined_dirty_region(&self) -> Option<TileRect> {
        self.layers
            .iter()
            .filter_map(TileLayer::dirty_region)
            .reduce(TileRect::union)
    }

    /// Takes and clears dirty regions for all layers that have pending changes.
    pub fn take_all_dirty_regions(&mut self) -> Vec<(usize, TileRect)> {
        let mut out = Vec::new();
        for (idx, layer) in self.layers.iter_mut().enumerate() {
            if let Some(rect) = layer.take_dirty_region() {
                out.push((idx, rect));
            }
        }
        out
    }

    /// Returns `true` if any layer currently has a dirty region.
    pub fn has_dirty_regions(&self) -> bool {
        self.layers.iter().any(|l| l.dirty_region().is_some())
    }

    /// Clears dirty flags across all layers.
    pub fn clear_dirty_flags(&mut self) {
        for layer in &mut self.layers {
            layer.clear_dirty();
        }
    }

    fn ensure_in_bounds(&self, x: u32, y: u32) -> Result<(), TilemapError> {
        if x < self.width && y < self.height {
            Ok(())
        } else {
            Err(TilemapError::OutOfBounds {
                x,
                y,
                width: self.width,
                height: self.height,
            })
        }
    }

    fn mutable_unlocked_layer(
        &mut self,
        layer_index: usize,
    ) -> Result<&mut TileLayer, TilemapError> {
        let layer = self
            .layers
            .get_mut(layer_index)
            .ok_or(TilemapError::LayerNotFound(layer_index))?;
        if layer.locked {
            return Err(TilemapError::LayerLocked(layer_index));
        }
        Ok(layer)
    }

    fn brush_rect(cx: u32, cy: u32, radius: u32, width: u32, height: u32) -> TileRect {
        TileRect {
            min_x: cx.saturating_sub(radius),
            min_y: cy.saturating_sub(radius),
            max_x: cx.saturating_add(radius).min(width - 1),
            max_y: cy.saturating_add(radius).min(height - 1),
        }
    }

    fn fill_rect_internal(
        &mut self,
        layer_index: usize,
        rect: TileRect,
        cell: Option<TileCell>,
    ) -> Result<TileStrokeResult, TilemapError> {
        let width = self.width;
        let height = self.height;
        let clamped = rect.clamp_to(width, height);
        let layer = self.mutable_unlocked_layer(layer_index)?;
        let Some(rect) = clamped else {
            return Ok(TileStrokeResult::default());
        };

        let mut modified_coords = Vec::new();
        for y in rect.min_y..=rect.max_y {
            for x in rect.min_x..=rect.max_x {
                if layer.set_cell_raw(x, y, cell) {
                    modified_coords.push((x, y));
                }
            }
        }

        let mut dirty_rect = None;
        for &(x, y) in &modified_coords {
            layer.update_autotiles_and_dirty(x, y, &mut dirty_rect);
        }

        Ok(TileStrokeResult {
            modified_cells: modified_coords.len(),
            dirty_rect,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_map(w: u32, h: u32) -> TilemapModel {
        TilemapModel::new(w, h, Vec2::new(16.0, 16.0)).expect("valid map")
    }

    #[test]
    fn rejects_zero_dimensions() {
        assert_eq!(
            TilemapModel::new(0, 8, Vec2::splat(16.0)),
            Err(TilemapError::InvalidDimensions {
                width: 0,
                height: 8
            })
        );
        assert_eq!(
            TilemapModel::new(8, 0, Vec2::splat(16.0)),
            Err(TilemapError::InvalidDimensions {
                width: 8,
                height: 0
            })
        );
    }

    #[test]
    fn coordinate_conversion_round_trips() {
        let map = make_map(10, 6);
        assert_eq!(map.grid_to_world(3, 4), Vec2::new(48.0, 64.0));
        assert_eq!(map.world_to_grid(Vec2::new(49.5, 79.9)), Some((3, 4)));
        assert_eq!(map.world_to_grid(Vec2::new(-1.0, 0.0)), None);
        assert_eq!(map.world_to_grid(Vec2::new(160.0, 0.0)), None);
    }

    #[test]
    fn brush_paint_and_erase_with_radius() {
        let mut map = make_map(5, 5);
        map.set_brush(TileBrush {
            tile_id: 7,
            radius: 1,
            flip_x: true,
            flip_y: false,
            rotation: TileRotation::Deg90,
        });

        let res = map.paint_brush(0, 0).expect("paint brush");
        assert_eq!(res.modified_cells, 4);
        assert_eq!(res.dirty_rect, Some(TileRect::from_corners(0, 0, 1, 1)));
        let cell = map.get_tile(0, 0, 0).unwrap().unwrap();
        assert_eq!(cell.tile_id, 7);
        assert!(cell.flip_x);
        assert_eq!(cell.rotation, TileRotation::Deg90);

        // Repainting identically is a no-op.
        let noop = map.paint_brush(0, 0).expect("noop brush");
        assert_eq!(noop.modified_cells, 0);
        assert_eq!(noop.dirty_rect, None);

        // Erase single cell via radius 0.
        map.brush_mut().radius = 0;
        let erased = map.erase_brush(0, 0).expect("erase brush");
        assert_eq!(erased.modified_cells, 1);
        assert!(map.get_tile(0, 0, 0).unwrap().is_none());
    }

    #[test]
    fn rect_paint_normalizes_corners_and_erases() {
        let mut map = make_map(6, 6);
        map.set_brush(TileBrush::new(2));

        let res = map.paint_rect((4, 3), (2, 1)).expect("paint rect");
        assert_eq!(res.modified_cells, 9);
        assert_eq!(res.dirty_rect, Some(TileRect::from_corners(2, 1, 4, 3)));

        let erased = map.erase_rect((2, 1), (3, 1)).expect("erase rect");
        assert_eq!(erased.modified_cells, 2);
        assert!(map.get_tile(0, 2, 1).unwrap().is_none());
        assert!(map.get_tile(0, 3, 1).unwrap().is_none());
        assert!(map.get_tile(0, 4, 1).unwrap().is_some());
    }

    #[test]
    fn flood_fill_fills_connected_region_only() {
        let mut map = make_map(5, 5);
        map.set_brush(TileBrush::new(1));
        // Build a vertical wall at x = 2.
        map.paint_rect((2, 0), (2, 4)).unwrap();
        map.clear_dirty_flags();

        // Fill left side with tile_id 3.
        map.set_brush(TileBrush::new(3));
        let res = map.flood_fill(0, 0).expect("flood fill");
        assert_eq!(res.modified_cells, 10);
        assert_eq!(res.dirty_rect, Some(TileRect::from_corners(0, 0, 1, 4)));

        // Left side is 3, wall is still 1, right side is still empty.
        assert_eq!(map.get_tile(0, 1, 2).unwrap().unwrap().tile_id, 3);
        assert_eq!(map.get_tile(0, 2, 2).unwrap().unwrap().tile_id, 1);
        assert!(map.get_tile(0, 3, 2).unwrap().is_none());

        // Flood filling with same appearance is a no-op.
        let noop = map.flood_fill(0, 0).expect("noop flood fill");
        assert_eq!(noop.modified_cells, 0);
        assert_eq!(noop.dirty_rect, None);
    }

    #[test]
    fn autotile_mask_tracks_cardinal_neighbors() {
        let mut map = make_map(5, 5);
        map.set_brush(TileBrush::new(4));

        // Paint a plus shape centered at (2, 2).
        map.paint_brush(2, 2).unwrap();
        map.paint_brush(2, 1).unwrap();
        map.paint_brush(3, 2).unwrap();
        map.paint_brush(2, 3).unwrap();
        map.paint_brush(1, 2).unwrap();

        let center = map.get_tile(0, 2, 2).unwrap().unwrap();
        assert_eq!(
            center.autotile_mask,
            AUTOTILE_NORTH | AUTOTILE_EAST | AUTOTILE_SOUTH | AUTOTILE_WEST
        );
        assert_eq!(
            map.get_tile(0, 2, 1).unwrap().unwrap().autotile_mask,
            AUTOTILE_SOUTH
        );
        assert_eq!(
            map.get_tile(0, 3, 2).unwrap().unwrap().autotile_mask,
            AUTOTILE_WEST
        );

        // Removing the north tile updates the center's mask and includes center in dirty rect.
        map.clear_dirty_flags();
        let erased = map.erase_brush(2, 1).unwrap();
        assert_eq!(erased.dirty_rect, Some(TileRect::from_corners(2, 1, 2, 2)));
        assert_eq!(
            map.get_tile(0, 2, 2).unwrap().unwrap().autotile_mask,
            AUTOTILE_EAST | AUTOTILE_SOUTH | AUTOTILE_WEST
        );

        // Different tile_id does not join the mask.
        map.set_brush(TileBrush::new(9));
        map.paint_brush(2, 1).unwrap();
        assert_eq!(map.get_tile(0, 2, 1).unwrap().unwrap().autotile_mask, 0);
        assert_eq!(
            map.get_tile(0, 2, 2).unwrap().unwrap().autotile_mask,
            AUTOTILE_EAST | AUTOTILE_SOUTH | AUTOTILE_WEST
        );
    }

    #[test]
    fn dirty_regions_accumulate_and_drain() {
        let mut map = make_map(8, 8);
        let top = map.add_layer("Props");
        assert!(!map.has_dirty_regions());

        map.set_brush(TileBrush::new(1));
        map.paint_brush(1, 1).unwrap();
        map.paint_brush(5, 4).unwrap();

        map.set_active_layer(top).unwrap();
        map.set_brush(TileBrush::new(2));
        map.paint_brush(7, 7).unwrap();

        assert!(map.has_dirty_regions());
        assert_eq!(
            map.dirty_region(0),
            Some(TileRect::from_corners(1, 1, 5, 4))
        );
        assert_eq!(
            map.combined_dirty_region(),
            Some(TileRect::from_corners(1, 1, 7, 7))
        );

        let drained = map.take_all_dirty_regions();
        assert_eq!(drained.len(), 2);
        assert!(!map.has_dirty_regions());
        assert_eq!(map.take_dirty_region(0), None);
    }

    #[test]
    fn layer_management_lock_and_reorder() {
        let mut map = make_map(4, 4);
        let fg = map.add_layer("Foreground");
        let bg = map.add_layer("Background");
        assert_eq!(map.layer_count(), 3);

        map.set_active_layer(fg).unwrap();
        map.move_layer(bg, 0).unwrap();
        assert_eq!(map.layer(0).unwrap().name, "Background");
        assert_eq!(map.active_layer().unwrap().name, "Foreground");

        map.set_layer_opacity(0, 2.5).unwrap();
        assert_eq!(map.layer(0).unwrap().opacity, 1.0);
        map.set_layer_opacity(0, -0.5).unwrap();
        assert_eq!(map.layer(0).unwrap().opacity, 0.0);

        map.set_layer_locked(map.active_layer_index(), true)
            .unwrap();
        assert!(matches!(
            map.paint_brush(0, 0),
            Err(TilemapError::LayerLocked(_))
        ));

        map.rename_layer(0, "Sky").unwrap();
        assert_eq!(map.layer(0).unwrap().name, "Sky");
        map.set_layer_visible(0, false).unwrap();
        assert!(!map.layer(0).unwrap().visible);

        map.remove_layer(0).unwrap();
        assert_eq!(map.layer_count(), 2);
        assert_eq!(map.active_layer().unwrap().name, "Foreground");
    }

    #[test]
    fn apply_tool_dispatches_all_modes() {
        let mut map = make_map(4, 4);
        map.set_brush(TileBrush::new(5));

        map.set_tool(TilePaintTool::Brush);
        assert_eq!(map.apply_tool(0, 0).unwrap().modified_cells, 1);

        map.set_tool(TilePaintTool::Rect);
        assert_eq!(map.apply_tool(3, 3).unwrap().modified_cells, 1);

        map.set_tool(TilePaintTool::Erase);
        assert_eq!(map.apply_tool(0, 0).unwrap().modified_cells, 1);

        map.set_tool(TilePaintTool::FloodFill);
        // Fills all 15 empty cells (since (3,3) is already tile_id 5).
        assert_eq!(map.apply_tool(0, 0).unwrap().modified_cells, 15);
    }

    #[test]
    fn serde_round_trip_preserves_map_and_resets_dirty() {
        let mut map = make_map(4, 4);
        map.add_layer("Overlay");
        map.set_brush(TileBrush::new(3));
        map.paint_rect((0, 0), (1, 1)).unwrap();
        assert!(map.has_dirty_regions());

        let json = serde_json::to_string(&map).expect("serialize");
        let restored: TilemapModel = serde_json::from_str(&json).expect("deserialize");

        assert_eq!(restored.width(), 4);
        assert_eq!(restored.height(), 4);
        assert_eq!(restored.layer_count(), 2);
        assert!(!restored.has_dirty_regions());
        assert_eq!(
            restored.get_tile(0, 0, 0).unwrap().unwrap().autotile_mask,
            AUTOTILE_EAST | AUTOTILE_SOUTH
        );
    }
}
