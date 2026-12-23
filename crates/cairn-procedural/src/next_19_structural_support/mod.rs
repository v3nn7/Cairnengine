//! Face-connected support for the sparse construction layer of a VoxelWorld.
//! All queries use logical cells. Streaming and mesh cook order have no effect.
//! This rigid connectivity model never edits the world.

use crate::{
    voxel_chunk::{AIR_ID, FaceDir, VoxelId},
    voxel_terrain::base_voxel,
    voxel_world::{VoxelEdit, VoxelWorld},
};
use std::collections::{BTreeMap, BTreeSet};

pub type Cell = [i32; 3];

/// Classification of a non-air override. Unmodified solid terrain is always a foundation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A graph vertex. Only these cells can occur in a reported cluster.
    Member,
    /// Fixed contact that can support any face neighbour.
    Foundation,
    /// Neither carries load nor participates in a cluster.
    Ignore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Direct,
    Connected,
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnsupportedCluster {
    /// Current positions and palette IDs in XYZ order, never removal commands.
    pub members: Vec<VoxelEdit>,
    /// At least one surviving member was supported before this batch.
    /// False for floating construction on initial load or a new isolated placement.
    pub lost_support: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SupportReport {
    /// Number of distinct members traversed, including the supported components.
    pub checked: usize,
    /// Complete unsupported components affected by this batch, ordered by first cell.
    pub unsupported: Vec<UnsupportedCluster>,
}

struct Node {
    material: VoxelId,
    direct: bool,
    supported: bool,
}

/// One graph per logical world. Edges are implicit across shared faces, including
/// chunk seams. Fixed terrain need not be stored or flood-filled.
pub struct SupportGraph<P = fn(Cell, VoxelId) -> Role> {
    nodes: BTreeMap<Cell, Node>,
    policy: P,
}

fn neighbour([x, y, z]: Cell, face: FaceDir) -> Option<Cell> {
    let [dx, dy, dz] = face.normal();
    Some([x.checked_add(dx)?, y.checked_add(dy)?, z.checked_add(dz)?])
}

fn neighbours(cell: Cell) -> impl Iterator<Item = Cell> {
    FaceDir::ALL
        .into_iter()
        .filter_map(move |face| neighbour(cell, face))
}

impl SupportGraph {
    /// Treat all solid overrides as construction.
    #[must_use]
    pub fn new(world: &VoxelWorld) -> (Self, SupportReport) {
        Self::with_policy(world, |_, _| Role::Member)
    }
}

impl<P: Fn(Cell, VoxelId) -> Role> SupportGraph<P> {
    /// Bootstrap once on creation/load. The policy must be stable for this world.
    /// Use it to opt in construction materials, fixed supports and exclusions.
    #[must_use]
    pub fn with_policy(world: &VoxelWorld, policy: P) -> (Self, SupportReport) {
        let mut graph = Self {
            nodes: BTreeMap::new(),
            policy,
        };
        let cells = world
            .snapshot()
            .edits
            .into_iter()
            .filter(|edit| edit.value != AIR_ID)
            .map(|edit| edit.position);
        let report = graph.reconcile(world, cells);
        (graph, report)
    }

    /// Pass the final world and every changed position once per logical edit batch,
    /// including excavated/restored terrain. Duplicates and no-ops are harmless.
    #[must_use]
    pub fn after_edits(
        &mut self,
        world: &VoxelWorld,
        changed: impl IntoIterator<Item = Cell>,
    ) -> SupportReport {
        let mut dirty = BTreeSet::new();
        for cell in changed {
            dirty.insert(cell);
            // Changing a foundation can affect direct contact one face away.
            dirty.extend(neighbours(cell));
        }
        self.reconcile(world, dirty)
    }

    /// None for terrain, fixed anchors, exclusions and air.
    #[must_use]
    pub fn support_at(&self, cell: Cell) -> Option<Support> {
        let node = self.nodes.get(&cell)?;
        Some(if node.direct {
            Support::Direct
        } else if node.supported {
            Support::Connected
        } else {
            Support::Unsupported
        })
    }

    fn sample(&self, world: &VoxelWorld, cell: Cell) -> (Role, VoxelId) {
        let value = world.voxel(cell);
        let role = if value == AIR_ID {
            Role::Ignore
        } else if value == base_voxel(world.seed(), cell) {
            Role::Foundation
        } else {
            (self.policy)(cell, value)
        };
        (role, value)
    }

    fn reconcile(
        &mut self,
        world: &VoxelWorld,
        dirty: impl IntoIterator<Item = Cell>,
    ) -> SupportReport {
        let mut seeds = BTreeSet::new();
        for cell in dirty {
            let (role, material) = self.sample(world, cell);
            if role != Role::Member {
                if self.nodes.remove(&cell).is_some() {
                    // A cut can split a component in up to six directions.
                    seeds.extend(neighbours(cell));
                }
                continue;
            }
            let direct = neighbours(cell).any(|n| self.sample(world, n).0 == Role::Foundation);
            let old = self.nodes.get(&cell);
            if old.is_some_and(|n| n.material == material && n.direct == direct) {
                continue;
            }
            let supported = old.is_some_and(|n| n.supported);
            self.nodes.insert(
                cell,
                Node {
                    material,
                    direct,
                    supported,
                },
            );
            seeds.insert(cell);
        }
        // Defer traversal until every vertex reflects the final occupancy.
        self.recheck(seeds)
    }

    fn recheck(&mut self, seeds: BTreeSet<Cell>) -> SupportReport {
        let mut seen = BTreeSet::new();
        let mut report = SupportReport::default();
        let mut component = Vec::new();
        for seed in seeds {
            if !self.nodes.contains_key(&seed) || !seen.insert(seed) {
                continue;
            }
            component.clear();
            component.push(seed);
            let mut cursor = 0;
            let mut grounded = false;
            let mut was_supported = false;
            while cursor < component.len() {
                let cell = component[cursor];
                cursor += 1;
                let node = &self.nodes[&cell];
                grounded |= node.direct;
                was_supported |= node.supported;
                for n in neighbours(cell) {
                    if self.nodes.contains_key(&n) && seen.insert(n) {
                        component.push(n);
                    }
                }
            }
            for cell in &component {
                self.nodes.get_mut(cell).expect("visited member").supported = grounded;
            }
            if !grounded {
                component.sort_unstable();
                let members = component
                    .iter()
                    .map(|&position| VoxelEdit {
                        position,
                        value: self.nodes[&position].material,
                    })
                    .collect();
                report.unsupported.push(UnsupportedCluster {
                    members,
                    lost_support: was_supported,
                });
            }
        }
        report.checked = seen.len();
        report
            .unsupported
            .sort_unstable_by_key(|c| c.members[0].position);
        report
    }

    /// Optional debug draw. One Float32x4 instance per vertex, six line-list
    /// vertices per instance. Subtract the floating origin before narrowing.
    pub fn debug_instances(&self, origin: Cell) -> impl Iterator<Item = [f32; 4]> + '_ {
        self.nodes.iter().map(move |(&cell, node)| {
            let mut bits = if node.direct {
                16
            } else if node.supported {
                8
            } else {
                0
            };
            for (axis, face) in [FaceDir::PosX, FaceDir::PosY, FaceDir::PosZ]
                .into_iter()
                .enumerate()
            {
                if neighbour(cell, face).is_some_and(|n| self.nodes.contains_key(&n)) {
                    bits |= 1 << axis;
                }
            }
            let [x, y, z] =
                std::array::from_fn(|i| (i64::from(cell[i]) - i64::from(origin[i])) as f32);
            [x, y, z, bits as f32]
        })
    }
}

/// Separate, optional line overlay. The CPU report is authoritative.
pub const SUPPORT_DEBUG_WGSL: &str = include_str!("support_debug.wgsl");

#[cfg(test)]
mod tests;
