//! Translational scene-body contacts. Continuous relative sweeps choose impact
//! time, then a constrained, inelastic impulse shares motion according to mass.
//! Static scene contacts are solved in the same island, so a light crate pinned
//! against a wall isn't pushed through it by a heavier crate.

use super::scene_boxes::{Hit, SKIN, SceneBox, SolidSet};
use crate::broadphase::{Aabb, SapEntry, sweep_and_prune_pairs};
use glam::Vec3;
use std::collections::BTreeMap;

const BAND: f32 = 8.0 * SKIN;
const MAX_EVENTS: usize = 32;
const SOLVER_PASSES: usize = 12;

#[derive(Clone, Copy)]
pub(super) struct Mover {
    pub(super) index: usize,
    pub(super) id: u64,
    pub(super) shape: SceneBox,
    pub(super) start: Vec3,
    pub(super) velocity: Vec3,
    inverse_mass: f32,
    on_fixed_ground: bool,
}

impl Mover {
    pub(super) fn new(index: usize, id: u64, shape: SceneBox, velocity: Vec3, mass: f32) -> Self {
        let mass = if mass.is_finite() && mass > 0.0 {
            mass.clamp(1e-5, 1e15)
        } else {
            1.0
        };
        Self {
            index,
            id,
            shape,
            start: shape.center,
            velocity,
            inverse_mass: mass.recip(),
            on_fixed_ground: false,
        }
    }

    fn envelope(&self, movement: Vec3, pad: f32) -> Aabb {
        let ext = self.shape.extent() + Vec3::splat(pad);
        let end = self.shape.center + movement;
        Aabb::new(
            self.shape.center.min(end) - ext,
            self.shape.center.max(end) + ext,
        )
    }
}

fn candidates(bodies: &[Mover], dt: f32, pad: f32) -> Vec<(u64, u64)> {
    if bodies.len() == 2 {
        return vec![(0, 1)];
    }
    let entries: Vec<_> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| SapEntry::new(i as u64, b.envelope(b.velocity * dt, pad)))
        .collect();
    sweep_and_prune_pairs(&entries)
}

pub(super) fn advance(
    bodies: &mut [Mover],
    solids: &SolidSet,
    ground: f32,
    dt: f32,
    scratch: &mut Vec<u32>,
) {
    if bodies.is_empty() {
        return;
    }
    bodies.sort_unstable_by_key(|b| b.id);
    let alone = |b: &mut Mover, scratch: &mut Vec<u32>| {
        let displacement = solids.move_body(b.shape, &mut b.velocity, dt, ground, true, scratch);
        b.shape.center += displacement;
    };
    if bodies.len() == 1 {
        alone(&mut bodies[0], scratch);
        return;
    }

    // Kinetic energy cannot increase through these inelastic impulses. Bound each
    // body's reach even if another body transfers momentum halfway through the frame.
    // Islands have independent iteration budgets; a busy stack cannot stall distant props.
    let energy: f64 = bodies
        .iter()
        .map(|b| b.velocity.as_dvec3().length_squared() / f64::from(b.inverse_mass))
        .sum();
    let entries: Vec<_> = bodies
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let reach = ((energy * f64::from(b.inverse_mass)).sqrt() * f64::from(dt))
                .min(f64::from(f32::MAX) / 8.0) as f32;
            SapEntry::new(i as u64, b.envelope(Vec3::ZERO, reach + BAND))
        })
        .collect();
    // These are *possible* reach volumes, not actual contacts. Do not materialise
    // O(n²) candidate edges when one fast/heavy body makes all envelopes wide.
    // On each axis overlapping intervals belong to the same connected segment;
    // a true 3D pair necessarily has all three segment labels in common. The
    // narrower per-event SAP and SAT still decide which bodies actually touch.
    let mut order: Vec<_> = (0..bodies.len()).collect();
    let mut labels = vec![[0usize; 3]; bodies.len()];
    for axis in 0..3 {
        order.sort_unstable_by(|&a, &b| {
            entries[a].aabb.min[axis]
                .total_cmp(&entries[b].aabb.min[axis])
                .then(a.cmp(&b))
        });
        let mut segment = 0usize;
        let mut end = f32::NEG_INFINITY;
        for &i in &order {
            if entries[i].aabb.min[axis] > end {
                segment += 1;
            }
            end = end.max(entries[i].aabb.max[axis]);
            labels[i][axis] = segment;
        }
    }
    let mut members: BTreeMap<[usize; 3], Vec<usize>> = BTreeMap::new();
    for (i, key) in labels.into_iter().enumerate() {
        members.entry(key).or_default().push(i);
    }
    let mut local = Vec::new();
    for indices in members.values() {
        if indices.len() == 1 {
            alone(&mut bodies[indices[0]], scratch);
            continue;
        }
        local.clear();
        local.extend(indices.iter().map(|&i| bodies[i]));
        solve_island(&mut local, solids, ground, dt, scratch);
        for (&i, &b) in indices.iter().zip(&local) {
            bodies[i] = b;
        }
    }

    // Only overlap recovery (e.g. objects spawned on top of each other) can
    // displace a body outside its kinetic envelope. Check for newly reached
    // neighbours in that case, without advancing simulation time again.
    if members.len() > 1
        && bodies.iter().zip(&entries).any(|(b, e)| {
            let end = b.envelope(Vec3::ZERO, 0.0);
            end.min.cmplt(e.aabb.min).any() || end.max.cmpgt(e.aabb.max).any()
        })
    {
        for _ in 0..4 {
            let overlap = candidates(bodies, 0.0, BAND).into_iter().any(|(a, b)| {
                bodies[a as usize]
                    .shape
                    .touch(bodies[b as usize].shape, 0.0)
                    .is_some_and(|h| h.push > BAND)
            });
            if !overlap {
                break;
            }
            solve_island(bodies, solids, ground, 0.0, scratch);
        }
    }
}

#[derive(Clone, Copy)]
struct Contact {
    a: usize,
    b: Option<usize>,
    fixed: Option<u64>,
    normal: Vec3,
    depth: f32,
}
impl Contact {
    fn new(a: usize, b: Option<usize>, fixed: Option<u64>, hit: Hit) -> Self {
        Self {
            a,
            b,
            fixed,
            normal: hit.normal,
            depth: hit.push,
        }
    }
}

fn solve_island(
    bodies: &mut [Mover],
    solids: &SolidSet,
    ground: f32,
    dt: f32,
    scratch: &mut Vec<u32>,
) {
    let mut remaining = dt;
    let mut contacts = Vec::new();
    for _ in 0..MAX_EVENTS {
        let mut next: Option<(f32, Contact)> = None;
        let mut consider = |time: f32, c: Contact| {
            if next.is_none_or(|(t, _)| time < t) {
                next = Some((time, c));
            }
        };
        for (i, b) in bodies.iter().enumerate() {
            if let Some(h) =
                solids.first_hit(b.shape, b.velocity * remaining, ground, true, scratch)
            {
                consider(h.at, Contact::new(i, None, None, h));
            }
        }
        for (a, b) in candidates(bodies, remaining, BAND) {
            let (i, j) = (a as usize, b as usize);
            let rel = (bodies[i].velocity - bodies[j].velocity) * remaining;
            if let Some(h) = bodies[i].shape.sweep(bodies[j].shape, rel) {
                consider(h.at, Contact::new(i, Some(j), None, h));
            }
        }
        let fraction = next.map_or(1.0, |(time, _)| time);
        let advance = remaining * fraction;
        for body in bodies.iter_mut() {
            body.shape.center += body.velocity * advance;
        }
        let Some((_, impact)) = next else {
            break;
        };
        remaining *= 1.0 - fraction;
        contacts.clear();
        for (i, b) in bodies.iter().enumerate() {
            solids.touches(b.shape, ground, BAND, scratch, |key, h| {
                contacts.push(Contact::new(i, None, key, h))
            });
        }
        for (a, b) in candidates(bodies, 0.0, BAND) {
            let (i, j) = (a as usize, b as usize);
            if let Some(h) = bodies[i].shape.touch(bodies[j].shape, BAND) {
                contacts.push(Contact::new(i, Some(j), None, h));
            }
        }
        // At large coordinates rounding can put the point just outside the contact band.
        if !contacts
            .iter()
            .any(|c| c.a == impact.a && c.b == impact.b && c.normal.dot(impact.normal) > 0.999)
        {
            contacts.push(impact);
        }
        contacts.sort_unstable_by_key(|c| (c.b.is_some(), c.a, c.b, c.fixed));
        solve_contacts(bodies, &contacts, solids, ground, scratch);
        if remaining <= 0.0 {
            break;
        }
        // At the budget limit the unchecked remainder stays unapplied for this island only.
    }
    for body in bodies {
        if body.on_fixed_ground {
            body.velocity *= 0.9_f32.powf(dt * 60.0);
        }
    }
}

#[derive(Clone, Default)]
struct Blocked {
    normals: Vec<Vec3>,
}
impl Blocked {
    fn blocks(&self, direction: Vec3) -> bool {
        self.normals.iter().any(|n| n.dot(direction) < -0.9999)
    }
    fn add(&mut self, normal: Vec3) -> bool {
        if self.normals.len() >= 8 || self.normals.iter().any(|n| n.dot(normal) > 0.9999) {
            false
        } else {
            self.normals.push(normal);
            true
        }
    }
}

fn solve_contacts(
    bodies: &mut [Mover],
    contacts: &[Contact],
    solids: &SolidSet,
    ground: f32,
    scratch: &mut Vec<u32>,
) {
    let mut blocked = vec![Blocked::default(); bodies.len()];
    let mut corrections = vec![Vec3::ZERO; bodies.len()];
    let mut inside_fixed = vec![false; bodies.len()];
    // Aligned support constraints propagate through a contacting pile, including
    // a heavy crate on light crates. This avoids mass-ratio-dependent sinking.
    for c in contacts.iter().filter(|c| c.b.is_none()) {
        inside_fixed[c.a] |= c.depth > SKIN;
        if bodies[c.a].velocity.dot(c.normal) <= 1e-5 {
            blocked[c.a].add(c.normal);
            bodies[c.a].on_fixed_ground |= c.normal.y > 0.7;
        }
    }
    for _ in 0..bodies.len().min(MAX_EVENTS) {
        let mut changed = false;
        for c in contacts {
            let Some(j) = c.b else { continue };
            if (bodies[c.a].velocity - bodies[j].velocity).dot(c.normal) > 1e-5 {
                continue;
            }
            if blocked[j].blocks(-c.normal) {
                changed |= blocked[c.a].add(c.normal);
            }
            if blocked[c.a].blocks(c.normal) {
                changed |= blocked[j].add(-c.normal);
            }
        }
        if !changed {
            break;
        }
    }
    for _ in 0..SOLVER_PASSES {
        let mut changed = false;
        for c in contacts {
            let (a, n) = (c.a, c.normal);
            let inv_a = bodies[a].inverse_mass;
            let inv_b = c.b.map_or(0.0, |j| bodies[j].inverse_mass);
            let wa = if c.b.is_some() && blocked[a].blocks(n) {
                0.0
            } else {
                inv_a
            };
            let wb = if c.b.is_some_and(|j| blocked[j].blocks(-n)) {
                0.0
            } else {
                inv_b
            };
            let sum = wa + wb;
            if sum <= 0.0 {
                continue;
            }
            let relative = bodies[a].velocity - c.b.map_or(Vec3::ZERO, |j| bodies[j].velocity);
            let inward = relative.dot(n);
            if inward < -1e-7 {
                let impulse = -inward / sum;
                bodies[a].velocity += n * (impulse * wa);
                if let Some(j) = c.b {
                    bodies[j].velocity -= n * (impulse * wb);
                    // Bounded tangential impulse between crates, never a global drag
                    // on an isolated pair in mid-air.
                    let tangent = relative - n * inward;
                    let len = tangent.length();
                    if len > 1e-6 {
                        let amount = (len / (inv_a + inv_b)).min(0.35 * impulse);
                        let friction = tangent * (amount / len);
                        bodies[a].velocity -= friction * inv_a;
                        bodies[j].velocity += friction * inv_b;
                    }
                }
                changed = true;
            }
            let corrected = corrections[a] - c.b.map_or(Vec3::ZERO, |j| corrections[j]);
            let depth = c.depth + SKIN - corrected.dot(n);
            if depth > 1e-7 {
                corrections[a] += n * (depth * (wa / sum));
                if let Some(j) = c.b {
                    corrections[j] -= n * (depth * (wb / sum));
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for ((b, mut delta), inside) in bodies.iter_mut().zip(corrections).zip(inside_fixed) {
        if delta.length_squared() > 0.0 {
            // A spawn overlap correction is still motion: do not teleport the
            // body through a thin wall that wasn't touching before correction.
            if inside {
                let mut zero = Vec3::ZERO;
                let escape = solids.move_body(b.shape, &mut zero, 1.0, ground, true, scratch);
                b.shape.center += escape;
                delta -= escape;
            }
            let safe = solids.move_body(b.shape, &mut delta, 1.0, ground, true, scratch);
            b.shape.center += safe;
        }
    }
}
