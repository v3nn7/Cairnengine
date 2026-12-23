use super::{Bounds, MAX_CHUNK, MIN_CHUNK, TerrainRuntime, Tile, View, relative};
use std::collections::BTreeSet;

/// Half-open XZ rectangle in whole chunks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub min: [i32; 2],
    pub max: [i32; 2],
}

impl Rect {
    fn around(center: [i32; 2], radius: i32) -> Self {
        Self {
            min: center.map(|n| (n - radius).max(MIN_CHUNK)),
            max: center.map(|n| (n + radius + 1).min(MAX_CHUNK + 1)),
        }
    }

    pub fn intersection(self, other: Rect) -> Option<Rect> {
        let min = std::array::from_fn(|i| self.min[i].max(other.min[i]));
        let max = std::array::from_fn(|i| self.max[i].min(other.max[i]));
        (min[0] < max[0] && min[1] < max[1]).then_some(Self { min, max })
    }

    fn contains(self, p: [i32; 2]) -> bool {
        (0..2).all(|i| (self.min[i]..self.max[i]).contains(&p[i]))
    }

    fn distance_squared(self, focus: [i32; 2]) -> i64 {
        (0..2)
            .map(|i| {
                let nearest = focus[i].clamp(self.min[i], self.max[i] - 1);
                i64::from(focus[i] - nearest).pow(2)
            })
            .sum()
    }

    fn bounds(self, [x, y, z]: [i32; 3]) -> Bounds {
        // Generator revision 1 spans occupied heights -17..=47. Include the skirts.
        Bounds {
            min: [
                relative(self.min[0], x),
                (-17 - i64::from(y)) as f32,
                relative(self.min[1], z),
            ],
            max: [
                relative(self.max[0], x),
                (48 - i64::from(y)) as f32,
                relative(self.max[1], z),
            ],
        }
    }
}

impl Tile {
    fn containing(p: [i32; 2], level: u8) -> Self {
        let span = 1 << level;
        Self {
            origin: p.map(|n| n.div_euclid(span) * span),
            level,
        }
    }

    pub(super) fn parent(self) -> Self {
        Self::containing(self.origin, self.level + 1)
    }

    pub(super) fn children(self) -> [Tile; 4] {
        let [x, z] = self.origin;
        let half = self.span() / 2;
        [[x, z], [x + half, z], [x, z + half], [x + half, z + half]].map(|origin| Self {
            origin,
            level: self.level - 1,
        })
    }

    pub(super) fn rect(self) -> Rect {
        Rect {
            min: self.origin,
            max: self.origin.map(|n| n + self.span()),
        }
    }
}

type Leaf = (i64, Tile, Rect);

struct Planner<F> {
    view: View,
    center: [i32; 2],
    outer: Rect,
    editable: Rect,
    retained: BTreeSet<[i32; 2]>,
    visible: F,
    leaves: Vec<Leaf>,
}

impl<F: FnMut(Bounds) -> bool> Planner<F> {
    fn visit(&mut self, tile: Tile) {
        let Some(region) = tile.rect().intersection(self.outer) else {
            return;
        };
        let overlap = region.intersection(self.editable);
        if overlap == Some(region) || !(self.visible)(region.bounds(self.view.anchor)) {
            return;
        }

        // A slow near-stream unload can leave isolated columns inside an otherwise coarse tile.
        let retained = self
            .retained
            .range(region.min..[region.max[0], i32::MIN])
            .any(|p| region.contains(*p));
        if retained && tile.level == 0 {
            return;
        }
        let distance = region.distance_squared(self.center);
        let split = i64::from(self.view.editable_radius) + 2 * i64::from(tile.span());
        if tile.level > 0 && (overlap.is_some() || retained || distance < split * split) {
            for child in tile.children() {
                self.visit(child);
            }
        } else {
            self.leaves.push((distance, tile, region));
        }
    }
}

pub(super) fn collect(
    runtime: &TerrainRuntime,
    view: View,
    visible: impl FnMut(Bounds) -> bool,
) -> Vec<Leaf> {
    if view.radius <= u16::from(view.editable_radius) {
        return Vec::new();
    }
    let center = [view.focus[0], view.focus[2]];
    let outer = Rect::around(center, i32::from(view.radius));
    let editable = Rect::around(center, i32::from(view.editable_radius));
    let retained = runtime
        .chunks()
        .map(|chunk| [chunk.coord[0], chunk.coord[2]])
        .filter(|&p| outer.contains(p) && !editable.contains(p))
        .collect();
    let mut plan = Planner {
        view,
        center,
        outer,
        editable,
        retained,
        visible,
        leaves: Vec::new(),
    };
    // At most five roots per axis even at the maximum radius. Never scan a dense far grid.
    let level = view.radius.ilog2() as u8;
    let first = Tile::containing(outer.min, level);
    let stride = first.span() as usize;
    for x in (first.origin[0]..outer.max[0]).step_by(stride) {
        for z in (first.origin[1]..outer.max[1]).step_by(stride) {
            plan.visit(Tile {
                level,
                origin: [x, z],
            });
        }
    }
    plan.leaves
        .sort_unstable_by_key(|&(distance, tile, _)| (distance, tile));
    plan.leaves
}
