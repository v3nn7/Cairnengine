//! Sparse broad phase. A view indexes enter cells. Previously sent objects
//! remain reachable through the reverse index until an exit is committed.

use super::GridError;

pub(super) type Cell = [i32; 3];

// Bound both registration work and observer index memory, even for corrupt input.
const MAX_CELLS: u64 = 4096;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub center: [f32; 3],
    pub enter: f32,
    pub exit: f32,
    pub bounds: Bounds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bounds {
    pub first: Cell,
    last: Cell,
}

pub(super) fn cell(point: [f32; 3], size: f32) -> Result<Cell, GridError> {
    locate(point.map(f64::from), size)
}

fn locate(point: [f64; 3], size: f32) -> Result<Cell, GridError> {
    let coords = point.map(|v| (v / f64::from(size)).floor());
    if coords
        .iter()
        .any(|&v| !(i32::MIN as f64..=i32::MAX as f64).contains(&v))
    {
        return Err(GridError::InvalidPosition);
    }
    Ok(coords.map(|v| v as i32))
}

impl View {
    pub fn new(center: [f32; 3], enter: f32, exit: f32, size: f32) -> Result<Self, GridError> {
        if !(enter >= 0.0 && exit >= enter && (exit * exit).is_finite()) {
            return Err(GridError::InvalidRadius);
        }
        // A rounded f32 squared distance can include a point just beyond
        // the mathematical boundary. Only widen the broad phase.
        let extent = f64::from(enter) * (1.0 + 4.0 * f64::from(f32::EPSILON)) + 1e-22;
        let first = locate(center.map(|v| f64::from(v) - extent), size)?;
        let last = locate(center.map(|v| f64::from(v) + extent), size)?;
        let mut count = 1;
        for axis in 0..3 {
            let width = i64::from(last[axis]) - i64::from(first[axis]) + 1;
            count *= width as u64; // Previous count <= MAX_CELLS, width <= 2^32.
            if count > MAX_CELLS {
                return Err(GridError::ViewTooLarge);
            }
        }
        Ok(Self {
            center,
            enter,
            exit,
            bounds: Bounds { first, last },
        })
    }
}

impl Bounds {
    pub fn next(self, mut at: Cell) -> Option<Cell> {
        for axis in (0..3).rev() {
            if at[axis] < self.last[axis] {
                at[axis] += 1;
                return Some(at);
            }
            at[axis] = self.first[axis];
        }
        None
    }

    pub fn cells(self) -> impl Iterator<Item = Cell> {
        std::iter::successors(Some(self.first), move |&at| self.next(at))
    }
}

/// Storage layout shared with classify.wgsl. The fourth lanes hold the explicit
/// subscription (0 or 1) and the selected enter/exit radius, respectively.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub position_pin: [f32; 4],
    pub center_radius: [f32; 4],
}

impl Candidate {
    pub(super) fn new(at: [f32; 3], view: View, pinned: bool, known: bool) -> Self {
        let [x, y, z] = at;
        let [cx, cy, cz] = view.center;
        Self {
            position_pin: [x, y, z, if pinned { 1.0 } else { 0.0 }],
            center_radius: [cx, cy, cz, if known { view.exit } else { view.enter }],
        }
    }
}
