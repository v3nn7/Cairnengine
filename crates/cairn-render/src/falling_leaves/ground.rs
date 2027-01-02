//! The ground below one box of leaves, and how moving objects stir it.
use super::{Emitter, SIDE};
use crate::cover::Grid;
use glam::{Vec2, Vec3};
use std::collections::HashMap;

const N: usize = SIDE as usize;
/// Smaller steps are slopes of an object, not its edge.
const EDGE: f32 = 0.12;
/// How far a moving edge stirs the leaves around it, in meters.
const REACH: f32 = 0.7;
/// Longest way that leaves are swept in total.
const MAX_PUSH: f32 = 1.3;
const LONG_AGO: f32 = -1.0e6;

pub(crate) struct Ground {
    /// Terrain without objects, and a fingerprint of it.
    pub terrain: (u64, Vec<f32>),
    /// Fingerprint of the objects in `heights`.
    pub objects: u64,
    /// Height now, height before the last change, time of that change and of the one before.
    heights: Vec<[f32; 4]>,
    /// Way that leaves were swept in x and z, unrest in `[0, 1]`, and the terrain.
    wake: Vec<[f32; 4]>,
    positions: HashMap<u64, Vec3>,
    time: f32,
    restless: bool,
}

impl Ground {
    pub fn grid(e: &Emitter) -> Grid {
        Grid {
            center: Vec2::new(e.center.x, e.center.z),
            cell: Vec2::new(e.size.x, e.size.z) / SIDE as f32,
            side: N,
            top: e.center.y + e.size.y,
        }
    }

    pub fn new(terrain: (u64, Vec<f32>)) -> Self {
        Self {
            heights: terrain
                .1
                .iter()
                .map(|&h| [h, h, LONG_AGO, LONG_AGO])
                .collect(),
            wake: terrain.1.iter().map(|&h| [0.0, 0.0, 0.0, h]).collect(),
            terrain,
            objects: 0,
            positions: HashMap::new(),
            time: LONG_AGO,
            restless: false,
        }
    }

    pub fn maps(&self) -> [&[[f32; 4]]; 2] {
        [&self.heights, &self.wake]
    }

    /// Calms the leaves down. Returns whether the maps changed.
    pub fn settle(&mut self, time: f32) -> bool {
        // The clock of the shader starts over every hour.
        let dt = (time - self.time).clamp(0.0, 0.1);
        self.time = time;
        if !self.restless || dt == 0.0 {
            return false;
        }
        let keep = (-1.3 * dt).exp();
        self.restless = false;
        for w in &mut self.wake {
            w[2] = if w[2] > 0.004 { w[2] * keep } else { 0.0 };
            self.restless |= w[2] > 0.0;
        }
        true
    }

    /// Takes over new heights. `objects` are the ids and origins of what made them.
    pub fn change(
        &mut self,
        map: &[f32],
        objects: impl Iterator<Item = (u64, Vec3)>,
        cell: Vec2,
        time: f32,
    ) {
        let first = self.positions.is_empty() && self.objects == 0;
        let next: HashMap<_, _> = objects.collect();
        // The object that moved most gives the direction.
        let moves = next
            .iter()
            .filter_map(|(id, p)| Some(*p - *self.positions.get(id)?));
        let most = moves.max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
        let sweep = most
            .map_or(Vec2::ZERO, |d| Vec2::new(d.x, d.z))
            .clamp_length_max(0.6);
        self.positions = next;
        let mut edges = Vec::new();
        for (i, (h, &new)) in self.heights.iter_mut().zip(map).enumerate() {
            if first {
                *h = [new, new, LONG_AGO, LONG_AGO];
            } else if (new - h[0]).abs() > EDGE {
                *h = [new, h[0], time, h[2]];
                edges.push(i);
            } else {
                h[0] = new;
            }
        }
        if sweep.length_squared() > 1e-8 {
            self.stir(&edges, sweep, cell);
        }
    }

    fn stir(&mut self, edges: &[usize], sweep: Vec2, cell: Vec2) {
        let reach = (REACH / cell).ceil().as_ivec2().min(glam::IVec2::splat(12));
        let mut force = vec![0.0_f32; N * N];
        // Neighboring edge cells stir nearly the same place, so a quarter of them will do.
        for &i in edges.iter().filter(|&&i| (i % N + i / N).is_multiple_of(4)) {
            let (x, z) = ((i % N) as i32, (i / N) as i32);
            for dz in -reach.y..=reach.y {
                for dx in -reach.x..=reach.x {
                    let (x, z) = (x + dx, z + dz);
                    if x < 0 || z < 0 || x >= N as i32 || z >= N as i32 {
                        continue;
                    }
                    let away = (Vec2::new(dx as f32, dz as f32) * cell).length() / REACH;
                    let f = &mut force[z as usize * N + x as usize];
                    *f = f.max((1.0 - away * away).max(0.0));
                }
            }
        }
        let unrest = (sweep.length() * 14.0).min(1.0);
        for (w, f) in self.wake.iter_mut().zip(&force).filter(|(_, f)| **f > 0.0) {
            let push = Vec2::new(w[0], w[1]) + sweep * *f;
            [w[0], w[1]] = push.clamp_length_max(MAX_PUSH).to_array();
            w[2] = (w[2] + unrest * f).min(1.0);
        }
        self.restless = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell_at(x: f32, z: f32) -> usize {
        let i = |v: f32| ((v / 19.2 + 0.5) * N as f32) as usize;
        i(z) * N + i(x)
    }
    /// A box two meters wide and 1.5 high around x.
    fn with_box(x: f32) -> Vec<f32> {
        let inside = |i: usize| {
            let p = |k: usize| (k as f32 + 0.5) * 0.1 - 9.6;
            (p(i % N) - x).abs() < 1.0 && p(i / N).abs() < 1.0
        };
        (0..N * N)
            .map(|i| if inside(i) { 1.5 } else { 0.0 })
            .collect()
    }

    #[test]
    fn a_moving_object_leaves_a_record_and_sweeps_along_its_edges() {
        let cell = Vec2::splat(0.1);
        let at = |x: f32| [(7, Vec3::new(x, 0.0, 0.0))].into_iter();
        let mut g = Ground::new((1, vec![0.0; N * N]));
        g.change(&with_box(0.0), at(0.0), cell, 5.0);
        g.objects = 1;
        // The first look is no event.
        assert_eq!(g.heights[cell_at(0.0, 0.0)], [1.5, 1.5, LONG_AGO, LONG_AGO]);
        assert!(!g.settle(5.1));
        g.change(&with_box(0.3), at(0.3), cell, 6.0);
        assert_eq!(g.heights[cell_at(1.15, 0.0)], [1.5, 0.0, 6.0, LONG_AGO]);
        assert_eq!(g.heights[cell_at(-0.85, 0.0)], [0.0, 1.5, 6.0, LONG_AGO]);
        let front = g.wake[cell_at(1.5, 0.0)];
        assert!(
            front[0] > 0.1 && front[1] == 0.0 && front[2] > 0.3,
            "{front:?}"
        );
        assert_eq!(g.wake[cell_at(5.0, 0.0)], [0.0; 4]);
        // Back again: the second change keeps the time of the first.
        g.change(&with_box(0.0), at(0.0), cell, 7.0);
        assert_eq!(g.heights[cell_at(1.15, 0.0)], [0.0, 1.5, 7.0, 6.0]);
        let mut time = 7.0;
        while g.settle(time) || time < 7.1 {
            time += 0.1;
            assert!(time < 20.0, "the leaves never come to rest");
        }
    }
}
