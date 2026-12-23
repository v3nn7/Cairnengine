//! Local operations on one closed 2 x 2 footprint. The same ordering is used in WGSL.

use super::{Cell, Grid, LodError};

pub(super) fn validate(cells: &[Cell]) -> Result<(), LodError> {
    for c in cells {
        if !c.bed.is_finite()
            || !(0.0..=f64::MAX / 8.0).contains(&c.depth)
            || !c.discharge.iter().all(|q| q.abs() <= f64::MAX / 8.0)
            || (c.depth == 0.0 && c.discharge != [0.0; 2])
            || (c.solid && c.depth != 0.0)
        {
            return Err(LodError::InvalidState);
        }
    }
    Ok(())
}

fn quad(parent: usize, width: usize) -> [usize; 4] {
    let stride = width / 2;
    let i = (parent / stride) * (2 * width) + (parent % stride) * 2;
    [i, i + 1, i + width, i + width + 1]
}

fn merge(cells: [Cell; 4]) -> Result<Cell, LodError> {
    if cells.iter().any(|c| c.solid != cells[0].solid) {
        return Err(LodError::MixedWall);
    }
    let mut total = 0.0;
    let mut discharge = [0.0; 2];
    let mut wet_bed = 0.0;
    let mut wet = 0;
    let mut floor = cells[0].bed;
    for c in cells {
        total += c.depth;
        discharge[0] += c.discharge[0];
        discharge[1] += c.discharge[1];
        floor = floor.min(c.bed);
        if c.depth > 0.0 {
            wet += 1;
            wet_bed += f64::from(c.bed);
        }
    }
    // A parent has four times the area. For a lake at rest the coarse surface
    // must remain level even if some of the four samples are above the shore.
    let depth = total * 0.25;
    if depth * 4.0 != total {
        return Err(LodError::InvalidState);
    }
    let bed = if wet == 0 {
        floor
    } else {
        (wet_bed / f64::from(wet) + (total / f64::from(wet) - depth)) as f32
    };
    if !bed.is_finite() {
        return Err(LodError::InvalidState);
    }
    Ok(Cell {
        bed,
        solid: cells[0].solid,
        depth,
        discharge: discharge.map(|q| q * 0.25),
    })
}

pub(super) fn restrict(fine: &Grid) -> Result<Grid, LodError> {
    if !fine.width.is_multiple_of(2) || !fine.rows.is_multiple_of(2) {
        return Err(LodError::UnalignedExtent);
    }
    let size = fine.size * 2.0;
    if !size.is_finite() {
        return Err(LodError::InvalidGrid);
    }
    let mut cells = Vec::with_capacity(fine.cells.len() / 4);
    for parent in 0..fine.cells.len() / 4 {
        cells.push(merge(quad(parent, fine.width).map(|i| fine.cells[i]))?);
    }
    Ok(Grid {
        width: fine.width / 2,
        rows: fine.rows / 2,
        size,
        cells,
    })
}

// A change in free surface raises each wet column by the same amount. Dry
// ground only participates above its sill. Solve sum(max(0, rise - sill_i))
// by visiting at most three sorted breakpoints, without a tolerance or a film cutoff.
fn split(parent: Cell, old: [Cell; 4]) -> Result<[Cell; 4], LodError> {
    let previous = merge(old)?;
    if parent == previous {
        return Ok(old);
    }
    let sill = old.map(|c| {
        if c.depth > 0.0 {
            -c.depth
        } else {
            (f64::from(c.bed) - f64::from(previous.bed) - previous.depth).max(0.0)
        }
    });
    let mut order = [0, 1, 2, 3];
    order.sort_by(|&a, &b| sill[a].total_cmp(&sill[b]));
    let total = parent.depth * 4.0;
    let mut rest = total;
    let mut wet = 1;
    while wet < 4 {
        let gap = sill[order[wet]] - sill[order[wet - 1]];
        let cost = gap * wet as f64;
        if rest <= cost {
            break;
        }
        rest -= cost;
        wet += 1;
    }
    let rise = rest / wet as f64;
    let top = sill[order[wet - 1]];
    let mut out = old;
    let mut depth_left = total;
    let mut q_left = parent.discharge.map(|q| q * 4.0);
    // Assign the shallow columns first. The deepest one receives the residual
    // volume and both residual fluxes, keeping roundoff local to this parent.
    for rank in (1..4).rev() {
        let i = order[rank];
        if parent.depth != previous.depth {
            let h = if rank < wet {
                (top - sill[i]) + rise
            } else {
                0.0
            };
            // Work backwards from the rounded remainder. The next shallower
            // share is at most half of depth_left, so the subtraction yielding
            // its stored depth is exact (Sterbenz's lemma).
            let remaining = (depth_left - h).max(0.0);
            out[i].depth = depth_left - remaining;
            depth_left = remaining;
        }
        let fraction = if total > 0.0 {
            out[i].depth / total
        } else {
            0.0
        };
        for (axis, left) in q_left.iter_mut().enumerate() {
            let q = (4.0 * parent.discharge[axis]) * fraction;
            out[i].discharge[axis] = q;
            *left -= q;
        }
    }
    if parent.depth != previous.depth {
        out[order[0]].depth = depth_left;
    }
    out[order[0]].discharge = q_left;
    validate(&out)?;
    Ok(out)
}

pub(super) fn prolong(coarse: &Grid, fine: &Grid) -> Result<Grid, LodError> {
    let mut cells = fine.cells.clone();
    for (p, &parent) in coarse.cells.iter().enumerate() {
        let indices = quad(p, fine.width);
        let reconstructed = split(parent, indices.map(|i| fine.cells[i]))?;
        for (i, c) in indices.into_iter().zip(reconstructed) {
            cells[i] = c;
        }
    }
    Ok(Grid {
        width: fine.width,
        rows: fine.rows,
        size: fine.size,
        cells,
    })
}
