//! Binned SAH bounding volume hierarchy, built on all CPU cores.
use bytemuck::{Pod, Zeroable};
use glam::Vec3;

/// Triangles per leaf. Leaves are contiguous in the reordered triangle list.
const LEAF: usize = 4;
const BINS: usize = 16;
/// Below this depth nodes split in the middle, so the traversal stack of the shader suffices.
const SAH_DEPTH: usize = 24;
/// Entries of the traversal stack in `trace.wgsl`.
#[cfg(test)]
pub(super) const STACK: usize = 48;
/// Smaller subtrees are not worth a thread.
const PARALLEL: usize = 1 << 15;

/// Both children of an inner node. `count > 0` marks a leaf and makes `first` a triangle index.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(super) struct Node {
    pub low: [f32; 3],
    pub first: u32,
    pub high: [f32; 3],
    pub count: u32,
    pub low_b: [f32; 3],
    pub first_b: u32,
    pub high_b: [f32; 3],
    pub count_b: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Item {
    pub low: Vec3,
    pub id: u32,
    pub high: Vec3,
}

impl Item {
    pub fn new(id: u32, p: [Vec3; 3]) -> Self {
        Self {
            low: p[0].min(p[1]).min(p[2]),
            id,
            high: p[0].max(p[1]).max(p[2]),
        }
    }
    fn center(&self) -> Vec3 {
        (self.low + self.high) * 0.5
    }
}

#[derive(Clone, Copy)]
struct Bounds(Vec3, Vec3);

impl Bounds {
    const EMPTY: Self = Self(Vec3::INFINITY, Vec3::NEG_INFINITY);
    fn add(&mut self, low: Vec3, high: Vec3) {
        self.0 = self.0.min(low);
        self.1 = self.1.max(high);
    }
    fn area(&self) -> f32 {
        let d = (self.1 - self.0).max(Vec3::ZERO);
        d.x * d.y + d.y * d.z + d.z * d.x
    }
}

#[derive(Clone, Copy)]
struct Child {
    bounds: Bounds,
    first: u32,
    count: u32,
}

/// Builds the hierarchy and sorts `items` into leaf order. The root is node 0.
pub(super) fn build(items: &mut [Item]) -> Vec<Node> {
    let mut nodes = Vec::new();
    if items.is_empty() {
        return nodes;
    }
    let root = subtree(items, 0, 0, &mut nodes);
    if root.count > 0 {
        // A scene of one leaf: both children are that leaf.
        nodes.push(node(root, root));
    }
    nodes
}

fn node(a: Child, b: Child) -> Node {
    Node {
        low: a.bounds.0.to_array(),
        first: a.first,
        high: a.bounds.1.to_array(),
        count: a.count,
        low_b: b.bounds.0.to_array(),
        first_b: b.first,
        high_b: b.bounds.1.to_array(),
        count_b: b.count,
    }
}

fn subtree(items: &mut [Item], offset: usize, depth: usize, nodes: &mut Vec<Node>) -> Child {
    let mut bounds = Bounds::EMPTY;
    let mut centers = Bounds::EMPTY;
    for i in items.iter() {
        bounds.add(i.low, i.high);
        centers.add(i.center(), i.center());
    }
    if items.len() <= LEAF {
        return Child {
            bounds,
            first: offset as u32,
            count: items.len() as u32,
        };
    }
    let middle = split(items, &centers, depth);
    let (left, right) = items.split_at_mut(middle);
    let index = nodes.len();
    nodes.push(Node::zeroed());
    let (a, b) = if left.len().min(right.len()) >= PARALLEL {
        let mut other = Vec::new();
        let (a, mut b) = std::thread::scope(|s| {
            let task = s.spawn(|| subtree(right, offset + middle, depth + 1, &mut other));
            let a = subtree(left, offset, depth + 1, nodes);
            (a, task.join().expect("BVH worker"))
        });
        // The other half numbered its nodes from zero.
        let base = nodes.len() as u32;
        for n in &mut other {
            n.first += if n.count == 0 { base } else { 0 };
            n.first_b += if n.count_b == 0 { base } else { 0 };
        }
        b.first += if b.count == 0 { base } else { 0 };
        nodes.append(&mut other);
        (a, b)
    } else {
        let a = subtree(left, offset, depth + 1, nodes);
        (a, subtree(right, offset + middle, depth + 1, nodes))
    };
    nodes[index] = node(a, b);
    Child {
        bounds,
        first: index as u32,
        count: 0,
    }
}

/// Partitions the items and returns the size of the first half, never zero or all.
fn split(items: &mut [Item], centers: &Bounds, depth: usize) -> usize {
    let size = centers.1 - centers.0;
    let wide = match size.max_element() {
        x if x == size.x => 0,
        y if y == size.y => 1,
        _ => 2,
    };
    let half = items.len() / 2;
    let by_median = |items: &mut [Item]| {
        items.select_nth_unstable_by(half, |a, b| a.center()[wide].total_cmp(&b.center()[wide]));
        half
    };
    if depth >= SAH_DEPTH || size[wide] <= 1e-9 {
        return by_median(items);
    }
    let scale = Vec3::select(
        size.cmpgt(Vec3::splat(1e-9)),
        BINS as f32 * 0.9999 / size,
        Vec3::ZERO,
    );
    let bin = |i: &Item| {
        ((i.center() - centers.0) * scale)
            .as_uvec3()
            .min(glam::UVec3::splat(BINS as u32 - 1))
    };
    let mut bins = [[(Bounds::EMPTY, 0usize); BINS]; 3];
    for i in items.iter() {
        let b = bin(i);
        for axis in 0..3 {
            let slot = &mut bins[axis][b[axis] as usize];
            slot.0.add(i.low, i.high);
            slot.1 += 1;
        }
    }
    let mut best = (f32::INFINITY, 0, 0);
    for (axis, bins) in bins.iter().enumerate() {
        if scale[axis] == 0.0 {
            continue;
        }
        let mut right = [0.0; BINS];
        let (mut b, mut n) = (Bounds::EMPTY, 0);
        for k in (1..BINS).rev() {
            b.add(bins[k].0.0, bins[k].0.1);
            n += bins[k].1;
            right[k] = if n == 0 {
                f32::INFINITY
            } else {
                b.area() * n as f32
            };
        }
        let (mut b, mut n) = (Bounds::EMPTY, 0);
        for k in 1..BINS {
            b.add(bins[k - 1].0.0, bins[k - 1].0.1);
            n += bins[k - 1].1;
            if n > 0 {
                let cost = b.area() * n as f32 + right[k];
                if cost < best.0 {
                    best = (cost, axis, k);
                }
            }
        }
    }
    let (cost, axis, at) = best;
    if !cost.is_finite() {
        return by_median(items);
    }
    let mut first = 0;
    for i in 0..items.len() {
        if (bin(&items[i])[axis] as usize) < at {
            items.swap(first, i);
            first += 1;
        }
    }
    if first == 0 || first == items.len() {
        return by_median(items);
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic generator, so that failures repeat.
    fn random(state: &mut u32) -> f32 {
        *state = state.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let x = ((*state >> ((*state >> 28) + 4)) ^ *state).wrapping_mul(277_803_737);
        ((x >> 22) ^ x) as f32 / u32::MAX as f32
    }

    fn hit(p: &[Vec3; 3], o: Vec3, d: Vec3) -> f32 {
        let (e1, e2) = (p[1] - p[0], p[2] - p[0]);
        let q = d.cross(e2);
        let det = e1.dot(q);
        if det.abs() < 1e-12 {
            return f32::INFINITY;
        }
        let s = o - p[0];
        let (u, r) = (s.dot(q) / det, s.cross(e1));
        let (v, t) = (d.dot(r) / det, e2.dot(r) / det);
        if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-4 {
            t
        } else {
            f32::INFINITY
        }
    }

    /// The same walk as `trace.wgsl`. Also returns the deepest stack.
    fn walk(nodes: &[Node], tris: &[[Vec3; 3]], o: Vec3, d: Vec3) -> (f32, usize) {
        let (mut best, mut stack, mut deepest) = (f32::INFINITY, vec![0u32], 1);
        let slab = |low: [f32; 3], high: [f32; 3], best: f32| {
            let (a, b) = ((Vec3::from(low) - o) / d, (Vec3::from(high) - o) / d);
            let near = a.min(b).max_element().max(0.0);
            near <= a.max(b).min_element().min(best)
        };
        while let Some(i) = stack.pop() {
            let n = nodes[i as usize];
            for (low, high, first, count) in [
                (n.low, n.high, n.first, n.count),
                (n.low_b, n.high_b, n.first_b, n.count_b),
            ] {
                if !slab(low, high, best) {
                    continue;
                }
                if count == 0 {
                    stack.push(first);
                }
                for t in &tris[first as usize..(first + count) as usize] {
                    best = best.min(hit(t, o, d));
                }
            }
            deepest = deepest.max(stack.len());
        }
        (best, deepest)
    }

    fn check(tris: Vec<[Vec3; 3]>, rays: usize) {
        let mut items: Vec<_> = (0..).zip(&tris).map(|(i, t)| Item::new(i, *t)).collect();
        let nodes = build(&mut items);
        let mut seen: Vec<_> = items.iter().map(|i| i.id).collect();
        let sorted: Vec<_> = items.iter().map(|i| tris[i.id as usize]).collect();
        seen.sort_unstable();
        assert!(seen.iter().copied().eq(0..tris.len() as u32));
        let mut s = 7;
        for _ in 0..rays {
            let mut v = || Vec3::new(random(&mut s), random(&mut s), random(&mut s)) * 2.0 - 1.0;
            let (o, d) = (v() * 12.0, v().normalize());
            let expected = tris
                .iter()
                .map(|t| hit(t, o, d))
                .fold(f32::INFINITY, f32::min);
            let (found, deepest) = walk(&nodes, &sorted, o, d);
            assert_eq!(found, expected);
            assert!(deepest < STACK);
        }
    }

    #[test]
    fn every_ray_finds_the_same_hit_as_testing_all_triangles() {
        let mut s = 1;
        let mut v =
            |k: f32| Vec3::new(random(&mut s), random(&mut s), random(&mut s)) * k - 0.5 * k;
        for n in [1, 4, 5, 900] {
            let tris = (0..n)
                .map(|_| {
                    let c = v(18.0);
                    [c + v(2.0), c + v(2.0), c + v(2.0)]
                })
                .collect();
            check(tris, 400);
        }
    }

    #[test]
    fn threads_and_identical_triangles_keep_the_tree_valid() {
        let mut s = 3;
        let mut v =
            |k: f32| Vec3::new(random(&mut s), random(&mut s), random(&mut s)) * k - 0.5 * k;
        let mut tris: Vec<_> = (0..4 * PARALLEL)
            .map(|_| {
                let c = v(18.0);
                [c + v(0.2), c + v(0.2), c + v(0.2)]
            })
            .collect();
        // Coincident centers cannot be separated by any plane.
        tris.extend(vec![tris[0]; 5000]);
        check(tris, 20);
    }

    #[test]
    fn no_triangles_make_no_nodes() {
        assert!(build(&mut []).is_empty());
    }
}
