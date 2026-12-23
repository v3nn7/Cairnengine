use super::{Column, HydroError, Hydrology, Water, Xz};
use std::collections::hash_map::Entry;

// D4 keeps a flow path face-connected in the voxel grid. It cannot pass
// diagonally through two solid banks. World edges never wrap around.
fn neighbors([x, z]: Xz) -> impl Iterator<Item = Xz> {
    [[-1, 0], [0, -1], [0, 1], [1, 0]]
        .into_iter()
        .filter_map(move |[dx, dz]| Some([x.checked_add(dx)?, z.checked_add(dz)?]))
}

#[derive(PartialEq, Eq)]
enum State {
    Fresh,
    OnFlat,
    Routed,
}

pub(super) struct Node {
    state: State,
    // Zero contributing cells means that only the topography is known.
    column: Column,
}

impl Hydrology {
    fn node(&mut self, p: Xz) -> Result<&mut Node, HydroError> {
        let max_columns = self.settings.max_columns.get();
        let full = self.nodes.len() >= max_columns as usize;
        match self.nodes.entry(p) {
            Entry::Occupied(e) => Ok(e.into_mut()),
            Entry::Vacant(_) if full => Err(HydroError::CatchmentTooLarge { max_columns }),
            Entry::Vacant(e) => Ok(e.insert(Node {
                state: State::Fresh,
                column: Column {
                    bed_y: (self.bed)(p),
                    downstream: None,
                    contributing_cells: 0,
                    basin: p,
                    water: Water::Dry,
                },
            })),
        }
    }

    /// Route a complete equal-height component in one operation. Cells with
    /// lower neighbors take the steepest drop, breaking ties by absolute XZ.
    /// An inward BFS then routes the rest to the closest such exit, or to a
    /// single canonical sink if the plateau has no downhill edge.
    fn route(&mut self, start: Xz) -> Result<Option<Xz>, HydroError> {
        let node = self.node(start)?;
        if node.state == State::Routed {
            return Ok(node.column.downstream);
        }
        node.state = State::OnFlat;
        let h = node.column.bed_y;
        let mut flat = vec![start];
        let mut front = Vec::new();
        let mut i = 0;
        while i < flat.len() {
            let p = flat[i];
            i += 1;
            let mut drop_to = None;
            for q in neighbors(p) {
                let n = self.node(q)?;
                let y = n.column.bed_y;
                if y == h && n.state == State::Fresh {
                    n.state = State::OnFlat;
                    flat.push(q);
                } else if y < h && drop_to.is_none_or(|best| (y, q) < best) {
                    drop_to = Some((y, q));
                }
            }
            if let Some((_, q)) = drop_to {
                let n = self.nodes.get_mut(&p).unwrap();
                n.column.downstream = Some(q);
                n.state = State::Routed;
                front.push(p);
            }
        }

        if front.is_empty() {
            let sink = *flat.iter().min().unwrap();
            self.nodes.get_mut(&sink).unwrap().state = State::Routed;
            front.push(sink);
        } else {
            // Initial discovery order depends on the requested chunk.
            front.sort_unstable();
        }
        let mut i = 0;
        while i < front.len() {
            let p = front[i];
            i += 1;
            for q in neighbors(p) {
                // The first BFS sampled every neighbor, including the rim.
                let n = self.nodes.get_mut(&q).unwrap();
                if n.state == State::OnFlat {
                    n.state = State::Routed;
                    n.column.downstream = Some(p);
                    front.push(q);
                }
            }
        }
        Ok(self.nodes[&start].column.downstream)
    }

    pub(super) fn resolve(&mut self, start: Xz) -> Result<Column, HydroError> {
        let cached = self.node(start)?.column;
        if cached.contributing_cells != 0 {
            return Ok(cached);
        }

        // Every link strictly decreases height or BFS distance, hence no cycle.
        let mut root = start;
        while let Some(next) = self.route(root)? {
            root = next;
        }

        // Discover the entire reverse tree, also across unloaded chunks.
        // Each column has exactly one receiver, so each child is visited once.
        let mut tree = vec![root];
        let mut i = 0;
        while i < tree.len() {
            let p = tree[i];
            i += 1;
            let c = &mut self.nodes.get_mut(&p).unwrap().column;
            c.basin = root;
            c.contributing_cells = 1;
            for q in neighbors(p) {
                if self.route(q)? == Some(p) {
                    tree.push(q);
                }
            }
        }

        // Children precede parents here. Only edges leaving this complete
        // catchment can spill, and their sill is the higher of the two beds.
        let mut spill = i32::MAX;
        for &p in tree.iter().rev() {
            let c = self.nodes[&p].column;
            if let Some(d) = c.downstream {
                self.nodes.get_mut(&d).unwrap().column.contributing_cells += c.contributing_cells;
            }
            if p.iter().any(|&v| v == i32::MIN || v == i32::MAX) {
                spill = spill.min(c.bed_y);
            }
            for q in neighbors(p) {
                let other = self.nodes[&q].column;
                if other.contributing_cells == 0 || other.basin != root {
                    spill = spill.min(c.bed_y.max(other.bed_y));
                }
            }
        }

        // Every flooded cell has a non-ascending path to the same sink below
        // the sill. Remaining channels deepen with area. Propagate stage back
        // over flats so a confluence never makes the water surface run uphill.
        let threshold = self.settings.stream_min_cells.get();
        for p in tree {
            let c = self.nodes[&p].column;
            let water = if c.bed_y < spill {
                Water::Lake { level_y: spill }
            } else if c.contributing_cells >= threshold {
                let tier = (c.contributing_cells / threshold).ilog2().min(5);
                let mut depth_256 = 48 + 32 * tier as u8;
                if let Some(d) = c.downstream {
                    let below = self.nodes[&d].column;
                    if below.bed_y == c.bed_y
                        && let Water::Stream { depth_256: stage } = below.water
                    {
                        depth_256 = depth_256.max(stage);
                    }
                }
                Water::Stream { depth_256 }
            } else {
                Water::Dry
            };
            self.nodes.get_mut(&p).unwrap().column.water = water;
        }
        Ok(self.nodes[&start].column)
    }
}
