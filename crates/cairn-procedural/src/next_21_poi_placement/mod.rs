//! Deterministic, order-independent POI placement on streamed voxel terrain.
//! Query once per XZ chunk column. Only the chunk holding the supporting
//! centre voxel owns the result, even when its top face is on a chunk seam.

use crate::{
    voxel_chunk::{AIR_ID, CHUNK_SIZE, VoxelId},
    voxel_terrain::surface_height,
    voxel_world::{ChunkPos, VoxelWorld, split_cell},
};

/// Bump when changing the deterministic layout or selection algorithm.
pub const PLACEMENT_VERSION: u16 = 1;
pub const POI_WGSL: &str = include_str!("poi.wgsl");
const EDGE: i32 = CHUNK_SIZE as i32;
const ATTEMPTS: u64 = 4;

/// Rules refer to existing scene PrefabAsset IDs. All lengths are in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoiRule {
    pub prefab_id: u64,
    pub weight: u16,
    /// Required material across the entire footprint.
    pub ground: VoxelId,
    /// Inclusive support heights, checked even at the outer corners.
    pub min_y: i32,
    pub max_y: i32,
    /// Square half-extent. A radius of 1 reserves 3 by 3 cells.
    pub radius: u8,
    /// Maximum step down from the centre. Use 0 for a flat floor.
    pub max_drop: u8,
    /// Required free height above the base, including the first air cell.
    pub clearance: u8,
    /// Minimum horizontal centre distance. Both prefabs' limits apply.
    pub spacing: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleError {
    DuplicatePrefab(u64),
    InvalidRule(u64),
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicatePrefab(id) => write!(f, "duplicate POI prefab ID {id}"),
            Self::InvalidRule(id) => write!(
                f,
                "invalid weight, ground, heights or clearance for POI prefab {id}"
            ),
        }
    }
}

impl std::error::Error for RuleError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoiPlacement {
    pub prefab_id: u64,
    /// World-space solid cell. The pivot is at its top-face centre.
    pub support: [i32; 3],
    pub yaw_quarters: u8,
    /// Local randomness for the contents of this particular prefab.
    pub variant_seed: u64,
}

impl PoiPlacement {
    /// Owner plus local translation and positive Y quarter turns (Float32x4).
    /// Subtract the floating origin from the chunk origin before casting to f32.
    #[must_use]
    pub fn chunk_transform(&self) -> (ChunkPos, [f32; 4]) {
        let (owner, local) = split_cell(self.support);
        let [x, y, z] = local.map(f32::from);
        (
            owner,
            [x + 0.5, y + 1.0, z + 0.5, f32::from(self.yaw_quarters)],
        )
    }
}

/// Queries must describe the same world regardless of chunk residency.
/// Return None for unsuitable columns (water, protected land, missing data).
pub trait PoiTerrain {
    fn world_seed(&self) -> u64;
    fn ground(&self, x: i32, z: i32) -> Option<(i32, VoxelId)>;
    /// Whether every cell from bottom through top (inclusive) is empty.
    fn clear(&self, x: i32, z: i32, bottom: i32, top: i32) -> bool;
}

impl PoiTerrain for VoxelWorld {
    fn world_seed(&self) -> u64 {
        self.seed()
    }

    fn ground(&self, x: i32, z: i32) -> Option<(i32, VoxelId)> {
        let y = surface_height(self.seed(), x, z);
        let id = self.voxel([x, y, z]);
        (id != AIR_ID).then_some((y, id))
    }

    fn clear(&self, x: i32, z: i32, bottom: i32, top: i32) -> bool {
        (bottom..=top).all(|y| self.voxel([x, y, z]) == AIR_ID)
    }
}

/// Immutable, reusable catalog. A separate placement seed rerolls POIs
/// without forcing the terrain generator to change its seed.
#[derive(Debug)]
pub struct PoiPlacer {
    seed: u64,
    rules: Vec<PoiRule>,
    halo: i32,
    radius: i32,
}

#[derive(Clone, Copy)]
struct Candidate<'a> {
    rule: &'a PoiRule,
    placement: PoiPlacement,
}

impl PoiPlacer {
    /// The empty catalog disables POIs. Input order has no effect.
    pub fn new(seed: u64, mut rules: Vec<PoiRule>) -> Result<Self, RuleError> {
        rules.sort_unstable_by_key(|r| r.prefab_id);
        let mut radius = 0_i32;
        let mut reach = 0_i32;
        let mut previous = None;
        for r in &rules {
            if previous == Some(r.prefab_id) {
                return Err(RuleError::DuplicatePrefab(r.prefab_id));
            }
            if r.weight == 0 || r.ground == AIR_ID || r.min_y > r.max_y || r.clearance == 0 {
                return Err(RuleError::InvalidRule(r.prefab_id));
            }
            previous = Some(r.prefab_id);
            radius = radius.max(i32::from(r.radius));
            reach = reach.max(i32::from(r.spacing) - 1);
        }
        // A conflict is possible up to spacing - 1 on either axis, or
        // 2 * radius for diagonally overlapping square footprints.
        let halo = (reach.max(2 * radius) + EDGE - 1) / EDGE;
        Ok(Self {
            seed,
            rules,
            halo,
            radius,
        })
    }

    /// After a voxel edit, revisit active column coordinates within this
    /// Chebyshev radius (in chunks) of the changed column, across all Y.
    #[must_use]
    pub fn edit_radius(&self) -> i32 {
        self.halo + (self.radius + EDGE - 1) / EDGE
    }

    /// Reject a site if a higher-ranked *eligible* neighbour conflicts.
    /// Comparing raw candidates, never recursive winners, bounds the halo
    /// and keeps the answer independent of stream order and query region.
    #[must_use]
    pub fn plan_column(&self, terrain: &impl PoiTerrain, column: [i32; 2]) -> Option<PoiPlacement> {
        self.plan_column_with(terrain, column, |_, _| true)
    }

    /// Additional deterministic per-prefab filter, e.g. biome or a road mask.
    /// Applied to every support cell of both local and competing footprints.
    #[must_use]
    pub fn plan_column_with(
        &self,
        terrain: &impl PoiTerrain,
        column: [i32; 2],
        allowed: impl Fn(u64, [i32; 3]) -> bool,
    ) -> Option<PoiPlacement> {
        if self.rules.is_empty() {
            return None;
        }
        let seed = mix(mix(terrain.world_seed()) ^ self.seed);
        let rank = priority(seed, column);
        let own = self.candidate(terrain, column, rank, &allowed)?;
        for dz in -self.halo..=self.halo {
            for dx in -self.halo..=self.halo {
                // Valid chunk coordinates are at most i32::MAX / EDGE.
                let other = [column[0] + dx, column[1] + dz];
                let other_rank = priority(seed, other);
                if other_rank > rank
                    && let Some(neighbour) = self.candidate(terrain, other, other_rank, &allowed)
                    && conflicts(own, neighbour)
                {
                    return None;
                }
            }
        }
        Some(own.placement)
    }

    fn candidate<'a>(
        &'a self,
        terrain: &impl PoiTerrain,
        [cx, cz]: [i32; 2],
        rank: u64,
        allowed: &impl Fn(u64, [i32; 3]) -> bool,
    ) -> Option<Candidate<'a>> {
        let ox = cx.checked_mul(EDGE)?;
        let oz = cz.checked_mul(EDGE)?;
        for attempt in 1..=ATTEMPTS {
            let key = mix(rank.wrapping_add(attempt));
            let x = ox + (key % EDGE as u64) as i32;
            let z = oz + ((key >> 32) % EDGE as u64) as i32;
            let Some((y, material)) = terrain.ground(x, z) else {
                continue;
            };
            let support = [x, y, z];
            // Weighted reservoir over eligible prefabs only. No allocations
            // during a query, and changing eligibility never advances a PRNG.
            let mut selected = None;
            let mut total = 0_u64;
            let choice = mix(key ^ 0x0000_6368_6f69_6365);
            for rule in &self.rules {
                if rule.ground != material || !fits(terrain, rule, support, allowed) {
                    continue;
                }
                total += u64::from(rule.weight);
                let draw = (u128::from(mix(choice ^ rule.prefab_id)) * u128::from(total)) >> 64;
                if draw < u128::from(rule.weight) {
                    selected = Some(rule);
                }
            }
            if let Some(rule) = selected {
                let placement = PoiPlacement {
                    prefab_id: rule.prefab_id,
                    support,
                    yaw_quarters: ((key >> 16) & 3) as u8,
                    variant_seed: mix(mix(key ^ 0x0076_6172_6961_6e74) ^ rule.prefab_id),
                };
                return Some(Candidate { rule, placement });
            }
        }
        None
    }
}

fn fits(
    terrain: &impl PoiTerrain,
    rule: &PoiRule,
    [x, y, z]: [i32; 3],
    allowed: &impl Fn(u64, [i32; 3]) -> bool,
) -> bool {
    let heights = rule.min_y..=rule.max_y;
    let Some(top) = y.checked_add(i32::from(rule.clearance)) else {
        return false;
    };
    if !heights.contains(&y)
        || !allowed(rule.prefab_id, [x, y, z])
        || !terrain.clear(x, z, y + 1, top)
    {
        return false;
    }
    let radius = i32::from(rule.radius);
    for dz in -radius..=radius {
        for dx in -radius..=radius {
            if dx == 0 && dz == 0 {
                continue;
            }
            let (Some(px), Some(pz)) = (x.checked_add(dx), z.checked_add(dz)) else {
                return false;
            };
            let Some((h, material)) = terrain.ground(px, pz) else {
                return false;
            };
            if material != rule.ground
                || !heights.contains(&h)
                || h > y
                || y.abs_diff(h) > u32::from(rule.max_drop)
                || !allowed(rule.prefab_id, [px, h, pz])
                || !terrain.clear(px, pz, h + 1, top)
            {
                return false;
            }
        }
    }
    true
}

fn conflicts(a: Candidate<'_>, b: Candidate<'_>) -> bool {
    let [x, _, z] = a.placement.support;
    let [bx, _, bz] = b.placement.support;
    let dx = x.abs_diff(bx);
    let dz = z.abs_diff(bz);
    let extent = u32::from(a.rule.radius) + u32::from(b.rule.radius);
    let spacing = u32::from(a.rule.spacing.max(b.rule.spacing));
    (dx <= extent && dz <= extent)
        || (dx < spacing && dz < spacing && dx * dx + dz * dz < spacing * spacing)
}

// MurmurHash3 finalizer is a permutation of u64. Packed XZ pairs therefore
// have a strict priority order for a fixed seed without platform hash state.
fn mix(mut key: u64) -> u64 {
    key = (key ^ (key >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    key = (key ^ (key >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    key ^ (key >> 33)
}

fn priority(seed: u64, [x, z]: [i32; 2]) -> u64 {
    let packed = (u64::from(x as u32) << 32) | u64::from(z as u32);
    mix(seed ^ packed ^ 0x504f_495f_585a_3031)
}

#[cfg(test)]
mod tests;
