//! Local river disturbances. During upload, intersect the actual stone
//! triangles with the mean water plane and bin only exposed contacts.
use super::*;
use cairn_scene::forest::{RIVER_AXIS_X, RIVER_LEVEL};
use glam::{Vec2, Vec3Swizzles};

// One metre per cell. Cover the whole reach, with room for the longest
// wave train beyond the bend and for the end shelves.
pub(super) const WIDTH: usize = 48;
pub(super) const DEPTH: usize = 328;
pub(super) const ORIGIN: Vec2 = Vec2::new(RIVER_AXIS_X - WIDTH as f32 * 0.5, -(DEPTH as f32) * 0.5);

#[derive(Clone, Copy, Debug)]
pub(super) struct Contact {
    pub center: Vec2,
    pub radius: f32,
}

impl Contact {
    pub fn from_stone(
        f: ForestSettings,
        vertices: &[geometry::Vertex],
        indices: &[u32],
    ) -> Option<Self> {
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        let mut exposed = false;
        // A buried skirt can intersect the water plane entirely under dry
        // ground. Require at least one intersection in the wet channel.
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            let [p, q, r] = [a, b, c].map(|i| Vec3::from(vertices[i as usize].position));
            for (u, v) in [(p, q), (q, r), (r, p)] {
                // In a closed, consistently wound mesh each edge has one
                // ascending copy. Ignore the descending and coplanar copies.
                if u.y <= RIVER_LEVEL && v.y > RIVER_LEVEL {
                    let hit = u.lerp(v, (RIVER_LEVEL - u.y) / (v.y - u.y)).xz();
                    lo = lo.min(hit);
                    hi = hi.max(hit);
                    if !exposed && f.ground(hit.x, hit.y) < RIVER_LEVEL - 0.007 {
                        exposed = true;
                    }
                }
            }
        }
        let radius = (hi - lo).element_sum() * 0.25;
        if !exposed || radius < 0.042 {
            return None;
        }
        Some(Self {
            center: (lo + hi) * 0.5,
            radius,
        })
    }

    fn reach(self) -> f32 {
        0.46 + 5.25 * self.radius
    }

    fn cells(self, mut append: impl FnMut(usize)) {
        let p = self.center - ORIGIN;
        let extent = self.reach();
        let lower = (p - extent).floor().max(Vec2::ZERO).as_uvec2();
        let upper = (p + extent)
            .ceil()
            .min(Vec2::new(WIDTH as f32, DEPTH as f32))
            .as_uvec2();
        for z in lower.y..upper.y {
            for x in lower.x..upper.x {
                let nearest = (p - Vec2::new(x as f32 + 0.5, z as f32 + 0.5)).abs() - 0.5;
                if nearest.max(Vec2::ZERO).length_squared() <= extent * extent {
                    append(z as usize * WIDTH + x as usize);
                }
            }
        }
    }
}

// One tightly packed storage buffer. The first entry describes the grid,
// each cell holds a half-open range, and each referenced record is one
// stone's waterline centre, effective radius and finite influence range.
fn pack(contacts: &[Contact]) -> Vec<[f32; 4]> {
    let mut cells = vec![0usize; WIDTH * DEPTH];
    for contact in contacts {
        contact.cells(|id| cells[id] += 1);
    }
    let mut count = 1 + cells.len();
    let mut records = vec![[0.; 4]; count];
    records[0] = [ORIGIN.x, ORIGIN.y, WIDTH as f32, DEPTH as f32];
    for (i, cursor) in cells.iter_mut().enumerate() {
        let start = count;
        count += *cursor;
        *cursor = start;
        records[1 + i] = [start as f32, count as f32, 0., 0.];
    }
    records.resize(count, [0.; 4]);
    for &contact in contacts {
        let p = contact.center;
        let record = [p.x, p.y, contact.radius, contact.reach()];
        contact.cells(|id| {
            records[cells[id]] = record;
            cells[id] += 1;
        });
    }
    records
}

pub(super) fn upload(d: &wgpu::Device, contacts: &[Contact]) -> wgpu::Buffer {
    let records = pack(contacts);
    d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("River waterline contacts"),
        contents: bytemuck::cast_slice(&records),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_scene::forest::river_center;

    #[test]
    fn only_a_waterline_above_the_bed_creates_a_wake() {
        let f = ForestSettings::default();
        let x = river_center(0.);
        let stone = |x: f32, y: f32| {
            // Four triangles around each cap with tips half a metre apart
            // vertically. The contour halfway up has radius 0.25 m.
            let vertices = [
                Vec3::Y,
                Vec3::X,
                Vec3::Z,
                Vec3::NEG_X,
                Vec3::NEG_Z,
                Vec3::NEG_Y,
            ]
            .map(|v| {
                let mut vert = geometry::Vertex::zeroed();
                vert.position = (Vec3::new(x, y, 0.) + v * 0.25).to_array();
                vert
            });
            Contact::from_stone(
                f,
                &vertices,
                &[
                    0, 2, 1, 0, 3, 2, 0, 4, 3, 0, 1, 4, 5, 1, 2, 5, 2, 3, 5, 3, 4, 5, 4, 1,
                ],
            )
        };
        assert_eq!(stone(x, RIVER_LEVEL).unwrap().radius, 0.25);
        assert!(stone(x, RIVER_LEVEL - 0.31).is_none());
        assert!(stone(x, RIVER_LEVEL + 0.31).is_none());
        assert!(stone(x - 15., RIVER_LEVEL).is_none());
    }

    #[test]
    fn grid_covers_adjacent_cells_with_the_same_contact() {
        let p = Vec2::new(54.99, -0.01);
        let c = Contact {
            center: p,
            radius: 0.21,
        };
        let records = pack(&[c]);
        for x in [54, 55] {
            for z in [-1, 0] {
                let i = (x - ORIGIN.x as i32) as usize + (z - ORIGIN.y as i32) as usize * WIDTH;
                let [start, end, _, _] = records[1 + i];
                assert_eq!(end - start, 1.);
                assert_eq!(records[start as usize], [p.x, p.y, c.radius, c.reach()]);
            }
        }
        assert_eq!(records[1][0], records[1][1]);
    }

    #[test]
    fn contacts_match_generated_banks_and_are_local() {
        let f = ForestSettings {
            relief: 0.65,
            ..Default::default()
        };
        let mut m = Mesh::build(f);
        let contacts = &m.contacts;
        let records = pack(contacts);
        let max_count = records[1..=WIDTH * DEPTH]
            .iter()
            .map(|r| (r[1] - r[0]) as usize)
            .max()
            .unwrap();
        println!(
            "{} exposed stones, {} bytes, max {} per metre",
            contacts.len(),
            records.len() * 16,
            max_count
        );
        assert!(contacts.len() > 100 && max_count < 32 && records.len() * 16 < 1_048_576);
        for c in contacts {
            assert!(c.radius.is_finite() && c.radius >= 0.042 && c.radius < 0.6);
            let p = c.center;
            assert!((p.x - river_center(p.y)).abs() < 8.5);
            let mut found = false;
            c.cells(|id| {
                let [a, b, _, _] = records[id + 1];
                assert!(records[a as usize..b as usize].contains(&[p.x, p.y, c.radius, c.reach()]));
                found = true;
            });
            assert!(found);
        }
        m.release_upload_data();
        assert_eq!(m.contacts.capacity(), 0);
        let dry = Mesh::build(ForestSettings { river: false, ..f });
        assert!(dry.contacts.is_empty());
    }
}
