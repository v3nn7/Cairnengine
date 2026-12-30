//! Approximate sky and solar access through the other boughs of one plant.
//! The shadow map still resolves actual leaves and neighbouring trees.
use super::{Vec3, Vertex};
use std::ops::Range;
use std::sync::OnceLock;

struct Cluster {
    start: usize,
    center: Vec3,
    area: f32,
}

fn clusters(vertices: &[Vertex], indices: &[u32], range: Range<u32>) -> Vec<Cluster> {
    indices[range.start as usize..range.end as usize]
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|tri| {
            let start = tri[0] as usize;
            let [u, v, layer] = vertices[start].uv_kind;
            // Mesh::card emits four consecutive vertices and two triangles.
            if !(layer == 0. || layer == 7.) || u != 0. || v != 1. {
                return None;
            }
            debug_assert_eq!(*tri, [start as u32, start as u32 + 2, start as u32 + 1]);
            let [a, b, c, d] = std::array::from_fn(|i| Vec3::from(vertices[start + i].position));
            // Average opposite edges to cancel the small twist in each card.
            let area = (b - a + d - c).cross(c - a + d - b).length() * 0.25;
            Some(Cluster {
                start,
                center: (a + b + c + d) * 0.25,
                area,
            })
        })
        .collect()
}

// Six hemispherical lobes. Compact angular weighting keeps a neighbour on
// the right from suppressing overhead light. The area term includes leaf
// coverage, mean projected area and saturation at very short distances.
fn access(p: Vec3, own: usize, sources: &[Cluster]) -> [Vec3; 2] {
    let mut positive = Vec3::ZERO;
    let mut negative = Vec3::ZERO;
    for b in sources {
        if own == b.start {
            continue;
        }
        let delta = b.center - p;
        let r2 = delta.length_squared().max(1e-10);
        let a = b.area * 0.17;
        let squared = delta * delta / r2;
        let depth = squared * squared * (a / (r2 + a));
        let plus = Vec3::select(delta.cmpgt(Vec3::ZERO), depth, Vec3::ZERO);
        positive += plus;
        negative += depth - plus;
    }
    [positive, negative].map(|d| (-d).exp())
}

fn pack(access: [Vec3; 2]) -> f32 {
    // All 24 bits survive the conversion to a finite f32 exactly. X and Y
    // of tint remain available for the tier sign, pigment and shoot rank.
    access
        .into_iter()
        .flat_map(|v| v.to_array())
        .enumerate()
        .fold(0u32, |bits, (i, x)| {
            bits | (((x * 15.).round() as u32) << (4 * i))
        }) as f32
}

pub(super) fn bake(
    vertices: &mut [Vertex],
    indices: &[u32],
    slot: usize,
    near: Range<u32>,
    mid: Range<u32>,
    shoots: Range<u32>,
) {
    // Template topology and local positions are independent of landscape
    // settings and seed. Cache by template, never by absolute vertex IDs.
    static CACHE: [OnceLock<Vec<[f32; 4]>>; 3] = [const { OnceLock::new() }; 3];
    let sources = clusters(vertices, indices, near);
    let far = clusters(vertices, indices, mid);
    let all = || sources.iter().chain(&far);
    let data = CACHE[slot].get_or_init(|| {
        all()
            .map(|b| {
                std::array::from_fn(|i| {
                    let p = Vec3::from(vertices[b.start + i].position);
                    pack(access(p.lerp(b.center, 0.18), b.start, &sources))
                })
            })
            .collect()
    });
    assert_eq!(data.len(), sources.len() + far.len());
    let mut sky = std::collections::HashMap::with_capacity(sources.len());
    for (b, values) in all().zip(data) {
        for (i, &value) in values.iter().enumerate() {
            vertices[b.start + i].tint[2] = value;
        }
        let rank = vertices[b.start].tint[1];
        if rank <= -1. {
            // Recover the same five sky-facing lobes as forest_vertex.
            // Average the four corners before replacing a whole bough.
            // Exact weights 13/25 and 3/25. Round once after all four
            // corners so half-level values never depend on FMA contraction.
            let light: u32 = values
                .iter()
                .map(|&v| {
                    let lobes = |shift: u32| ((v as u32) >> shift) & 15;
                    13 * lobes(4) + 3 * (lobes(0) + lobes(8) + lobes(12) + lobes(20))
                })
                .sum();
            let level = (light * 63 + 750) / 1500;
            assert!(sky.insert(rank.to_bits(), level as f32).is_none());
        }
    }
    // Keep the fractional seed for motion and atlas selection. An integer
    // skylight level fits beside it without enlarging the vertex stream.
    for &id in &indices[shoots.start as usize..shoots.end as usize] {
        let v = &mut vertices[id as usize];
        if matches!(v.uv_kind[2], 18. | 19. | 27.) {
            let code = sky[&v.tint[1].to_bits()];
            v.tint[2] = code + v.tint[2].fract().min(0.99999);
        }
    }
}

// Shrubs have four long shoots per bud. Estimate skylight at the middle
// of each shoot using the same six lobes as the large tree crowns. Its
// two shorter laterals share the estimate. Apply it before simplifying,
// so removing the fold never changes the shade or selected leaf variant.
pub(super) fn shade_sprays(vertices: &mut [Vertex], leaders: &[u32]) {
    let sources: Vec<_> = leaders
        .iter()
        .map(|&face| {
            let start = face as usize;
            let [a, b, c, d] = [0, 1, 4, 5].map(|i| Vec3::from(vertices[start + i].position));
            let area = (b - a + d - c).cross(c - a + d - b).length() * 0.25;
            Cluster {
                start,
                center: (a + b + c + d) * 0.25,
                area,
            }
        })
        .collect();
    for b in &sources {
        let [pos, neg] = access(b.center, b.start, &sources);
        let sky = 0.52 * pos.y + 0.12 * (pos.x + neg.x + pos.z + neg.z);
        let factor = 0.36 + 0.61 * sky;
        for v in &mut vertices[b.start..b.start + 14] {
            debug_assert!(matches!(v.uv_kind[2], 18. | 19. | 27.));
            v.tint[0] *= factor;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_neighbours_in_the_incident_direction_attenuate_light() {
        let blocker = [Cluster {
            start: 1,
            center: Vec3::Y,
            area: 2.,
        }];
        let open = [Vec3::ONE; 2];
        assert_eq!(access(Vec3::ZERO, 1, &blocker), open);
        assert_eq!(pack(open), 16_777_215.);
        let [pos, neg] = access(Vec3::ZERO, 0, &blocker);
        assert_eq!(neg, Vec3::ONE);
        assert_eq!((pos.x, pos.z), (1., 1.));
        assert!(pos.y < 0.8 && pos.y > 0.6);
        assert_eq!(access(Vec3::Y * 2., 0, &blocker), [neg, pos]);
        assert!(access(-Vec3::Y, 0, &blocker)[0].y > pos.y);
        assert_eq!(
            pack([Vec3::new(1., 0., 1.), Vec3::new(0., 1., 0.)]) as u32,
            0x0f0f0f
        );
    }
}
