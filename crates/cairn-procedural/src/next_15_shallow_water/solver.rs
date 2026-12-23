//! First-order 2D Saint-Venant equations with hydrostatic reconstruction.

use super::{Advance, Cell, FILM, ShallowWater, WaterError};

const G: f64 = 9.81;

// At any one face, outgoing Rusanov mass flux <= h * max_signal.
// Four faces at this Courant number leave a positive margin even on a dry front.
const CFL: f64 = 0.24;

impl ShallowWater {
    /// Recompute after every substep or edit. A dry domain has no CFL limit.
    #[must_use]
    pub fn stable_dt(&self) -> f64 {
        let mut max_signal = 0.0_f64;
        for c in &self.cells {
            if c.depth > 0.0 {
                let [u, v] = c.velocity();
                max_signal = max_signal.max(u.abs().max(v.abs()) + (G * c.depth).sqrt());
            }
        }
        CFL * self.size / max_signal
    }

    /// Advance at most `budget` substeps, with no per-step allocation.
    pub fn advance(&mut self, seconds: f64, budget: u32) -> Result<Advance, WaterError> {
        if !seconds.is_finite() || seconds < 0.0 {
            return Err(WaterError::InvalidValue);
        }
        let mut remaining_seconds = seconds;
        let mut substeps = 0;
        while remaining_seconds > 0.0 && substeps < budget {
            let limit = self.stable_dt();
            if limit.is_infinite() {
                remaining_seconds = 0.0;
                break;
            }
            let dt = remaining_seconds.min(limit);
            self.substep(dt / self.size);
            remaining_seconds -= dt;
            substeps += 1;
        }
        Ok(Advance {
            substeps,
            remaining_seconds,
        })
    }

    fn substep(&mut self, ratio: f64) {
        self.next.copy_from_slice(&self.cells);
        for (i, &c) in self.cells.iter().enumerate() {
            if c.solid {
                continue;
            }
            let x = i % self.width;
            let z = i / self.width;
            for (axis, pos, end, stride) in [(0, x, self.width, 1), (1, z, self.rows, self.width)] {
                if pos == 0 || self.cells[i - stride].solid {
                    wall(c, &mut self.next[i], axis, -1.0, ratio);
                }
                let j = i + stride;
                if pos + 1 == end || self.cells[j].solid {
                    wall(c, &mut self.next[i], axis, 1.0, ratio);
                } else {
                    // Each interior face has exactly one owner, the cell on its low side.
                    let (left, right) = self.next.split_at_mut(j);
                    exchange(c, self.cells[j], &mut left[i], &mut right[0], axis, ratio);
                }
            }
        }
        for c in &mut self.next {
            debug_assert!(c.depth >= 0.0 && c.depth.is_finite());
            if c.depth <= FILM {
                c.discharge = [0.0; 2];
            }
        }
        std::mem::swap(&mut self.next, &mut self.cells);
    }
}

// Reflect the normal velocity in a ghost cell. The mass and tangential
// momentum fluxes vanish. Remove the same local static pressure as in exchange.
fn wall(c: Cell, dst: &mut Cell, axis: usize, sign: f64, ratio: f64) {
    let u = c.velocity()[axis];
    let speed = u.abs() + (G * c.depth).sqrt();
    dst.discharge[axis] -= ratio * c.discharge[axis] * (sign * u + speed);
}

fn exchange(a: Cell, b: Cell, left: &mut Cell, right: &mut Cell, n: usize, ratio: f64) {
    // Reconstruct over the higher bed. Using bed differences avoids subtracting
    // two large absolute surface heights when the water is very shallow.
    let step = f64::from(b.bed) - f64::from(a.bed);
    let ha = (a.depth - step.max(0.0)).max(0.0);
    let hb = (b.depth - (-step).max(0.0)).max(0.0);
    if ha == 0.0 && hb == 0.0 {
        // A high dry bank blocks normal motion just like a wall until overtopped.
        if a.depth > 0.0 {
            wall(a, left, n, 1.0, ratio);
        } else if b.depth > 0.0 {
            wall(b, right, n, -1.0, ratio);
        }
        return;
    }

    let ua = a.velocity();
    let ub = b.velocity();
    let speed = (ua[n].abs() + (G * ha).sqrt()).max(ub[n].abs() + (G * hb).sqrt());
    // Rusanov flux, split into nonnegative contributions from the two donors.
    let from_a = 0.5 * ratio * ha * (speed + ua[n]);
    let from_b = 0.5 * ratio * hb * (speed - ub[n]);
    let transfer = from_a - from_b;
    left.depth -= transfer;
    right.depth += transfer;

    for k in 0..2 {
        let advected = from_a * ua[k] - from_b * ub[k];
        left.discharge[k] -= advected;
        right.discharge[k] += advected;
    }

    // Hydrostatic source correction on each side, minus the local g*h²/2
    // which cancels across opposite faces. Equal reconstructed depths give
    // exactly zero impulse, including shorelines beside a dry high step.
    let impulse = 0.25 * ratio * G * (ha - hb) * (ha + hb);
    left.discharge[n] += impulse;
    right.discharge[n] += impulse;
}
