//! Height maps of the objects in a scene, for everything that falls on them.
//!
//! The upward faces of an object are rasterized once, relative to its origin. Moving the object
//! only moves that footprint, so a map follows a car through the scene at little cost.
use cairn_scene::{Entity, Scene};
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

/// Marks the cells that no object covers.
pub(crate) const OPEN: f32 = -1.0e9;
/// Cells along the longer side of a footprint at most.
const MAX_SIDE: usize = 1024;

pub(crate) type Mesh = Arc<(Vec<Vec3>, Vec<u32>)>;

/// An object that holds rain and leaves.
pub(crate) struct Solid {
    pub id: u64,
    pub path: Option<String>,
    pub world: Mat4,
}

/// A rectangle of square or oblong cells in the ground plane, rows along x.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Grid {
    pub center: Vec2,
    pub cell: Vec2,
    pub side: usize,
    /// Surfaces above this height do not count.
    pub top: f32,
}

impl Grid {
    /// Column and row that contain a point, as fractions.
    fn at(&self, p: Vec2) -> Vec2 {
        (p - self.center) / self.cell + 0.5 * self.side as f32
    }
    pub fn middle(&self, x: usize, z: usize) -> Vec2 {
        self.center + (Vec2::new(x as f32, z as f32) + 0.5 - 0.5 * self.side as f32) * self.cell
    }
}

pub(crate) struct Footprint {
    key: u64,
    /// Lower corner relative to the origin of the object.
    pub low: Vec2,
    pub size: [usize; 2],
    pub heights: Vec<f32>,
}

#[derive(Default)]
pub(crate) struct Covers {
    /// By object and by user of the map, as users have different cells.
    footprints: HashMap<(u64, u64), Footprint>,
}

/// Visible objects that are solid enough to lie on.
pub(crate) fn solids(
    scene: &Scene,
    visible: impl Fn(u64) -> bool,
    world: impl Fn(u64) -> Mat4,
) -> Vec<Solid> {
    let solid = |o: &&Entity| {
        o.has_mesh_renderer
            && o.opacity > 0.5
            && !o.tag.eq_ignore_ascii_case("water")
            && o.tag != crate::snow_caps::TAG
            && !crate::scene_transport_bridge::is_proxy(o)
            && visible(o.id)
    };
    let model = |o: &Entity| {
        let path = o.mesh_path.as_deref().map(str::trim)?;
        (!path.is_empty()).then(|| path.to_owned())
    };
    let all = scene.entities.iter().filter(solid).map(|o| Solid {
        id: o.id,
        path: model(o),
        world: world(o.id),
    });
    all.filter(|s| s.world.is_finite()).collect()
}

/// Changes when an object in reach of the grid changes.
pub(crate) fn fingerprint(grid: &Grid, solids: &[Solid], epoch: u64) -> u64 {
    let mut h = DefaultHasher::new();
    epoch.hash(&mut h);
    let own = [
        grid.center.x,
        grid.center.y,
        grid.cell.x,
        grid.cell.y,
        grid.top,
    ];
    own.map(f32::to_bits).hash(&mut h);
    for s in solids.iter().filter(|s| in_reach(grid, s)) {
        (s.id, &s.path).hash(&mut h);
        s.world.to_cols_array().map(f32::to_bits).hash(&mut h);
    }
    h.finish()
}

fn in_reach(grid: &Grid, s: &Solid) -> bool {
    // Model sizes are unknown here. Eight meters per unit of scale cover cars and houses.
    let m = s.world;
    let reach = 8.0 * (m.x_axis.length() + m.y_axis.length() + m.z_axis.length());
    let away = (Vec2::new(m.w_axis.x, m.w_axis.z) - grid.center).abs();
    (away - 0.5 * grid.side as f32 * grid.cell)
        .cmplt(Vec2::splat(reach))
        .all()
}

impl Covers {
    pub fn clear(&mut self) {
        self.footprints.clear();
    }

    /// Raises `map` to the highest upward surface in every cell.
    pub fn raise(
        &mut self,
        user: u64,
        grid: &Grid,
        solids: &[Solid],
        epoch: u64,
        mut mesh: impl FnMut(Option<&str>) -> Option<Mesh>,
        map: &mut [f32],
    ) {
        self.footprints
            .retain(|(u, id), _| *u != user || solids.iter().any(|s| s.id == *id));
        for s in solids.iter().filter(|s| in_reach(grid, s)) {
            let linear = Mat3::from_mat4(s.world);
            let mut h = DefaultHasher::new();
            (epoch, &s.path).hash(&mut h);
            linear.to_cols_array().map(f32::to_bits).hash(&mut h);
            grid.cell.to_array().map(f32::to_bits).hash(&mut h);
            let key = h.finish();
            let slot = (user, s.id);
            if self.footprints.get(&slot).is_none_or(|f| f.key != key) {
                let Some(mesh) = mesh(s.path.as_deref()) else {
                    continue;
                };
                let made = footprint(key, &mesh, linear, grid.cell);
                self.footprints.insert(slot, made);
            }
            let origin = s.world.w_axis.truncate();
            place(&self.footprints[&slot], origin, grid, map);
        }
    }
}

fn place(f: &Footprint, origin: Vec3, grid: &Grid, map: &mut [f32]) {
    let low = Vec2::new(origin.x, origin.z) + f.low;
    let size = Vec2::new(f.size[0] as f32, f.size[1] as f32) * grid.cell;
    let range = |from: f32, to: f32| {
        let clip = |v: f32| v.clamp(0.0, grid.side as f32) as usize;
        clip(from.floor())..clip(to.ceil())
    };
    let (a, b) = (grid.at(low), grid.at(low + size));
    for z in range(a.y, b.y) {
        for x in range(a.x, b.x) {
            let p = ((grid.middle(x, z) - low) / grid.cell).floor();
            if p.x < 0.0 || p.y < 0.0 {
                continue;
            }
            let (i, k) = (p.x as usize, p.y as usize);
            if i >= f.size[0] || k >= f.size[1] {
                continue;
            }
            let y = f.heights[k * f.size[0] + i] + origin.y;
            let cell = &mut map[z * grid.side + x];
            if y < grid.top && y > *cell {
                *cell = y;
            }
        }
    }
}

pub(crate) fn footprint(key: u64, mesh: &Mesh, linear: Mat3, cell: Vec2) -> Footprint {
    let points: Vec<Vec3> = mesh.0.iter().map(|&p| linear * p).collect();
    let flat = |p: &Vec3| Vec2::new(p.x, p.z);
    let low = points.iter().map(flat).fold(Vec2::MAX, Vec2::min);
    let high = points.iter().map(flat).fold(Vec2::MIN, Vec2::max);
    let count = ((high - low) / cell).ceil().max(Vec2::ONE);
    let size = [count.x, count.y].map(|n| {
        if n.is_finite() {
            (n as usize).min(MAX_SIDE)
        } else {
            1
        }
    });
    let mut heights = vec![OPEN; size[0] * size[1]];
    for t in mesh.1.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| points[i as usize]);
        let normal = (b - a).cross(c - a);
        // Steep faces hold nothing.
        if normal.y.abs() < 0.35 * normal.length() || normal.y == 0.0 {
            continue;
        }
        let corner = |p: Vec3| (flat(&p) - low) / cell - 0.5;
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        let (lo, hi) = (corner(lo), corner(hi));
        let range = |lo: f32, hi: f32, n: usize| {
            lo.ceil().max(0.0) as usize..((hi.floor() + 1.0).max(0.0) as usize).min(n)
        };
        for z in range(lo.y, hi.y, size[1]) {
            for x in range(lo.x, hi.x, size[0]) {
                let p = low + (Vec2::new(x as f32, z as f32) + 0.5) * cell;
                let side = |u: Vec3, v: Vec3| (v.x - u.x) * (p.y - u.z) - (v.z - u.z) * (p.x - u.x);
                let e = [side(a, b), side(b, c), side(c, a)];
                if e.iter().any(|&v| v < 0.0) && e.iter().any(|&v| v > 0.0) {
                    continue;
                }
                let y = a.y - ((p.x - a.x) * normal.x + (p.y - a.z) * normal.z) / normal.y;
                let h = &mut heights[z * size[0] + x];
                *h = h.max(y);
            }
        }
    }
    Footprint {
        key,
        low,
        size,
        heights,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn cube() -> Mesh {
        let (vertices, indices) = crate::mesh::unit_cube_geometry();
        let points = vertices.iter().map(|v| Vec3::from(v.position)).collect();
        Arc::new((points, indices.iter().map(|&i| u32::from(i)).collect()))
    }
    pub fn solid(at: Vec3) -> Solid {
        Solid {
            id: 1,
            path: None,
            world: Mat4::from_translation(at) * Mat4::from_scale(Vec3::new(4.0, 2.0, 2.0)),
        }
    }

    #[test]
    fn a_footprint_follows_its_object_without_touching_the_mesh_again() {
        let grid = Grid {
            center: Vec2::ZERO,
            cell: Vec2::splat(0.1),
            side: 160,
            top: 8.0,
        };
        let mut covers = Covers::default();
        let mut reads = 0;
        for at in [
            Vec3::Y,
            Vec3::new(3.0, 1.0, -2.0),
            Vec3::new(3.05, 1.5, -2.0),
        ] {
            let mut map = vec![0.0; 160 * 160];
            let mesh = |_: Option<&str>| {
                reads += 1;
                Some(cube())
            };
            covers.raise(0, &grid, &[solid(at)], 0, mesh, &mut map);
            let height = |x: f32, z: f32| {
                let p = grid.at(Vec2::new(x, z));
                map[p.y as usize * 160 + p.x as usize]
            };
            for (x, z) in [(0.0, 0.0), (1.8, 0.8), (-1.8, -0.8)] {
                assert_eq!(height(at.x + x, at.z + z), at.y + 1.0);
            }
            for (x, z) in [(2.3, 0.0), (0.0, 1.3)] {
                assert_eq!(height(at.x + x, at.z + z), 0.0);
            }
        }
        assert_eq!(reads, 1);
    }

    #[test]
    fn surfaces_above_the_release_height_and_distant_objects_do_not_count() {
        let grid = Grid {
            center: Vec2::ZERO,
            cell: Vec2::splat(0.25),
            side: 32,
            top: 1.5,
        };
        let mut map = vec![0.0; 32 * 32];
        let mut covers = Covers::default();
        let objects = [solid(Vec3::Y)];
        covers.raise(0, &grid, &objects, 0, |_| Some(cube()), &mut map);
        assert!(map.iter().all(|&h| h == 0.0));
        let far = [solid(Vec3::X * 900.0)];
        let near = fingerprint(&grid, &objects, 0);
        assert_ne!(near, fingerprint(&grid, &[], 0));
        assert_eq!(fingerprint(&grid, &far, 0), fingerprint(&grid, &[], 0));
    }
}
