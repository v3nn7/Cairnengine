//! CPU bookkeeping for the two history targets and the instance velocity stream.
//! Matrices use the same column-major layout as InstanceRaw::model.
use std::collections::HashMap;

pub(crate) type Matrix = [[f32; 4]; 4];
const ABSENT: Matrix = [[0.0; 4]; 4];

#[derive(Default)]
pub(crate) struct History {
    pub(crate) previous_view: Option<Matrix>,
    pub(crate) read: usize,
    last: HashMap<u64, Matrix>,
    next: HashMap<u64, Matrix>,
    stream: Vec<Matrix>,
}

impl History {
    pub(crate) fn reset(&mut self) {
        self.previous_view = None;
        self.read = 0;
        self.last.clear();
    }

    /// Commit only frames that will be submitted. Read exclusively from last,
    /// because imported mesh parts repeat the same ID within one draw list.
    pub(crate) fn advance(
        &mut self,
        view: Matrix,
        instances: impl Iterator<Item = (u64, Matrix)>,
    ) -> Option<&[Matrix]> {
        let mut needs_motion_pass = false;
        self.next.clear();
        self.stream.clear();
        for (id, model) in instances {
            let previous = self.last.get(&id).copied().unwrap_or(ABSENT);
            needs_motion_pass |= previous != model;
            self.stream.push(previous);
            if model.iter().flatten().all(|v| v.is_finite()) {
                self.next.insert(id, model);
            }
        }
        // A disappearing batch also disqualifies stationary edge coverage.
        needs_motion_pass |= self.next.len() != self.last.len();
        std::mem::swap(&mut self.last, &mut self.next);
        let valid = self.previous_view.replace(view).is_some();
        self.read ^= 1;
        // Static rigid geometry is covered by depth-based camera reprojection.
        (valid && needs_motion_pass).then_some(&self.stream)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn translated(x: f32) -> Matrix {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, 0.0, 0.0, 1.0],
        ]
    }

    #[test]
    fn stable_ids_survive_reordering_and_repeated_parts() {
        let mut h = History::default();
        let (a, b, c) = (translated(1.0), translated(2.0), translated(3.0));
        assert!(h.advance(a, [(7, a), (9, b)].into_iter()).is_none());
        assert_eq!(h.read, 1);
        let stream = h.advance(b, [(9, c), (7, b), (9, c), (22, a)].into_iter());
        assert_eq!(stream.unwrap(), &[b, a, b, ABSENT]);
        assert_eq!(h.read, 0);
        assert_eq!(h.previous_view, Some(b));
        assert!(
            h.advance(c, [(7, b), (9, c), (22, a)].into_iter())
                .is_none()
        );
        assert_eq!(h.read, 1);
        assert!(h.advance(c, [(7, b), (9, c)].into_iter()).is_some());
    }

    #[test]
    fn cuts_and_visibility_gaps_cannot_reuse_old_transforms() {
        let mut h = History::default();
        let m = translated(1.0);
        h.advance(m, [(2, m)].into_iter());
        h.advance(m, std::iter::empty());
        assert_eq!(h.advance(m, [(2, m)].into_iter()).unwrap(), &[ABSENT]);
        h.reset();
        assert_eq!(h.read, 0);
        assert!(h.previous_view.is_none());
        assert!(h.advance(m, [(2, translated(2.0))].into_iter()).is_none());
        assert_eq!(
            h.advance(m, [(2, m)].into_iter()).unwrap(),
            &[translated(2.0)]
        );
    }

    #[test]
    fn invalid_model_never_becomes_a_previous_transform() {
        let mut h = History::default();
        let m = translated(0.0);
        h.advance(m, [(5, translated(f32::NAN))].into_iter());
        assert_eq!(h.advance(m, [(5, m)].into_iter()).unwrap(), &[ABSENT]);
    }
}
