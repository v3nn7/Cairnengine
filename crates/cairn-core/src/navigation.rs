//! Grid-based A* `Navigation` pathfinder and lightweight `RvoCrowd` velocity avoidance.

use glam::Vec2;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GridCell {
    pub x: i32,
    pub z: i32,
}

#[derive(Debug, Clone)]
struct OpenNode {
    cell: GridCell,
    f_score: i32,
}

impl PartialEq for OpenNode {
    fn eq(&self, other: &Self) -> bool {
        self.f_score == other.f_score && self.cell == other.cell
    }
}

impl Eq for OpenNode {}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| self.cell.cmp(&other.cell))
    }
}

impl PartialOrd for OpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Walkable 2D navigation grid supporting fast 4-neighbor A* pathfinding.
#[derive(Debug, Clone)]
pub struct NavGrid {
    pub width: i32,
    pub height: i32,
    blocked: Vec<bool>,
}

impl NavGrid {
    pub fn new(width: i32, height: i32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        Self {
            width: w,
            height: h,
            blocked: vec![false; (w * h) as usize],
        }
    }

    pub fn in_bounds(&self, c: GridCell) -> bool {
        c.x >= 0 && c.z >= 0 && c.x < self.width && c.z < self.height
    }

    pub fn set_blocked(&mut self, c: GridCell, blocked: bool) {
        if self.in_bounds(c) {
            self.blocked[(c.z * self.width + c.x) as usize] = blocked;
        }
    }

    pub fn is_walkable(&self, c: GridCell) -> bool {
        self.in_bounds(c) && !self.blocked[(c.z * self.width + c.x) as usize]
    }

    /// Finds a shortest walkable path from `start` to `goal` using Manhattan-heuristic A*.
    pub fn find_path(&self, start: GridCell, goal: GridCell) -> Option<Vec<GridCell>> {
        if !self.is_walkable(start) || !self.is_walkable(goal) {
            return None;
        }
        let heuristic = |a: GridCell, b: GridCell| (a.x - b.x).abs() + (a.z - b.z).abs();
        let mut open = BinaryHeap::new();
        let mut came_from: BTreeMap<GridCell, GridCell> = BTreeMap::new();
        let mut g_score: BTreeMap<GridCell, i32> = BTreeMap::new();

        g_score.insert(start, 0);
        open.push(OpenNode {
            cell: start,
            f_score: heuristic(start, goal),
        });

        while let Some(OpenNode { cell: cur, .. }) = open.pop() {
            if cur == goal {
                let mut path = vec![cur];
                let mut p = cur;
                while let Some(&prev) = came_from.get(&p) {
                    path.push(prev);
                    p = prev;
                }
                path.reverse();
                return Some(path);
            }
            let cur_g = g_score[&cur];
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let next = GridCell {
                    x: cur.x + dx,
                    z: cur.z + dz,
                };
                if !self.is_walkable(next) {
                    continue;
                }
                let tentative_g = cur_g + 1;
                if tentative_g < *g_score.get(&next).unwrap_or(&i32::MAX) {
                    came_from.insert(next, cur);
                    g_score.insert(next, tentative_g);
                    open.push(OpenNode {
                        cell: next,
                        f_score: tentative_g + heuristic(next, goal),
                    });
                }
            }
        }
        None
    }
}

/// Lightweight crowd agent with reciprocal-style separation steering (`RvoCrowd`).
#[derive(Debug, Clone, Copy)]
pub struct CrowdAgent {
    pub id: u64,
    pub position: Vec2,
    pub preferred_velocity: Vec2,
    pub velocity: Vec2,
    pub radius: f32,
    pub max_speed: f32,
}

#[derive(Debug, Default)]
pub struct RvoCrowd {
    pub agents: Vec<CrowdAgent>,
}

impl RvoCrowd {
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        let snapshot: Vec<CrowdAgent> = self.agents.clone();
        for (i, agent) in self.agents.iter_mut().enumerate() {
            let mut steer = agent.preferred_velocity;
            for (j, other) in snapshot.iter().enumerate() {
                if i == j {
                    continue;
                }
                let diff = agent.position - other.position;
                let dist = diff.length();
                let min_sep = agent.radius + other.radius + 0.25;
                if dist < min_sep && dist > 1e-4 {
                    let push = (min_sep - dist) / min_sep;
                    steer += (diff / dist) * (push * agent.max_speed * 1.5);
                }
            }
            if steer.length() > agent.max_speed {
                steer = steer.normalize() * agent.max_speed;
            }
            agent.velocity = steer;
            agent.position += agent.velocity * dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_grid_routes_around_obstacle_wall() {
        let mut grid = NavGrid::new(5, 5);
        for z in 0..4 {
            grid.set_blocked(GridCell { x: 2, z }, true);
        }
        let path = grid
            .find_path(GridCell { x: 0, z: 0 }, GridCell { x: 4, z: 0 })
            .unwrap();
        assert_eq!(path.first(), Some(&GridCell { x: 0, z: 0 }));
        assert_eq!(path.last(), Some(&GridCell { x: 4, z: 0 }));
        assert!(path.iter().all(|&c| grid.is_walkable(c)));
    }

    #[test]
    fn rvo_crowd_separates_overlapping_agents() {
        let mut crowd = RvoCrowd {
            agents: vec![
                CrowdAgent {
                    id: 1,
                    position: Vec2::new(0.0, 0.0),
                    preferred_velocity: Vec2::ZERO,
                    velocity: Vec2::ZERO,
                    radius: 0.5,
                    max_speed: 3.0,
                },
                CrowdAgent {
                    id: 2,
                    position: Vec2::new(0.5, 0.0),
                    preferred_velocity: Vec2::ZERO,
                    velocity: Vec2::ZERO,
                    radius: 0.5,
                    max_speed: 3.0,
                },
            ],
        };
        crowd.step(0.1);
        let dist = crowd.agents[0].position.distance(crowd.agents[1].position);
        assert!(dist > 0.5);
    }
}
