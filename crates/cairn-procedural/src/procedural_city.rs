//! Deterministic grid- and road-based procedural city generator.
//!
//! Generates non-overlapping road segments, intersections, city blocks,
//! subdivided parcels with zoning (`Residential`, `Commercial`, `Park`,
//! `Plaza`), and building footprints driven by a configurable radial height
//! profile. All output is fully deterministic for a given [`CityConfig`] seed
//! and supports JSON serialization via `serde`.

use std::fmt;

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Deterministic SplitMix64 pseudo-random number generator.
#[derive(Debug, Clone)]
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Returns a uniformly distributed value in `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        let top24 = (self.next_u64() >> 40) as u32;
        (top24 as f32) / ((1u32 << 24) as f32)
    }

    /// Returns a uniformly distributed value in `[min, max)`.
    fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        if max <= min {
            return min;
        }
        min + self.next_f32() * (max - min)
    }
}

/// Axis-aligned 2D rectangle on the city XZ plane (`x` = east, `y` = south/+Z).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect2D {
    pub min: Vec2,
    pub max: Vec2,
}

impl Rect2D {
    /// Creates a new rectangle from minimum and maximum corners.
    pub fn new(min: Vec2, max: Vec2) -> Self {
        Self { min, max }
    }

    /// Width along the X axis.
    pub fn width(&self) -> f32 {
        (self.max.x - self.min.x).max(0.0)
    }

    /// Depth along the Z axis (stored in `Vec2::y`).
    pub fn depth(&self) -> f32 {
        (self.max.y - self.min.y).max(0.0)
    }

    /// Size vector `(width, depth)`.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width(), self.depth())
    }

    /// Area in square meters.
    pub fn area(&self) -> f32 {
        self.width() * self.depth()
    }

    /// Center point of the rectangle.
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Returns `true` if `point` lies inside or on the boundary of this rectangle.
    pub fn contains(&self, point: Vec2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    /// Returns `true` if two rectangles have strictly overlapping interiors.
    pub fn intersects(&self, other: &Rect2D) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
    }

    /// Shrinks the rectangle inward on all four sides by `margin`.
    ///
    /// Returns `None` if the resulting width or depth would not be positive.
    pub fn inset(&self, margin: f32) -> Option<Rect2D> {
        let min = Vec2::new(self.min.x + margin, self.min.y + margin);
        let max = Vec2::new(self.max.x - margin, self.max.y - margin);
        if max.x > min.x && max.y > min.y {
            Some(Self { min, max })
        } else {
            None
        }
    }
}

/// Cardinal compass direction on the XZ plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CardinalDirection {
    North,
    South,
    East,
    West,
}

/// Land-use zoning classification for a block or parcel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZoneType {
    Residential,
    Commercial,
    Park,
    Plaza,
}

/// Orientation of a road segment along the city grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoadOrientation {
    /// Runs parallel to the X axis.
    Horizontal,
    /// Runs parallel to the Z axis.
    Vertical,
}

/// Functional hierarchy class for a road segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoadClass {
    Local,
    Avenue,
}

/// Architectural roof silhouette for a generated building footprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoofStyle {
    Flat,
    Stepped,
    Gabled,
    Courtyard,
}

/// Relative weights controlling how zones are distributed across city blocks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZoningWeights {
    pub residential: f32,
    pub commercial: f32,
    pub park: f32,
    pub plaza: f32,
    /// Additional commercial weight added at the city center, fading linearly to 0 at the edge.
    pub downtown_commercial_boost: f32,
}

impl Default for ZoningWeights {
    fn default() -> Self {
        Self {
            residential: 0.48,
            commercial: 0.28,
            park: 0.14,
            plaza: 0.10,
            downtown_commercial_boost: 0.45,
        }
    }
}

impl ZoningWeights {
    fn base_total(&self) -> f32 {
        self.residential + self.commercial + self.park + self.plaza
    }

    fn sample(&self, normalized_dist: f32, noise01: f32) -> ZoneType {
        let boost =
            (1.0 - normalized_dist.clamp(0.0, 1.0)) * self.downtown_commercial_boost.max(0.0);
        let w_com = self.commercial + boost;
        let w_res = self.residential;
        let w_park = self.park;
        let w_plaza = self.plaza;
        let total = w_com + w_res + w_park + w_plaza;
        if total <= 0.0 {
            return ZoneType::Residential;
        }
        let mut cursor = noise01.clamp(0.0, 0.999_999) * total;
        if cursor < w_com {
            return ZoneType::Commercial;
        }
        cursor -= w_com;
        if cursor < w_res {
            return ZoneType::Residential;
        }
        cursor -= w_res;
        if cursor < w_park {
            return ZoneType::Park;
        }
        ZoneType::Plaza
    }
}

/// Controls building heights as a function of distance from the city center and zone type.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HeightProfile {
    /// Minimum building height in meters.
    pub min_height: f32,
    /// Maximum base building height in meters (at the city center before zone scaling).
    pub max_height: f32,
    /// Blend factor in `[0.0, 1.0]` between uniform height (`0.0`) and center-peaked (`1.0`).
    pub center_bias: f32,
    /// Radial falloff exponent applied to `(1.0 - normalized_dist)`.
    pub falloff_exponent: f32,
    /// Height multiplier for commercial buildings.
    pub commercial_multiplier: f32,
    /// Height multiplier for residential buildings.
    pub residential_multiplier: f32,
    /// Fractional random variation in `[0.0, 1.0]` applied per building.
    pub jitter: f32,
}

impl Default for HeightProfile {
    fn default() -> Self {
        Self {
            min_height: 7.0,
            max_height: 92.0,
            center_bias: 0.85,
            falloff_exponent: 1.6,
            commercial_multiplier: 1.0,
            residential_multiplier: 0.42,
            jitter: 0.25,
        }
    }
}

impl HeightProfile {
    /// Evaluates building height in meters for a normalized radial distance in `[0.0, 1.0]`.
    pub fn evaluate(&self, normalized_dist: f32, zone: ZoneType, noise01: f32) -> f32 {
        let mult = match zone {
            ZoneType::Commercial => self.commercial_multiplier,
            ZoneType::Residential => self.residential_multiplier,
            ZoneType::Park | ZoneType::Plaza => return 0.0,
        };
        let d = normalized_dist.clamp(0.0, 1.0);
        let radial = (1.0 - d).powf(self.falloff_exponent.max(0.01));
        let bias = self.center_bias.clamp(0.0, 1.0);
        let factor = (1.0 - bias) + bias * radial;
        let base = self.min_height + (self.max_height - self.min_height) * factor;
        let j = self.jitter.clamp(0.0, 1.0);
        let jitter_scale = 1.0 + (noise01.clamp(0.0, 1.0) * 2.0 - 1.0) * j;
        (base * mult * jitter_scale).max(self.min_height)
    }
}

/// Configuration for [`generate_city`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityConfig {
    /// Deterministic PRNG seed.
    pub seed: u64,
    /// Number of city blocks along the X axis.
    pub blocks_x: usize,
    /// Number of city blocks along the Z axis.
    pub blocks_z: usize,
    /// Outer dimensions `(width, depth)` of each city block in meters.
    pub block_size: Vec2,
    /// Width of local streets in meters.
    pub road_width: f32,
    /// Every Nth internal road line becomes a wider avenue (`0` disables avenues).
    pub avenue_interval: usize,
    /// Width of avenue road lines in meters.
    pub avenue_width: f32,
    /// Sidewalk margin inset on each side of a city block in meters.
    pub sidewalk_width: f32,
    /// Minimum parcel edge length in meters when subdividing blocks.
    pub min_parcel_size: f32,
    /// Maximum parcel edge length in meters before further subdivision.
    pub max_parcel_size: f32,
    /// Story height in meters used to compute building floor counts.
    pub floor_height: f32,
    /// Zoning distribution weights.
    pub zoning_weights: ZoningWeights,
    /// Building height profile.
    pub height_profile: HeightProfile,
}

impl Default for CityConfig {
    fn default() -> Self {
        Self {
            seed: 42,
            blocks_x: 6,
            blocks_z: 6,
            block_size: Vec2::new(60.0, 60.0),
            road_width: 10.0,
            avenue_interval: 3,
            avenue_width: 18.0,
            sidewalk_width: 2.5,
            min_parcel_size: 12.0,
            max_parcel_size: 28.0,
            floor_height: 3.5,
            zoning_weights: ZoningWeights::default(),
            height_profile: HeightProfile::default(),
        }
    }
}

impl CityConfig {
    /// Validates configuration invariants before generation.
    pub fn validate(&self) -> Result<(), CityConfigError> {
        if self.blocks_x == 0 || self.blocks_z == 0 {
            return Err(CityConfigError::InvalidGridSize {
                blocks_x: self.blocks_x,
                blocks_z: self.blocks_z,
            });
        }
        if !self.block_size.x.is_finite()
            || !self.block_size.y.is_finite()
            || self.block_size.x <= 0.0
            || self.block_size.y <= 0.0
        {
            return Err(CityConfigError::InvalidDimension("block_size"));
        }
        if !self.road_width.is_finite() || self.road_width <= 0.0 {
            return Err(CityConfigError::InvalidDimension("road_width"));
        }
        if !self.avenue_width.is_finite() || self.avenue_width <= 0.0 {
            return Err(CityConfigError::InvalidDimension("avenue_width"));
        }
        if !self.sidewalk_width.is_finite() || self.sidewalk_width < 0.0 {
            return Err(CityConfigError::InvalidDimension("sidewalk_width"));
        }
        if self.sidewalk_width * 2.0 >= self.block_size.x
            || self.sidewalk_width * 2.0 >= self.block_size.y
        {
            return Err(CityConfigError::SidewalkExceedsBlock);
        }
        if !self.min_parcel_size.is_finite()
            || !self.max_parcel_size.is_finite()
            || self.min_parcel_size <= 0.0
            || self.max_parcel_size < self.min_parcel_size
        {
            return Err(CityConfigError::InvalidParcelSizeRange {
                min: self.min_parcel_size,
                max: self.max_parcel_size,
            });
        }
        if !self.floor_height.is_finite() || self.floor_height <= 0.0 {
            return Err(CityConfigError::InvalidDimension("floor_height"));
        }
        let w = &self.zoning_weights;
        if w.residential < 0.0
            || w.commercial < 0.0
            || w.park < 0.0
            || w.plaza < 0.0
            || w.downtown_commercial_boost < 0.0
            || !w.base_total().is_finite()
            || w.base_total() <= 0.0
        {
            return Err(CityConfigError::InvalidZoningWeights);
        }
        let hp = &self.height_profile;
        if !hp.min_height.is_finite()
            || !hp.max_height.is_finite()
            || hp.min_height <= 0.0
            || hp.max_height < hp.min_height
        {
            return Err(CityConfigError::InvalidHeightProfile);
        }
        Ok(())
    }
}

/// Validation errors returned by [`CityConfig::validate`] and [`generate_city`].
#[derive(Debug, Clone, PartialEq)]
pub enum CityConfigError {
    InvalidGridSize { blocks_x: usize, blocks_z: usize },
    InvalidDimension(&'static str),
    SidewalkExceedsBlock,
    InvalidParcelSizeRange { min: f32, max: f32 },
    InvalidZoningWeights,
    InvalidHeightProfile,
}

impl fmt::Display for CityConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGridSize { blocks_x, blocks_z } => {
                write!(f, "grid size must be >= 1x1, got {blocks_x}x{blocks_z}")
            }
            Self::InvalidDimension(name) => write!(f, "{name} must be finite and positive"),
            Self::SidewalkExceedsBlock => {
                write!(f, "sidewalk_width * 2 must be smaller than block_size")
            }
            Self::InvalidParcelSizeRange { min, max } => {
                write!(f, "invalid parcel size range [{min}, {max}]")
            }
            Self::InvalidZoningWeights => {
                write!(f, "zoning weights must be non-negative with positive sum")
            }
            Self::InvalidHeightProfile => {
                write!(
                    f,
                    "height profile must satisfy 0 < min_height <= max_height"
                )
            }
        }
    }
}

impl std::error::Error for CityConfigError {}

/// A straight road segment spanning between two adjacent intersections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadSegment {
    pub id: u32,
    pub orientation: RoadOrientation,
    pub class: RoadClass,
    pub bounds: Rect2D,
    pub centerline_start: Vec2,
    pub centerline_end: Vec2,
    pub width: f32,
}

/// A road intersection node at grid coordinate `(grid_x, grid_z)`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Intersection {
    pub id: u32,
    pub grid_x: usize,
    pub grid_z: usize,
    pub bounds: Rect2D,
    pub is_major: bool,
}

/// A single city block bounded by surrounding roads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityBlock {
    pub grid_x: usize,
    pub grid_z: usize,
    pub bounds: Rect2D,
    pub buildable_bounds: Rect2D,
    pub dominant_zone: ZoneType,
    pub parcel_ids: Vec<u32>,
}

/// A subdivided land parcel inside a [`CityBlock`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parcel {
    pub id: u32,
    pub block_x: usize,
    pub block_z: usize,
    pub zone: ZoneType,
    pub bounds: Rect2D,
    pub facing: CardinalDirection,
    /// Normalized radial distance from the city center in `[0.0, 1.0]`.
    pub distance_from_center: f32,
}

/// A building footprint placed on a residential or commercial [`Parcel`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildingFootprint {
    pub id: u32,
    pub parcel_id: u32,
    pub zone: ZoneType,
    pub bounds: Rect2D,
    pub height: f32,
    pub floors: u32,
    pub setback: f32,
    pub has_podium: bool,
    pub roof_style: RoofStyle,
}

/// Aggregated statistics summarizing a generated [`CityLayout`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityStats {
    pub total_blocks: usize,
    pub total_roads: usize,
    pub total_intersections: usize,
    pub total_parcels: usize,
    pub total_buildings: usize,
    pub residential_parcels: usize,
    pub commercial_parcels: usize,
    pub park_parcels: usize,
    pub plaza_parcels: usize,
    pub max_building_height: f32,
    pub avg_building_height: f32,
    pub total_buildable_area: f32,
    pub total_footprint_area: f32,
    pub total_road_area: f32,
    pub city_bounds: Rect2D,
}

/// Complete output of procedural city generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CityLayout {
    pub config: CityConfig,
    pub bounds: Rect2D,
    pub center: Vec2,
    pub roads: Vec<RoadSegment>,
    pub intersections: Vec<Intersection>,
    pub blocks: Vec<CityBlock>,
    pub parcels: Vec<Parcel>,
    pub buildings: Vec<BuildingFootprint>,
}

impl CityLayout {
    /// Computes summary metrics for this city layout.
    pub fn stats(&self) -> CityStats {
        let mut residential_parcels = 0;
        let mut commercial_parcels = 0;
        let mut park_parcels = 0;
        let mut plaza_parcels = 0;
        for p in &self.parcels {
            match p.zone {
                ZoneType::Residential => residential_parcels += 1,
                ZoneType::Commercial => commercial_parcels += 1,
                ZoneType::Park => park_parcels += 1,
                ZoneType::Plaza => plaza_parcels += 1,
            }
        }

        let mut max_building_height = 0.0_f32;
        let mut height_sum = 0.0_f32;
        let mut total_footprint_area = 0.0_f32;
        for b in &self.buildings {
            if b.height > max_building_height {
                max_building_height = b.height;
            }
            height_sum += b.height;
            total_footprint_area += b.bounds.area();
        }
        let avg_building_height = if self.buildings.is_empty() {
            0.0
        } else {
            height_sum / self.buildings.len() as f32
        };

        let total_buildable_area: f32 = self.blocks.iter().map(|b| b.buildable_bounds.area()).sum();
        let total_road_area: f32 = self.roads.iter().map(|r| r.bounds.area()).sum::<f32>()
            + self
                .intersections
                .iter()
                .map(|i| i.bounds.area())
                .sum::<f32>();

        CityStats {
            total_blocks: self.blocks.len(),
            total_roads: self.roads.len(),
            total_intersections: self.intersections.len(),
            total_parcels: self.parcels.len(),
            total_buildings: self.buildings.len(),
            residential_parcels,
            commercial_parcels,
            park_parcels,
            plaza_parcels,
            max_building_height,
            avg_building_height,
            total_buildable_area,
            total_footprint_area,
            total_road_area,
            city_bounds: self.bounds,
        }
    }

    /// Returns all parcels belonging to the specified zone.
    pub fn parcels_in_zone(&self, zone: ZoneType) -> Vec<&Parcel> {
        self.parcels.iter().filter(|p| p.zone == zone).collect()
    }

    /// Returns all buildings belonging to the specified zone.
    pub fn buildings_in_zone(&self, zone: ZoneType) -> Vec<&BuildingFootprint> {
        self.buildings.iter().filter(|b| b.zone == zone).collect()
    }

    /// Finds the parcel containing `point`, if any.
    pub fn find_parcel_at(&self, point: Vec2) -> Option<&Parcel> {
        self.parcels.iter().find(|p| p.bounds.contains(point))
    }

    /// Finds the road segment containing `point`, if any.
    pub fn find_road_at(&self, point: Vec2) -> Option<&RoadSegment> {
        self.roads.iter().find(|r| r.bounds.contains(point))
    }

    /// Serializes this city layout to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a city layout from JSON.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

fn road_class_for_index(idx: usize, count: usize, interval: usize) -> RoadClass {
    if interval > 0 && idx > 0 && idx < count && idx.is_multiple_of(interval) {
        RoadClass::Avenue
    } else {
        RoadClass::Local
    }
}

fn compute_axis_layout(
    block_count: usize,
    block_span: f32,
    road_width: f32,
    avenue_interval: usize,
    avenue_width: f32,
) -> (Vec<f32>, Vec<f32>, Vec<RoadClass>, Vec<f32>, f32) {
    let mut road_starts = Vec::with_capacity(block_count + 1);
    let mut road_widths = Vec::with_capacity(block_count + 1);
    let mut road_classes = Vec::with_capacity(block_count + 1);
    let mut block_starts = Vec::with_capacity(block_count);

    let mut cursor = 0.0_f32;
    for i in 0..=block_count {
        let class = road_class_for_index(i, block_count, avenue_interval);
        let width = match class {
            RoadClass::Avenue => avenue_width,
            RoadClass::Local => road_width,
        };
        road_starts.push(cursor);
        road_widths.push(width);
        road_classes.push(class);
        cursor += width;

        if i < block_count {
            block_starts.push(cursor);
            cursor += block_span;
        }
    }

    let total = cursor;
    let half = total * 0.5;
    for v in &mut road_starts {
        *v -= half;
    }
    for v in &mut block_starts {
        *v -= half;
    }

    (road_starts, road_widths, road_classes, block_starts, total)
}

fn subdivide_rect(
    rect: Rect2D,
    min_size: f32,
    max_size: f32,
    rng: &mut Rng,
    depth: usize,
    out: &mut Vec<Rect2D>,
) {
    const MAX_DEPTH: usize = 16;
    let w = rect.width();
    let d = rect.depth();

    if depth >= MAX_DEPTH || (w <= max_size && d <= max_size) {
        out.push(rect);
        return;
    }

    let split_vertical = if w > max_size && d > max_size {
        w >= d
    } else {
        w > max_size
    };

    if split_vertical {
        if w < min_size * 2.0 {
            out.push(rect);
            return;
        }
        let ratio = rng.range_f32(0.35, 0.65);
        let split_x = (rect.min.x + w * ratio).clamp(rect.min.x + min_size, rect.max.x - min_size);
        let left = Rect2D::new(rect.min, Vec2::new(split_x, rect.max.y));
        let right = Rect2D::new(Vec2::new(split_x, rect.min.y), rect.max);
        subdivide_rect(left, min_size, max_size, rng, depth + 1, out);
        subdivide_rect(right, min_size, max_size, rng, depth + 1, out);
    } else {
        if d < min_size * 2.0 {
            out.push(rect);
            return;
        }
        let ratio = rng.range_f32(0.35, 0.65);
        let split_z = (rect.min.y + d * ratio).clamp(rect.min.y + min_size, rect.max.y - min_size);
        let bottom = Rect2D::new(rect.min, Vec2::new(rect.max.x, split_z));
        let top = Rect2D::new(Vec2::new(rect.min.x, split_z), rect.max);
        subdivide_rect(bottom, min_size, max_size, rng, depth + 1, out);
        subdivide_rect(top, min_size, max_size, rng, depth + 1, out);
    }
}

fn closest_edge_direction(inner: Rect2D, outer: Rect2D) -> CardinalDirection {
    let dist_west = (inner.min.x - outer.min.x).abs();
    let dist_east = (outer.max.x - inner.max.x).abs();
    let dist_north = (inner.min.y - outer.min.y).abs();
    let dist_south = (outer.max.y - inner.max.y).abs();

    let mut best_dir = CardinalDirection::North;
    let mut best_dist = dist_north;

    if dist_south < best_dist {
        best_dist = dist_south;
        best_dir = CardinalDirection::South;
    }
    if dist_east < best_dist {
        best_dist = dist_east;
        best_dir = CardinalDirection::East;
    }
    if dist_west < best_dist {
        best_dir = CardinalDirection::West;
    }
    best_dir
}

/// Generates a complete deterministic city layout from `config`.
pub fn generate_city(config: &CityConfig) -> Result<CityLayout, CityConfigError> {
    config.validate()?;

    let mut rng = Rng::new(config.seed);

    let (x_road_starts, x_road_widths, x_road_classes, x_block_starts, total_w) =
        compute_axis_layout(
            config.blocks_x,
            config.block_size.x,
            config.road_width,
            config.avenue_interval,
            config.avenue_width,
        );
    let (z_road_starts, z_road_widths, z_road_classes, z_block_starts, total_d) =
        compute_axis_layout(
            config.blocks_z,
            config.block_size.y,
            config.road_width,
            config.avenue_interval,
            config.avenue_width,
        );

    let city_bounds = Rect2D::new(
        Vec2::new(-total_w * 0.5, -total_d * 0.5),
        Vec2::new(total_w * 0.5, total_d * 0.5),
    );
    let center = Vec2::ZERO;
    let max_radius = Vec2::new(total_w * 0.5, total_d * 0.5).length().max(1.0);

    // 1. Intersections
    let mut intersections = Vec::with_capacity((config.blocks_x + 1) * (config.blocks_z + 1));
    let mut intersection_id = 0u32;
    for rz in 0..=config.blocks_z {
        for rx in 0..=config.blocks_x {
            let min = Vec2::new(x_road_starts[rx], z_road_starts[rz]);
            let max = Vec2::new(
                x_road_starts[rx] + x_road_widths[rx],
                z_road_starts[rz] + z_road_widths[rz],
            );
            let is_major =
                x_road_classes[rx] == RoadClass::Avenue || z_road_classes[rz] == RoadClass::Avenue;
            intersections.push(Intersection {
                id: intersection_id,
                grid_x: rx,
                grid_z: rz,
                bounds: Rect2D::new(min, max),
                is_major,
            });
            intersection_id += 1;
        }
    }

    // 2. Road segments (non-overlapping with intersections and each other)
    let mut roads = Vec::with_capacity(
        (config.blocks_z + 1) * config.blocks_x + (config.blocks_x + 1) * config.blocks_z,
    );
    let mut road_id = 0u32;

    // Horizontal segments along X
    for rz in 0..=config.blocks_z {
        let z0 = z_road_starts[rz];
        let z1 = z0 + z_road_widths[rz];
        let z_mid = (z0 + z1) * 0.5;
        let class = z_road_classes[rz];
        let width = z_road_widths[rz];
        for &x0 in &x_block_starts {
            let x1 = x0 + config.block_size.x;
            roads.push(RoadSegment {
                id: road_id,
                orientation: RoadOrientation::Horizontal,
                class,
                bounds: Rect2D::new(Vec2::new(x0, z0), Vec2::new(x1, z1)),
                centerline_start: Vec2::new(x0, z_mid),
                centerline_end: Vec2::new(x1, z_mid),
                width,
            });
            road_id += 1;
        }
    }

    // Vertical segments along Z
    for rx in 0..=config.blocks_x {
        let x0 = x_road_starts[rx];
        let x1 = x0 + x_road_widths[rx];
        let x_mid = (x0 + x1) * 0.5;
        let class = x_road_classes[rx];
        let width = x_road_widths[rx];
        for &z0 in &z_block_starts {
            let z1 = z0 + config.block_size.y;
            roads.push(RoadSegment {
                id: road_id,
                orientation: RoadOrientation::Vertical,
                class,
                bounds: Rect2D::new(Vec2::new(x0, z0), Vec2::new(x1, z1)),
                centerline_start: Vec2::new(x_mid, z0),
                centerline_end: Vec2::new(x_mid, z1),
                width,
            });
            road_id += 1;
        }
    }

    // 3. Blocks, parcels, and building footprints
    let mut blocks = Vec::with_capacity(config.blocks_x * config.blocks_z);
    let mut parcels = Vec::new();
    let mut buildings = Vec::new();
    let mut parcel_id = 0u32;
    let mut building_id = 0u32;
    let mut sub_rects = Vec::new();

    for (bz, &z0) in z_block_starts.iter().enumerate() {
        for (bx, &x0) in x_block_starts.iter().enumerate() {
            let min = Vec2::new(x0, z0);
            let max = min + config.block_size;
            let bounds = Rect2D::new(min, max);
            let buildable_bounds = bounds.inset(config.sidewalk_width).unwrap_or(bounds);

            let block_norm_dist = (bounds.center() - center).length() / max_radius;
            let dominant_zone = config
                .zoning_weights
                .sample(block_norm_dist, rng.next_f32());

            sub_rects.clear();
            match dominant_zone {
                // Keep parks and plazas as cohesive open blocks.
                ZoneType::Park | ZoneType::Plaza => {
                    sub_rects.push(buildable_bounds);
                }
                ZoneType::Residential | ZoneType::Commercial => {
                    subdivide_rect(
                        buildable_bounds,
                        config.min_parcel_size,
                        config.max_parcel_size,
                        &mut rng,
                        0,
                        &mut sub_rects,
                    );
                }
            }

            let mut parcel_ids = Vec::with_capacity(sub_rects.len());
            for &rect in &sub_rects {
                let p_norm_dist = ((rect.center() - center).length() / max_radius).clamp(0.0, 1.0);
                let facing = closest_edge_direction(rect, buildable_bounds);
                let zone = dominant_zone;
                let id = parcel_id;
                parcel_id += 1;
                parcel_ids.push(id);

                parcels.push(Parcel {
                    id,
                    block_x: bx,
                    block_z: bz,
                    zone,
                    bounds: rect,
                    facing,
                    distance_from_center: p_norm_dist,
                });

                if matches!(zone, ZoneType::Residential | ZoneType::Commercial) {
                    let setback = match zone {
                        ZoneType::Commercial => rng.range_f32(1.0, 2.5),
                        ZoneType::Residential => rng.range_f32(1.5, 3.5),
                        ZoneType::Park | ZoneType::Plaza => 0.0,
                    };
                    if let Some(fp_bounds) = rect.inset(setback)
                        && fp_bounds.width() >= 2.0
                        && fp_bounds.depth() >= 2.0
                    {
                        let height =
                            config
                                .height_profile
                                .evaluate(p_norm_dist, zone, rng.next_f32());
                        let floors = (height / config.floor_height).round().max(1.0) as u32;
                        let has_podium = zone == ZoneType::Commercial && floors >= 8;
                        let roof_style = match zone {
                            ZoneType::Commercial => {
                                if floors >= 12 {
                                    RoofStyle::Stepped
                                } else {
                                    RoofStyle::Flat
                                }
                            }
                            ZoneType::Residential => {
                                let roll = rng.next_f32();
                                if fp_bounds.width() >= 18.0
                                    && fp_bounds.depth() >= 18.0
                                    && roll < 0.25
                                {
                                    RoofStyle::Courtyard
                                } else if roll < 0.65 {
                                    RoofStyle::Gabled
                                } else {
                                    RoofStyle::Flat
                                }
                            }
                            ZoneType::Park | ZoneType::Plaza => RoofStyle::Flat,
                        };

                        buildings.push(BuildingFootprint {
                            id: building_id,
                            parcel_id: id,
                            zone,
                            bounds: fp_bounds,
                            height,
                            floors,
                            setback,
                            has_podium,
                            roof_style,
                        });
                        building_id += 1;
                    }
                }
            }

            blocks.push(CityBlock {
                grid_x: bx,
                grid_z: bz,
                bounds,
                buildable_bounds,
                dominant_zone,
                parcel_ids,
            });
        }
    }

    Ok(CityLayout {
        config: config.clone(),
        bounds: city_bounds,
        center,
        roads,
        intersections,
        blocks,
        parcels,
        buildings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_generation_identical_output() {
        let cfg = CityConfig {
            seed: 123456,
            blocks_x: 5,
            blocks_z: 4,
            ..CityConfig::default()
        };
        let a = generate_city(&cfg).expect("valid config");
        let b = generate_city(&cfg).expect("valid config");
        assert_eq!(a, b);
    }

    #[test]
    fn different_seeds_produce_different_layouts() {
        let a = generate_city(&CityConfig {
            seed: 1,
            ..CityConfig::default()
        })
        .expect("valid config");
        let b = generate_city(&CityConfig {
            seed: 2,
            ..CityConfig::default()
        })
        .expect("valid config");
        assert_ne!(a.buildings, b.buildings);
    }

    #[test]
    fn grid_counts_and_avenues_match_config() {
        let cfg = CityConfig {
            blocks_x: 6,
            blocks_z: 4,
            avenue_interval: 3,
            ..CityConfig::default()
        };
        let city = generate_city(&cfg).expect("valid config");
        assert_eq!(city.blocks.len(), 24);
        assert_eq!(city.intersections.len(), 7 * 5);
        let expected_roads = (4 + 1) * 6 + (6 + 1) * 4;
        assert_eq!(city.roads.len(), expected_roads);
        assert!(city.roads.iter().any(|r| r.class == RoadClass::Avenue));
        assert!(city.roads.iter().any(|r| r.class == RoadClass::Local));
        assert!(city.intersections.iter().any(|i| i.is_major));
    }

    #[test]
    fn roads_intersections_and_blocks_do_not_overlap() {
        let city = generate_city(&CityConfig {
            blocks_x: 4,
            blocks_z: 4,
            avenue_interval: 2,
            ..CityConfig::default()
        })
        .expect("valid config");

        for block in &city.blocks {
            for road in &city.roads {
                assert!(
                    !block.bounds.intersects(&road.bounds),
                    "block {:?} overlaps road {}",
                    (block.grid_x, block.grid_z),
                    road.id
                );
            }
            for ix in &city.intersections {
                assert!(
                    !block.bounds.intersects(&ix.bounds),
                    "block {:?} overlaps intersection {}",
                    (block.grid_x, block.grid_z),
                    ix.id
                );
            }
        }

        for i in 0..city.roads.len() {
            for j in (i + 1)..city.roads.len() {
                assert!(
                    !city.roads[i].bounds.intersects(&city.roads[j].bounds),
                    "road {} overlaps road {}",
                    city.roads[i].id,
                    city.roads[j].id
                );
            }
        }

        for road in &city.roads {
            for ix in &city.intersections {
                assert!(
                    !road.bounds.intersects(&ix.bounds),
                    "road {} overlaps intersection {}",
                    road.id,
                    ix.id
                );
            }
        }
    }

    #[test]
    fn parcels_cover_block_area_without_overlap() {
        let city = generate_city(&CityConfig::default()).expect("valid config");

        for block in &city.blocks {
            let block_parcels: Vec<&Parcel> = city
                .parcels
                .iter()
                .filter(|p| p.block_x == block.grid_x && p.block_z == block.grid_z)
                .collect();
            assert_eq!(block_parcels.len(), block.parcel_ids.len());

            let parcel_area: f32 = block_parcels.iter().map(|p| p.bounds.area()).sum();
            let diff = (parcel_area - block.buildable_bounds.area()).abs();
            assert!(
                diff < 0.01,
                "parcel area mismatch in block {:?}: {} vs {}",
                (block.grid_x, block.grid_z),
                parcel_area,
                block.buildable_bounds.area()
            );

            for i in 0..block_parcels.len() {
                for j in (i + 1)..block_parcels.len() {
                    assert!(
                        !block_parcels[i].bounds.intersects(&block_parcels[j].bounds),
                        "overlapping parcels {} and {}",
                        block_parcels[i].id,
                        block_parcels[j].id
                    );
                }
            }
        }
    }

    #[test]
    fn buildings_respect_zoning_and_parcel_bounds() {
        let city = generate_city(&CityConfig {
            blocks_x: 8,
            blocks_z: 8,
            seed: 99,
            ..CityConfig::default()
        })
        .expect("valid config");

        assert!(!city.buildings.is_empty());
        for b in &city.buildings {
            assert!(matches!(
                b.zone,
                ZoneType::Residential | ZoneType::Commercial
            ));
            let parcel = &city.parcels[b.parcel_id as usize];
            assert_eq!(parcel.id, b.parcel_id);
            assert!(b.bounds.min.x >= parcel.bounds.min.x);
            assert!(b.bounds.min.y >= parcel.bounds.min.y);
            assert!(b.bounds.max.x <= parcel.bounds.max.x);
            assert!(b.bounds.max.y <= parcel.bounds.max.y);
            assert!(b.height >= city.config.height_profile.min_height);
            assert!(b.floors >= 1);
        }

        // Open zones must never receive building footprints.
        for p in city
            .parcels_in_zone(ZoneType::Park)
            .into_iter()
            .chain(city.parcels_in_zone(ZoneType::Plaza))
        {
            assert!(city.buildings.iter().all(|b| b.parcel_id != p.id));
        }
    }

    #[test]
    fn height_profile_is_taller_near_center() {
        let profile = HeightProfile {
            min_height: 8.0,
            max_height: 100.0,
            center_bias: 1.0,
            falloff_exponent: 1.5,
            commercial_multiplier: 1.0,
            residential_multiplier: 0.5,
            jitter: 0.0,
        };
        let core_com = profile.evaluate(0.0, ZoneType::Commercial, 0.5);
        let mid_com = profile.evaluate(0.5, ZoneType::Commercial, 0.5);
        let edge_com = profile.evaluate(1.0, ZoneType::Commercial, 0.5);
        assert!(core_com > mid_com);
        assert!(mid_com > edge_com);
        assert!((edge_com - 8.0).abs() < 1e-4);

        let core_res = profile.evaluate(0.0, ZoneType::Residential, 0.5);
        assert!(core_com > core_res);
        assert_eq!(profile.evaluate(0.0, ZoneType::Park, 0.5), 0.0);
        assert_eq!(profile.evaluate(0.0, ZoneType::Plaza, 0.5), 0.0);
    }

    #[test]
    fn stats_and_queries_match_layout() {
        let city = generate_city(&CityConfig {
            blocks_x: 5,
            blocks_z: 5,
            seed: 7,
            ..CityConfig::default()
        })
        .expect("valid config");
        let stats = city.stats();

        assert_eq!(stats.total_blocks, 25);
        assert_eq!(stats.total_roads, city.roads.len());
        assert_eq!(stats.total_intersections, city.intersections.len());
        assert_eq!(stats.total_parcels, city.parcels.len());
        assert_eq!(stats.total_buildings, city.buildings.len());
        assert_eq!(
            stats.residential_parcels
                + stats.commercial_parcels
                + stats.park_parcels
                + stats.plaza_parcels,
            stats.total_parcels
        );
        let total_area =
            stats.total_road_area + city.blocks.iter().map(|b| b.bounds.area()).sum::<f32>();
        assert!((total_area - city.bounds.area()).abs() < 0.1);

        if let Some(p) = city.parcels.first() {
            let found = city.find_parcel_at(p.bounds.center());
            assert_eq!(found.map(|x| x.id), Some(p.id));
        }
        if let Some(r) = city.roads.first() {
            let found = city.find_road_at(r.bounds.center());
            assert_eq!(found.map(|x| x.id), Some(r.id));
        }
    }

    #[test]
    fn json_round_trip_preserves_layout() {
        let city = generate_city(&CityConfig {
            blocks_x: 3,
            blocks_z: 3,
            seed: 2025,
            ..CityConfig::default()
        })
        .expect("valid config");
        let json = city.to_json().expect("serialize");
        let restored = CityLayout::from_json(&json).expect("deserialize");
        assert_eq!(city, restored);
    }

    #[test]
    fn validation_rejects_invalid_configs() {
        let cfg = CityConfig {
            blocks_x: 0,
            ..CityConfig::default()
        };
        assert!(matches!(
            generate_city(&cfg),
            Err(CityConfigError::InvalidGridSize { .. })
        ));

        let cfg = CityConfig {
            sidewalk_width: 30.0,
            ..CityConfig::default()
        };
        assert_eq!(
            generate_city(&cfg),
            Err(CityConfigError::SidewalkExceedsBlock)
        );

        let cfg = CityConfig {
            min_parcel_size: 40.0,
            max_parcel_size: 20.0,
            ..CityConfig::default()
        };
        assert!(matches!(
            generate_city(&cfg),
            Err(CityConfigError::InvalidParcelSizeRange { .. })
        ));

        let cfg = CityConfig {
            zoning_weights: ZoningWeights {
                residential: 0.0,
                commercial: 0.0,
                park: 0.0,
                plaza: 0.0,
                downtown_commercial_boost: 0.0,
            },
            ..CityConfig::default()
        };
        assert_eq!(
            generate_city(&cfg),
            Err(CityConfigError::InvalidZoningWeights)
        );

        let mut cfg = CityConfig::default();
        cfg.height_profile.min_height = 50.0;
        cfg.height_profile.max_height = 10.0;
        assert_eq!(
            generate_city(&cfg),
            Err(CityConfigError::InvalidHeightProfile)
        );
    }
}
