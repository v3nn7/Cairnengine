//! Network synchronization primitives for entity state replication.
//!
//! Provides three self-contained building blocks:
//! - **Quantization helpers**: bounded fixed-point scalar/vector quantization and
//!   smallest-three quaternion packing.
//! - **Snapshot delta encoder/decoder**: deterministic field-masked deltas between
//!   [`WorldSnapshot`] values with JSON serialization helpers and a bounded
//!   [`DeltaHistory`] buffer.
//! - **Sphere-based interest management**: enter/exit hysteresis filtering for
//!   snapshots and deltas per client observer.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Unique network entity identifier.
pub type NetworkEntityId = u64;

/// Unique connected client identifier.
pub type ClientId = u64;

/// Field mask bit indicating position changed in an [`EntityDelta`].
pub const DELTA_POSITION: u8 = 1 << 0;
/// Field mask bit indicating rotation changed in an [`EntityDelta`].
pub const DELTA_ROTATION: u8 = 1 << 1;
/// Field mask bit indicating linear velocity changed in an [`EntityDelta`].
pub const DELTA_VELOCITY: u8 = 1 << 2;
/// Field mask bit indicating scale changed in an [`EntityDelta`].
pub const DELTA_SCALE: u8 = 1 << 3;
/// Field mask bit indicating state flags changed in an [`EntityDelta`].
pub const DELTA_FLAGS: u8 = 1 << 4;

const SMALLEST_THREE_MAX: f32 = core::f32::consts::FRAC_1_SQRT_2;

/// Configuration controlling quantization ranges and delta suppression.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct QuantizationConfig {
    /// Maximum absolute position coordinate represented in meters.
    pub position_range: f32,
    /// Maximum absolute linear velocity component represented in meters/second.
    pub velocity_range: f32,
    /// Maximum absolute scale component represented.
    pub scale_range: f32,
}

impl Default for QuantizationConfig {
    fn default() -> Self {
        Self {
            position_range: 1024.0,
            velocity_range: 128.0,
            scale_range: 64.0,
        }
    }
}

impl QuantizationConfig {
    /// Returns true if all configured ranges are finite and strictly positive.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.position_range.is_finite()
            && self.position_range > 0.0
            && self.velocity_range.is_finite()
            && self.velocity_range > 0.0
            && self.scale_range.is_finite()
            && self.scale_range > 0.0
    }
}

/// Quantizes a signed scalar in `[-range, range]` into an `i16`.
///
/// Non-finite inputs map to `0`. If `range` is non-positive or non-finite, returns `0`.
#[must_use]
pub fn quantize_scalar_i16(value: f32, range: f32) -> i16 {
    if !value.is_finite() || !range.is_finite() || range <= 0.0 {
        return 0;
    }
    let normalized = (value / range).clamp(-1.0, 1.0);
    let scaled = (normalized * f32::from(i16::MAX)).round();
    scaled as i16
}

/// Dequantizes an `i16` produced by [`quantize_scalar_i16`] back into `[-range, range]`.
///
/// If `range` is non-positive or non-finite, returns `0.0`.
#[must_use]
pub fn dequantize_scalar_i16(q: i16, range: f32) -> f32 {
    if !range.is_finite() || range <= 0.0 {
        return 0.0;
    }
    (f32::from(q) / f32::from(i16::MAX)).clamp(-1.0, 1.0) * range
}

/// Quantizes a unit scalar in `[0.0, 1.0]` into a `u16`.
///
/// Non-finite inputs map to `0`.
#[must_use]
pub fn quantize_unit_u16(value: f32) -> u16 {
    if !value.is_finite() {
        return 0;
    }
    (value.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16
}

/// Dequantizes a `u16` produced by [`quantize_unit_u16`] back into `[0.0, 1.0]`.
#[must_use]
pub fn dequantize_unit_u16(q: u16) -> f32 {
    f32::from(q) / f32::from(u16::MAX)
}

/// Quantizes a [`Vec3`] component-wise into `[i16; 3]`.
#[must_use]
pub fn quantize_vec3_i16(v: Vec3, range: f32) -> [i16; 3] {
    [
        quantize_scalar_i16(v.x, range),
        quantize_scalar_i16(v.y, range),
        quantize_scalar_i16(v.z, range),
    ]
}

/// Dequantizes `[i16; 3]` component-wise back into a [`Vec3`].
#[must_use]
pub fn dequantize_vec3_i16(q: [i16; 3], range: f32) -> Vec3 {
    Vec3::new(
        dequantize_scalar_i16(q[0], range),
        dequantize_scalar_i16(q[1], range),
        dequantize_scalar_i16(q[2], range),
    )
}

/// Smallest-three compressed representation of a unit quaternion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantizedQuat {
    /// Index (`0..=3`) of the omitted largest-magnitude component (`x, y, z, w`).
    pub largest_index: u8,
    /// Quantized values for the remaining three components in `[-1/sqrt(2), 1/sqrt(2)]`.
    pub components: [i16; 3],
}

impl QuantizedQuat {
    /// Packs a quaternion into smallest-three form.
    ///
    /// Non-finite or zero-length quaternions fall back to identity.
    #[must_use]
    pub fn pack(q: Quat) -> Self {
        let len_sq = q.length_squared();
        let unit = if len_sq.is_finite() && len_sq > 1e-12 {
            q / len_sq.sqrt()
        } else {
            Quat::IDENTITY
        };
        let arr = [unit.x, unit.y, unit.z, unit.w];

        let mut largest_index = 0usize;
        let mut largest_abs = arr[0].abs();
        for (i, &c) in arr.iter().enumerate().skip(1) {
            if c.abs() > largest_abs {
                largest_abs = c.abs();
                largest_index = i;
            }
        }

        // Canonicalize sign so the omitted largest component is always non-negative.
        let sign = if arr[largest_index] < 0.0 { -1.0 } else { 1.0 };
        let mut components = [0i16; 3];
        let mut out = 0usize;
        for (i, &c) in arr.iter().enumerate() {
            if i == largest_index {
                continue;
            }
            components[out] = quantize_scalar_i16(c * sign, SMALLEST_THREE_MAX);
            out += 1;
        }

        Self {
            largest_index: largest_index as u8,
            components,
        }
    }

    /// Unpacks the compressed quaternion back into a normalized [`Quat`].
    #[must_use]
    pub fn unpack(self) -> Quat {
        let largest = usize::from(self.largest_index.min(3));
        let mut arr = [0.0f32; 4];
        let mut sum_sq = 0.0f32;
        let mut src = 0usize;
        for (i, slot) in arr.iter_mut().enumerate() {
            if i == largest {
                continue;
            }
            let v = dequantize_scalar_i16(self.components[src], SMALLEST_THREE_MAX);
            *slot = v;
            sum_sq += v * v;
            src += 1;
        }
        arr[largest] = (1.0 - sum_sq).max(0.0).sqrt();
        let q = Quat::from_xyzw(arr[0], arr[1], arr[2], arr[3]);
        let len_sq = q.length_squared();
        if len_sq.is_finite() && len_sq > 1e-12 {
            q / len_sq.sqrt()
        } else {
            Quat::IDENTITY
        }
    }
}

/// Uncompressed replicated state for a single entity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntityState {
    /// World-space position `[x, y, z]`.
    pub position: [f32; 3],
    /// World-space orientation quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Linear velocity `[x, y, z]`.
    pub velocity: [f32; 3],
    /// Local/world scale `[x, y, z]`.
    pub scale: [f32; 3],
    /// Bitfield for gameplay or replication flags.
    pub flags: u32,
}

impl Default for EntityState {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            velocity: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            flags: 0,
        }
    }
}

impl EntityState {
    /// Constructs an [`EntityState`] from `glam` math types.
    #[must_use]
    pub fn new(position: Vec3, rotation: Quat, velocity: Vec3, scale: Vec3, flags: u32) -> Self {
        Self {
            position: position.to_array(),
            rotation: rotation.to_array(),
            velocity: velocity.to_array(),
            scale: scale.to_array(),
            flags,
        }
    }

    /// Returns position as a [`Vec3`].
    #[must_use]
    pub fn position_vec3(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }

    /// Returns rotation as a [`Quat`].
    #[must_use]
    pub fn rotation_quat(&self) -> Quat {
        Quat::from_array(self.rotation)
    }

    /// Returns velocity as a [`Vec3`].
    #[must_use]
    pub fn velocity_vec3(&self) -> Vec3 {
        Vec3::from_array(self.velocity)
    }

    /// Returns scale as a [`Vec3`].
    #[must_use]
    pub fn scale_vec3(&self) -> Vec3 {
        Vec3::from_array(self.scale)
    }

    /// Quantizes this state according to `config`.
    #[must_use]
    pub fn quantize(&self, config: &QuantizationConfig) -> QuantizedEntityState {
        QuantizedEntityState {
            position: quantize_vec3_i16(self.position_vec3(), config.position_range),
            rotation: QuantizedQuat::pack(self.rotation_quat()),
            velocity: quantize_vec3_i16(self.velocity_vec3(), config.velocity_range),
            scale: quantize_vec3_i16(self.scale_vec3(), config.scale_range),
            flags: self.flags,
        }
    }
}

/// Compact quantized representation of an [`EntityState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuantizedEntityState {
    /// Quantized world-space position.
    pub position: [i16; 3],
    /// Smallest-three quantized orientation quaternion.
    pub rotation: QuantizedQuat,
    /// Quantized linear velocity.
    pub velocity: [i16; 3],
    /// Quantized scale.
    pub scale: [i16; 3],
    /// Gameplay or replication flags.
    pub flags: u32,
}

impl QuantizedEntityState {
    /// Dequantizes back into an [`EntityState`] using `config`.
    #[must_use]
    pub fn dequantize(&self, config: &QuantizationConfig) -> EntityState {
        EntityState::new(
            dequantize_vec3_i16(self.position, config.position_range),
            self.rotation.unpack(),
            dequantize_vec3_i16(self.velocity, config.velocity_range),
            dequantize_vec3_i16(self.scale, config.scale_range),
            self.flags,
        )
    }
}

/// Deterministic snapshot of all replicated entities at a simulation tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldSnapshot {
    /// Simulation tick number.
    pub tick: u64,
    /// Entity states keyed by [`NetworkEntityId`].
    pub entities: BTreeMap<NetworkEntityId, EntityState>,
}

impl WorldSnapshot {
    /// Creates an empty snapshot for `tick`.
    #[must_use]
    pub fn new(tick: u64) -> Self {
        Self {
            tick,
            entities: BTreeMap::new(),
        }
    }

    /// Inserts or replaces an entity's state.
    pub fn insert(&mut self, id: NetworkEntityId, state: EntityState) -> Option<EntityState> {
        self.entities.insert(id, state)
    }

    /// Removes an entity from the snapshot.
    pub fn remove(&mut self, id: NetworkEntityId) -> Option<EntityState> {
        self.entities.remove(&id)
    }

    /// Returns a quantized view of all entities in this snapshot.
    #[must_use]
    pub fn quantize(
        &self,
        config: &QuantizationConfig,
    ) -> BTreeMap<NetworkEntityId, QuantizedEntityState> {
        self.entities
            .iter()
            .map(|(&id, state)| (id, state.quantize(config)))
            .collect()
    }
}

/// Sparse per-entity delta storing only quantized fields that changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityDelta {
    /// Bitmask of `DELTA_*` constants describing which fields are present.
    pub mask: u8,
    /// Updated quantized position when [`DELTA_POSITION`] is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[i16; 3]>,
    /// Updated quantized rotation when [`DELTA_ROTATION`] is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation: Option<QuantizedQuat>,
    /// Updated quantized velocity when [`DELTA_VELOCITY`] is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub velocity: Option<[i16; 3]>,
    /// Updated quantized scale when [`DELTA_SCALE`] is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<[i16; 3]>,
    /// Updated flags when [`DELTA_FLAGS`] is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
}

impl EntityDelta {
    /// Computes a quantized diff between `prev` and `next`. Returns `None` if identical.
    #[must_use]
    pub fn diff(prev: &QuantizedEntityState, next: &QuantizedEntityState) -> Option<Self> {
        let mut mask = 0u8;
        let position = if prev.position != next.position {
            mask |= DELTA_POSITION;
            Some(next.position)
        } else {
            None
        };
        let rotation = if prev.rotation != next.rotation {
            mask |= DELTA_ROTATION;
            Some(next.rotation)
        } else {
            None
        };
        let velocity = if prev.velocity != next.velocity {
            mask |= DELTA_VELOCITY;
            Some(next.velocity)
        } else {
            None
        };
        let scale = if prev.scale != next.scale {
            mask |= DELTA_SCALE;
            Some(next.scale)
        } else {
            None
        };
        let flags = if prev.flags != next.flags {
            mask |= DELTA_FLAGS;
            Some(next.flags)
        } else {
            None
        };

        if mask == 0 {
            None
        } else {
            Some(Self {
                mask,
                position,
                rotation,
                velocity,
                scale,
                flags,
            })
        }
    }

    /// Applies this delta onto `state`, returning the updated quantized state.
    pub fn apply(&self, state: &mut QuantizedEntityState) -> Result<(), DeltaError> {
        if self.mask & DELTA_POSITION != 0 {
            state.position = self
                .position
                .ok_or(DeltaError::MissingDeltaField("position"))?;
        }
        if self.mask & DELTA_ROTATION != 0 {
            state.rotation = self
                .rotation
                .ok_or(DeltaError::MissingDeltaField("rotation"))?;
        }
        if self.mask & DELTA_VELOCITY != 0 {
            state.velocity = self
                .velocity
                .ok_or(DeltaError::MissingDeltaField("velocity"))?;
        }
        if self.mask & DELTA_SCALE != 0 {
            state.scale = self.scale.ok_or(DeltaError::MissingDeltaField("scale"))?;
        }
        if self.mask & DELTA_FLAGS != 0 {
            state.flags = self.flags.ok_or(DeltaError::MissingDeltaField("flags"))?;
        }
        Ok(())
    }

    /// Returns true if no fields changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mask == 0
    }
}

/// Delta payload transforming a baseline [`WorldSnapshot`] into a target tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDelta {
    /// Tick of the baseline snapshot this delta is encoded against.
    /// `None` indicates a full baseline snapshot (all entities in `spawned`).
    pub base_tick: Option<u64>,
    /// Target simulation tick produced after applying this delta.
    pub target_tick: u64,
    /// Newly spawned entities with full quantized initial state.
    pub spawned: BTreeMap<NetworkEntityId, QuantizedEntityState>,
    /// Existing entities with at least one changed quantized field.
    pub updated: BTreeMap<NetworkEntityId, EntityDelta>,
    /// Entity IDs removed since `base_tick`.
    pub despawned: Vec<NetworkEntityId>,
}

impl SnapshotDelta {
    /// Returns true when the delta contains no spawns, updates, or despawns.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.spawned.is_empty() && self.updated.is_empty() && self.despawned.is_empty()
    }
}

/// Errors produced when encoding or decoding snapshot deltas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeltaError {
    /// Quantization configuration contains non-finite or non-positive ranges.
    InvalidQuantizationConfig,
    /// The supplied baseline snapshot tick does not match `delta.base_tick`.
    BaseTickMismatch { expected: u64, actual: u64 },
    /// An update referenced an entity that does not exist in the baseline snapshot.
    UnknownEntity(NetworkEntityId),
    /// A bit was set in [`EntityDelta::mask`] without the corresponding field value.
    MissingDeltaField(&'static str),
}

impl fmt::Display for DeltaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidQuantizationConfig => {
                write!(
                    f,
                    "quantization ranges must be finite and strictly positive"
                )
            }
            Self::BaseTickMismatch { expected, actual } => {
                write!(
                    f,
                    "baseline tick mismatch: expected {expected}, got {actual}"
                )
            }
            Self::UnknownEntity(id) => write!(f, "delta updated unknown entity {id}"),
            Self::MissingDeltaField(field) => {
                write!(
                    f,
                    "delta mask set for '{field}' but field payload is missing"
                )
            }
        }
    }
}

impl std::error::Error for DeltaError {}

/// Encodes a full baseline snapshot as a [`SnapshotDelta`] with `base_tick = None`.
pub fn encode_full_snapshot(
    target: &WorldSnapshot,
    config: &QuantizationConfig,
) -> Result<SnapshotDelta, DeltaError> {
    if !config.is_valid() {
        return Err(DeltaError::InvalidQuantizationConfig);
    }
    Ok(SnapshotDelta {
        base_tick: None,
        target_tick: target.tick,
        spawned: target.quantize(config),
        updated: BTreeMap::new(),
        despawned: Vec::new(),
    })
}

/// Encodes a quantized delta from `base` to `target`.
pub fn encode_delta(
    base: &WorldSnapshot,
    target: &WorldSnapshot,
    config: &QuantizationConfig,
) -> Result<SnapshotDelta, DeltaError> {
    if !config.is_valid() {
        return Err(DeltaError::InvalidQuantizationConfig);
    }

    let mut spawned = BTreeMap::new();
    let mut updated = BTreeMap::new();
    let mut despawned = Vec::new();

    for (&id, target_state) in &target.entities {
        let target_q = target_state.quantize(config);
        match base.entities.get(&id) {
            None => {
                spawned.insert(id, target_q);
            }
            Some(base_state) => {
                let base_q = base_state.quantize(config);
                if let Some(entity_delta) = EntityDelta::diff(&base_q, &target_q) {
                    updated.insert(id, entity_delta);
                }
            }
        }
    }

    for &id in base.entities.keys() {
        if !target.entities.contains_key(&id) {
            despawned.push(id);
        }
    }

    Ok(SnapshotDelta {
        base_tick: Some(base.tick),
        target_tick: target.tick,
        spawned,
        updated,
        despawned,
    })
}

/// Decodes `delta` against `base` (or empty world when `delta.base_tick` is `None`).
/// The baseline may be a raw simulation snapshot and is quantized before use.
pub fn decode_delta(
    base: Option<&WorldSnapshot>,
    delta: &SnapshotDelta,
    config: &QuantizationConfig,
) -> Result<WorldSnapshot, DeltaError> {
    if !config.is_valid() {
        return Err(DeltaError::InvalidQuantizationConfig);
    }

    let entities = match delta.base_tick {
        None => BTreeMap::new(),
        Some(expected) => {
            let base_snapshot = base.ok_or(DeltaError::BaseTickMismatch {
                expected,
                actual: u64::MAX,
            })?;
            if base_snapshot.tick != expected {
                return Err(DeltaError::BaseTickMismatch {
                    expected,
                    actual: base_snapshot.tick,
                });
            }
            base_snapshot
                .entities
                .iter()
                .map(|(&id, state)| (id, state.quantize(config).dequantize(config)))
                .collect()
        }
    };

    apply_replica_delta(entities, delta, config)
}

/// Apply changes to a validated, already decoded baseline. Avoid quantizing
/// unchanged fields again when receiving a chain of updates on the wire.
pub(crate) fn apply_replica_delta(
    mut entities: BTreeMap<NetworkEntityId, EntityState>,
    delta: &SnapshotDelta,
    config: &QuantizationConfig,
) -> Result<WorldSnapshot, DeltaError> {
    for &id in &delta.despawned {
        entities.remove(&id);
    }

    for (&id, entity_delta) in &delta.updated {
        let state = entities.get_mut(&id).ok_or(DeltaError::UnknownEntity(id))?;
        let mut packed = state.quantize(config);
        entity_delta.apply(&mut packed)?;
        let changed = packed.dequantize(config);
        // Repacking an unchanged rotation can select a different largest
        // component near a tie. Only install fields sent by the host.
        if entity_delta.mask & DELTA_POSITION != 0 {
            state.position = changed.position;
        }
        if entity_delta.mask & DELTA_ROTATION != 0 {
            state.rotation = changed.rotation;
        }
        if entity_delta.mask & DELTA_VELOCITY != 0 {
            state.velocity = changed.velocity;
        }
        if entity_delta.mask & DELTA_SCALE != 0 {
            state.scale = changed.scale;
        }
        if entity_delta.mask & DELTA_FLAGS != 0 {
            state.flags = changed.flags;
        }
    }

    for (&id, &spawn_state) in &delta.spawned {
        entities.insert(id, spawn_state.dequantize(config));
    }

    Ok(WorldSnapshot {
        tick: delta.target_tick,
        entities,
    })
}

/// Serializes a [`SnapshotDelta`] to compact JSON.
pub fn encode_delta_json(delta: &SnapshotDelta) -> Result<String, serde_json::Error> {
    serde_json::to_string(delta)
}

/// Deserializes a [`SnapshotDelta`] from JSON.
pub fn decode_delta_json(json: &str) -> Result<SnapshotDelta, serde_json::Error> {
    serde_json::from_str(json)
}

/// Bounded history of recent [`WorldSnapshot`]s keyed by simulation tick.
#[derive(Debug, Clone)]
pub struct DeltaHistory {
    max_snapshots: usize,
    snapshots: BTreeMap<u64, WorldSnapshot>,
}

impl DeltaHistory {
    /// Creates a history retaining at most `max_snapshots` entries (clamped to >= 1).
    #[must_use]
    pub fn new(max_snapshots: usize) -> Self {
        Self {
            max_snapshots: max_snapshots.max(1),
            snapshots: BTreeMap::new(),
        }
    }

    /// Inserts a snapshot and evicts the oldest snapshots if over capacity.
    pub fn push(&mut self, snapshot: WorldSnapshot) {
        self.snapshots.insert(snapshot.tick, snapshot);
        while self.snapshots.len() > self.max_snapshots {
            if let Some((&oldest_tick, _)) = self.snapshots.first_key_value() {
                self.snapshots.remove(&oldest_tick);
            } else {
                break;
            }
        }
    }

    /// Looks up a snapshot by tick.
    #[must_use]
    pub fn get(&self, tick: u64) -> Option<&WorldSnapshot> {
        self.snapshots.get(&tick)
    }

    /// Returns the most recent snapshot stored, if any.
    #[must_use]
    pub fn latest(&self) -> Option<&WorldSnapshot> {
        self.snapshots.last_key_value().map(|(_, s)| s)
    }

    /// Removes all snapshots strictly older than `min_tick`.
    pub fn prune_before(&mut self, min_tick: u64) {
        self.snapshots.retain(|&tick, _| tick >= min_tick);
    }

    /// Number of snapshots currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    /// Returns true if no snapshots are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }
}

/// Axis-independent sphere volume used for spatial interest queries.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InterestSphere {
    /// World-space sphere center `[x, y, z]`.
    pub center: [f32; 3],
    /// Non-negative sphere radius.
    pub radius: f32,
}

impl InterestSphere {
    /// Creates an [`InterestSphere`]. Negative or non-finite radii are clamped to `0.0`.
    #[must_use]
    pub fn new(center: Vec3, radius: f32) -> Self {
        let safe_radius = if radius.is_finite() && radius > 0.0 {
            radius
        } else {
            0.0
        };
        Self {
            center: center.to_array(),
            radius: safe_radius,
        }
    }

    /// Returns center as a [`Vec3`].
    #[must_use]
    pub fn center_vec3(&self) -> Vec3 {
        Vec3::from_array(self.center)
    }

    /// Returns the squared distance from the sphere center to `point`.
    #[must_use]
    pub fn distance_sq(&self, point: Vec3) -> f32 {
        self.center_vec3().distance_squared(point)
    }

    /// Returns true if `point` lies inside or on the boundary of this sphere.
    #[must_use]
    pub fn contains(&self, point: Vec3) -> bool {
        if !point.is_finite() || !self.center_vec3().is_finite() {
            return false;
        }
        self.distance_sq(point) <= self.radius * self.radius
    }

    /// Returns true if this sphere overlaps or touches `other`.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        let sum_r = self.radius + other.radius;
        self.distance_sq(other.center_vec3()) <= sum_r * sum_r
    }
}

/// Visibility transition result for a single client after an interest update.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterestUpdate {
    /// Entities that newly entered the client's interest sphere.
    pub entered: Vec<NetworkEntityId>,
    /// Entities that remained visible to the client.
    pub stayed: Vec<NetworkEntityId>,
    /// Entities that exited the client's interest sphere or were removed.
    pub exited: Vec<NetworkEntityId>,
}

/// Per-client interest configuration with enter/exit hysteresis radii.
#[derive(Debug, Clone)]
struct ClientInterest {
    center: Vec3,
    enter_radius: f32,
    exit_radius: f32,
    visible: BTreeSet<NetworkEntityId>,
}

/// Tracks world entity positions and filters replication traffic per client sphere.
#[derive(Debug, Clone, Default)]
pub struct InterestManager {
    entities: BTreeMap<NetworkEntityId, Vec3>,
    clients: BTreeMap<ClientId, ClientInterest>,
}

impl InterestManager {
    /// Creates an empty [`InterestManager`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or updates the world position of an entity.
    pub fn set_entity_position(&mut self, id: NetworkEntityId, position: Vec3) {
        self.entities.insert(id, position);
    }

    /// Removes an entity from interest tracking.
    pub fn remove_entity(&mut self, id: NetworkEntityId) -> Option<Vec3> {
        self.entities.remove(&id)
    }

    /// Configures a client's interest sphere.
    ///
    /// `exit_radius` is automatically raised to at least `enter_radius` so hysteresis
    /// remains well-formed.
    pub fn set_client_interest(
        &mut self,
        client_id: ClientId,
        center: Vec3,
        enter_radius: f32,
        exit_radius: f32,
    ) {
        let enter = if enter_radius.is_finite() && enter_radius > 0.0 {
            enter_radius
        } else {
            0.0
        };
        let exit = if exit_radius.is_finite() && exit_radius >= enter {
            exit_radius
        } else {
            enter
        };
        let entry = self
            .clients
            .entry(client_id)
            .or_insert_with(|| ClientInterest {
                center,
                enter_radius: enter,
                exit_radius: exit,
                visible: BTreeSet::new(),
            });
        entry.center = center;
        entry.enter_radius = enter;
        entry.exit_radius = exit;
    }

    /// Removes a client and its tracked visibility set.
    pub fn remove_client(&mut self, client_id: ClientId) -> bool {
        self.clients.remove(&client_id).is_some()
    }

    /// Returns all entity IDs currently inside `sphere`, sorted by ID.
    #[must_use]
    pub fn query_sphere(&self, sphere: &InterestSphere) -> Vec<NetworkEntityId> {
        self.entities
            .iter()
            .filter_map(|(&id, &pos)| sphere.contains(pos).then_some(id))
            .collect()
    }

    /// Returns the entity IDs currently visible to `client_id`.
    #[must_use]
    pub fn visible_entities(&self, client_id: ClientId) -> Option<&BTreeSet<NetworkEntityId>> {
        self.clients.get(&client_id).map(|c| &c.visible)
    }

    /// Recomputes visibility for `client_id` using enter/exit hysteresis radii.
    pub fn update_client(&mut self, client_id: ClientId) -> Option<InterestUpdate> {
        let client = self.clients.get_mut(&client_id)?;
        let enter_sphere = InterestSphere::new(client.center, client.enter_radius);
        let exit_sphere = InterestSphere::new(client.center, client.exit_radius);

        let mut next_visible = BTreeSet::new();
        let mut update = InterestUpdate::default();

        for (&id, &pos) in &self.entities {
            if client.visible.contains(&id) {
                if exit_sphere.contains(pos) {
                    next_visible.insert(id);
                    update.stayed.push(id);
                } else {
                    update.exited.push(id);
                }
            } else if enter_sphere.contains(pos) {
                next_visible.insert(id);
                update.entered.push(id);
            }
        }

        // Report previously visible entities that were deleted from the world.
        for &id in &client.visible {
            if !self.entities.contains_key(&id) {
                update.exited.push(id);
            }
        }
        update.exited.sort_unstable();

        client.visible = next_visible;
        Some(update)
    }

    /// Produces a snapshot containing only entities currently visible to `client_id`.
    #[must_use]
    pub fn filter_snapshot_for_client(
        &self,
        client_id: ClientId,
        snapshot: &WorldSnapshot,
    ) -> Option<WorldSnapshot> {
        let visible = &self.clients.get(&client_id)?.visible;
        let mut filtered = WorldSnapshot::new(snapshot.tick);
        for &id in visible {
            if let Some(&state) = snapshot.entities.get(&id) {
                filtered.insert(id, state);
            }
        }
        Some(filtered)
    }

    /// Filters a [`SnapshotDelta`] to only entities visible to `client_id`.
    #[must_use]
    pub fn filter_delta_for_client(
        &self,
        client_id: ClientId,
        delta: &SnapshotDelta,
    ) -> Option<SnapshotDelta> {
        let visible = &self.clients.get(&client_id)?.visible;
        let spawned = delta
            .spawned
            .iter()
            .filter(|(id, _)| visible.contains(id))
            .map(|(&id, &state)| (id, state))
            .collect();
        let updated = delta
            .updated
            .iter()
            .filter(|(id, _)| visible.contains(id))
            .map(|(&id, d)| (id, d.clone()))
            .collect();
        let despawned = delta
            .despawned
            .iter()
            .copied()
            .filter(|id| visible.contains(id))
            .collect();

        Some(SnapshotDelta {
            base_tick: delta.base_tick,
            target_tick: delta.target_tick,
            spawned,
            updated,
            despawned,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn scalar_and_unit_quantization_edge_cases() {
        let range = 512.0;
        assert_eq!(quantize_scalar_i16(0.0, range), 0);
        assert_eq!(quantize_scalar_i16(f32::NAN, range), 0);
        assert_eq!(quantize_scalar_i16(f32::INFINITY, range), 0);
        assert_eq!(quantize_scalar_i16(10.0, 0.0), 0);
        assert_eq!(quantize_scalar_i16(10.0, -5.0), 0);
        assert_eq!(dequantize_scalar_i16(100, 0.0), 0.0);

        let clamped_hi = dequantize_scalar_i16(quantize_scalar_i16(9999.0, range), range);
        let clamped_lo = dequantize_scalar_i16(quantize_scalar_i16(-9999.0, range), range);
        assert!(approx_eq(clamped_hi, range, 0.02));
        assert!(approx_eq(clamped_lo, -range, 0.02));

        let mid = 123.45;
        let roundtrip = dequantize_scalar_i16(quantize_scalar_i16(mid, range), range);
        assert!(approx_eq(
            roundtrip,
            mid,
            range / f32::from(i16::MAX) + 1e-4
        ));

        assert_eq!(quantize_unit_u16(-1.0), 0);
        assert_eq!(quantize_unit_u16(2.0), u16::MAX);
        assert_eq!(quantize_unit_u16(f32::NAN), 0);
        assert!(approx_eq(
            dequantize_unit_u16(quantize_unit_u16(0.37)),
            0.37,
            1e-4
        ));
    }

    #[test]
    fn vec3_quantization_roundtrip() {
        let v = Vec3::new(-42.5, 0.0, 256.25);
        let range = 1024.0;
        let q = quantize_vec3_i16(v, range);
        let back = dequantize_vec3_i16(q, range);
        let tol = range / f32::from(i16::MAX) + 1e-3;
        assert!(approx_eq(back.x, v.x, tol));
        assert!(approx_eq(back.y, v.y, tol));
        assert!(approx_eq(back.z, v.z, tol));
    }

    #[test]
    fn quat_smallest_three_handles_all_axes_and_negation() {
        let samples = [
            Quat::IDENTITY,
            Quat::from_rotation_x(1.7),
            Quat::from_rotation_y(-2.1),
            Quat::from_rotation_z(2.8),
            Quat::from_euler(glam::EulerRot::XYZ, 0.9, -1.3, 2.2),
            -Quat::from_rotation_y(0.6),
        ];

        for q in samples {
            let packed = QuantizedQuat::pack(q);
            let unpacked = packed.unpack();
            // q and -q represent the same rotation.
            let dot = q.normalize().dot(unpacked).abs();
            assert!(dot > 0.9999, "dot={dot} for q={q:?} unpacked={unpacked:?}");
        }

        // Degenerate zero quaternion falls back cleanly to identity.
        let degenerate = QuantizedQuat::pack(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0)).unpack();
        assert!(degenerate.dot(Quat::IDENTITY).abs() > 0.9999);
    }

    #[test]
    fn delta_encode_decode_spawn_update_despawn_and_json() {
        let cfg = QuantizationConfig::default();

        let mut base = WorldSnapshot::new(10);
        base.insert(
            1,
            EntityState::new(
                Vec3::new(1.0, 2.0, 3.0),
                Quat::IDENTITY,
                Vec3::ZERO,
                Vec3::ONE,
                0,
            ),
        );
        base.insert(
            2,
            EntityState::new(
                Vec3::new(5.0, 0.0, 0.0),
                Quat::IDENTITY,
                Vec3::ZERO,
                Vec3::ONE,
                7,
            ),
        );
        base.insert(3, EntityState::default());

        let mut target = base.clone();
        target.tick = 11;
        // Entity 1: only position and flags changed.
        if let Some(e1) = target.entities.get_mut(&1) {
            e1.position = [10.0, 2.0, 3.0];
            e1.flags = 0xAA;
        }
        // Entity 2: unchanged -> omitted from delta.
        // Entity 3: despawned.
        target.remove(3);
        // Entity 4: spawned.
        target.insert(
            4,
            EntityState::new(
                Vec3::new(-4.0, 8.0, 12.0),
                Quat::from_rotation_y(1.2),
                Vec3::new(1.0, 0.0, -2.0),
                Vec3::splat(2.0),
                3,
            ),
        );

        let delta = encode_delta(&base, &target, &cfg).unwrap();
        assert_eq!(delta.base_tick, Some(10));
        assert_eq!(delta.target_tick, 11);
        assert_eq!(delta.despawned, vec![3]);
        assert_eq!(delta.spawned.len(), 1);
        assert!(delta.spawned.contains_key(&4));
        assert_eq!(delta.updated.len(), 1);
        assert!(!delta.updated.contains_key(&2));

        let e1_delta = &delta.updated[&1];
        assert_eq!(e1_delta.mask, DELTA_POSITION | DELTA_FLAGS);
        assert!(e1_delta.rotation.is_none());
        assert!(e1_delta.velocity.is_none());
        assert!(e1_delta.scale.is_none());

        let json = encode_delta_json(&delta).unwrap();
        let decoded_delta = decode_delta_json(&json).unwrap();
        assert_eq!(decoded_delta, delta);

        let reconstructed = decode_delta(Some(&base), &decoded_delta, &cfg).unwrap();
        assert_eq!(reconstructed.tick, 11);
        assert_eq!(reconstructed.entities.len(), 3);
        assert!(!reconstructed.entities.contains_key(&3));
        assert_eq!(reconstructed.entities[&1].flags, 0xAA);
        assert!(approx_eq(
            reconstructed.entities[&1].position[0],
            10.0,
            0.05
        ));
        assert_eq!(reconstructed.entities[&4].flags, 3);
    }

    #[test]
    fn delta_full_snapshot_and_error_handling() {
        let cfg = QuantizationConfig::default();
        let mut snap = WorldSnapshot::new(1);
        snap.insert(42, EntityState::default());

        let full = encode_full_snapshot(&snap, &cfg).unwrap();
        assert_eq!(full.base_tick, None);
        let decoded = decode_delta(None, &full, &cfg).unwrap();
        assert_eq!(decoded.tick, 1);
        assert!(decoded.entities.contains_key(&42));

        let mut bad_cfg = cfg;
        bad_cfg.position_range = 0.0;
        assert_eq!(
            encode_full_snapshot(&snap, &bad_cfg),
            Err(DeltaError::InvalidQuantizationConfig)
        );

        let mut mismatch_delta = encode_delta(&snap, &snap, &cfg).unwrap();
        assert!(mismatch_delta.is_empty());
        mismatch_delta.base_tick = Some(99);
        assert_eq!(
            decode_delta(Some(&snap), &mismatch_delta, &cfg),
            Err(DeltaError::BaseTickMismatch {
                expected: 99,
                actual: 1
            })
        );

        let mut unknown_delta = SnapshotDelta {
            base_tick: Some(1),
            target_tick: 2,
            spawned: BTreeMap::new(),
            updated: BTreeMap::new(),
            despawned: Vec::new(),
        };
        unknown_delta.updated.insert(
            777,
            EntityDelta {
                mask: DELTA_FLAGS,
                position: None,
                rotation: None,
                velocity: None,
                scale: None,
                flags: Some(1),
            },
        );
        assert_eq!(
            decode_delta(Some(&snap), &unknown_delta, &cfg),
            Err(DeltaError::UnknownEntity(777))
        );

        let mut missing_field = unknown_delta.clone();
        missing_field.updated.clear();
        missing_field.updated.insert(
            42,
            EntityDelta {
                mask: DELTA_POSITION,
                position: None,
                rotation: None,
                velocity: None,
                scale: None,
                flags: None,
            },
        );
        assert_eq!(
            decode_delta(Some(&snap), &missing_field, &cfg),
            Err(DeltaError::MissingDeltaField("position"))
        );
    }

    #[test]
    fn delta_history_evicts_and_prunes() {
        let mut history = DeltaHistory::new(3);
        assert!(history.is_empty());

        for tick in 1..=5 {
            history.push(WorldSnapshot::new(tick));
        }
        assert_eq!(history.len(), 3);
        assert!(history.get(1).is_none());
        assert!(history.get(2).is_none());
        assert_eq!(history.latest().map(|s| s.tick), Some(5));

        history.prune_before(4);
        assert_eq!(history.len(), 2);
        assert!(history.get(3).is_none());
        assert!(history.get(4).is_some());
    }

    #[test]
    fn sphere_interest_hysteresis_and_filtering() {
        let s1 = InterestSphere::new(Vec3::ZERO, 10.0);
        let s2 = InterestSphere::new(Vec3::new(15.0, 0.0, 0.0), 5.0);
        assert!(s1.contains(Vec3::new(10.0, 0.0, 0.0)));
        assert!(!s1.contains(Vec3::new(10.1, 0.0, 0.0)));
        assert!(s1.intersects(&s2));

        let mut mgr = InterestManager::new();
        mgr.set_client_interest(1, Vec3::ZERO, 10.0, 15.0);
        mgr.set_entity_position(100, Vec3::new(5.0, 0.0, 0.0)); // inside enter
        mgr.set_entity_position(101, Vec3::new(12.0, 0.0, 0.0)); // in hysteresis band
        mgr.set_entity_position(102, Vec3::new(20.0, 0.0, 0.0)); // outside exit

        let u1 = mgr.update_client(1).unwrap();
        assert_eq!(u1.entered, vec![100]);
        assert!(u1.stayed.is_empty());
        assert!(u1.exited.is_empty());

        // Move 100 into the hysteresis band (radius 13): must stay visible.
        mgr.set_entity_position(100, Vec3::new(13.0, 0.0, 0.0));
        // Move 101 inside enter radius: must enter.
        mgr.set_entity_position(101, Vec3::new(9.0, 0.0, 0.0));
        let u2 = mgr.update_client(1).unwrap();
        assert_eq!(u2.entered, vec![101]);
        assert_eq!(u2.stayed, vec![100]);
        assert!(u2.exited.is_empty());

        // Move 100 past exit radius and delete 101: both must exit.
        mgr.set_entity_position(100, Vec3::new(16.0, 0.0, 0.0));
        mgr.remove_entity(101);
        let u3 = mgr.update_client(1).unwrap();
        assert!(u3.entered.is_empty());
        assert!(u3.stayed.is_empty());
        assert_eq!(u3.exited, vec![100, 101]);

        // Test snapshot/delta filtering for visible entities.
        mgr.set_entity_position(102, Vec3::new(1.0, 0.0, 0.0));
        let _ = mgr.update_client(1).unwrap();
        let mut snap = WorldSnapshot::new(5);
        snap.insert(100, EntityState::default());
        snap.insert(102, EntityState::default());
        let filtered_snap = mgr.filter_snapshot_for_client(1, &snap).unwrap();
        assert_eq!(filtered_snap.entities.len(), 1);
        assert!(filtered_snap.entities.contains_key(&102));

        let delta = encode_full_snapshot(&snap, &QuantizationConfig::default()).unwrap();
        let filtered_delta = mgr.filter_delta_for_client(1, &delta).unwrap();
        assert_eq!(filtered_delta.spawned.len(), 1);
        assert!(filtered_delta.spawned.contains_key(&102));

        assert_eq!(mgr.query_sphere(&s1), vec![102]);
        assert!(mgr.remove_client(1));
        assert!(mgr.update_client(1).is_none());
    }
}
