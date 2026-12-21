//! Client-side prediction with a bounded input ring buffer and server reconciliation.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Returns `true` if sequence number `a` is strictly newer than `b` under wrapping `u32` arithmetic.
#[inline]
pub fn seq_gt(a: u32, b: u32) -> bool {
    a != b && a.wrapping_sub(b) < (1 << 31)
}

/// Returns `true` if sequence number `a` is older than or equal to `b` under wrapping `u32` arithmetic.
#[inline]
pub fn seq_le(a: u32, b: u32) -> bool {
    !seq_gt(a, b)
}

/// Convenience comparator for `Vec3` state reconciliation with a distance tolerance.
#[inline]
pub fn approx_eq_vec3(a: &Vec3, b: &Vec3, epsilon: f32) -> bool {
    a.distance(*b) <= epsilon
}

/// Single predicted input step stored inside [`ClientPrediction`]'s ring buffer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BufferedPrediction<S, I> {
    pub seq: u32,
    pub input: I,
    pub dt: f32,
    pub predicted_state: S,
}

/// Summary returned by [`ClientPrediction::reconcile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReconcileReport {
    /// Whether the authoritative server state differed from the client's prediction.
    pub mismatched: bool,
    /// Number of acknowledged inputs pruned from the buffer.
    pub acknowledged: usize,
    /// Number of pending unacknowledged inputs replayed after a mismatch.
    pub replayed: usize,
    /// `true` if `ack_seq` was not present in the buffer (stale, duplicate, or evicted).
    pub ack_missed: bool,
}

/// Maintains predicted client state alongside a bounded ring buffer of unacknowledged inputs.
///
/// On each local simulation tick, call [`ClientPrediction::predict`] to advance state and record
/// the input sequence number. When an authoritative server snapshot arrives, call
/// [`ClientPrediction::reconcile`]: if the snapshot diverges from the recorded prediction for that
/// sequence number, the client rewinds to the server state and replays all newer pending inputs.
#[derive(Debug, Clone)]
pub struct ClientPrediction<S, I> {
    capacity: usize,
    state: S,
    next_seq: u32,
    last_ack_seq: Option<u32>,
    buffer: VecDeque<BufferedPrediction<S, I>>,
}

impl<S: Clone, I: Clone> ClientPrediction<S, I> {
    /// Creates a new predictor with a bounded ring buffer capacity (clamped to at least 1).
    pub fn new(capacity: usize, initial_state: S) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            state: initial_state,
            next_seq: 1,
            last_ack_seq: None,
            buffer: VecDeque::with_capacity(capacity),
        }
    }

    /// Returns the current predicted state.
    pub fn state(&self) -> &S {
        &self.state
    }

    /// Returns a mutable reference to the current predicted state.
    pub fn state_mut(&mut self) -> &mut S {
        &mut self.state
    }

    /// Returns the ring buffer's maximum capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Returns the sequence number that will be assigned to the next predicted input.
    pub fn next_seq(&self) -> u32 {
        self.next_seq
    }

    /// Returns the most recent acknowledged sequence number, if any.
    pub fn last_ack_seq(&self) -> Option<u32> {
        self.last_ack_seq
    }

    /// Returns the number of unacknowledged inputs currently buffered.
    pub fn pending_len(&self) -> usize {
        self.buffer.len()
    }

    /// Iterates over pending unacknowledged inputs from oldest to newest.
    pub fn pending(&self) -> impl Iterator<Item = &BufferedPrediction<S, I>> {
        self.buffer.iter()
    }

    /// Clears all buffered inputs and resets the state to `state`.
    pub fn reset(&mut self, state: S) {
        self.state = state;
        self.last_ack_seq = None;
        self.buffer.clear();
    }

    /// Advances the local state using `simulate`, records the input in the ring buffer,
    /// and returns the assigned sequence number.
    pub fn predict<F>(&mut self, input: I, dt: f32, simulate: F) -> u32
    where
        F: FnOnce(&S, &I, f32) -> S,
    {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);

        let next_state = simulate(&self.state, &input, dt);
        self.state = next_state.clone();

        if self.buffer.len() == self.capacity {
            self.buffer.pop_front();
        }
        self.buffer.push_back(BufferedPrediction {
            seq,
            input,
            dt,
            predicted_state: next_state,
        });
        seq
    }

    /// Reconciles the local prediction against an authoritative server state at `ack_seq`.
    ///
    /// - Acknowledged inputs with `seq <= ack_seq` are discarded.
    /// - Stale or duplicate acknowledgements (`ack_seq <= last_ack_seq`) are ignored.
    /// - If `states_match` returns `false` (or `ack_seq` was evicted from the ring buffer),
    ///   state is rewound to `server_state` and every remaining pending input is replayed.
    pub fn reconcile<F, E>(
        &mut self,
        ack_seq: u32,
        server_state: S,
        mut simulate: F,
        mut states_match: E,
    ) -> ReconcileReport
    where
        F: FnMut(&S, &I, f32) -> S,
        E: FnMut(&S, &S) -> bool,
    {
        if let Some(last_ack) = self.last_ack_seq
            && seq_le(ack_seq, last_ack)
        {
            return ReconcileReport {
                mismatched: false,
                acknowledged: 0,
                replayed: 0,
                ack_missed: true,
            };
        }

        if let Some(idx) = self.buffer.iter().position(|entry| entry.seq == ack_seq) {
            let matched = states_match(&self.buffer[idx].predicted_state, &server_state);
            self.buffer.drain(0..=idx);
            let acknowledged = idx + 1;
            self.last_ack_seq = Some(ack_seq);

            if matched {
                return ReconcileReport {
                    mismatched: false,
                    acknowledged,
                    replayed: 0,
                    ack_missed: false,
                };
            }

            let replayed = self.replay_from(server_state, &mut simulate);
            ReconcileReport {
                mismatched: true,
                acknowledged,
                replayed,
                ack_missed: false,
            }
        } else {
            let mut acknowledged = 0usize;
            while let Some(front) = self.buffer.front() {
                if seq_le(front.seq, ack_seq) {
                    self.buffer.pop_front();
                    acknowledged += 1;
                } else {
                    break;
                }
            }
            self.last_ack_seq = Some(ack_seq);
            let replayed = self.replay_from(server_state, &mut simulate);
            ReconcileReport {
                mismatched: true,
                acknowledged,
                replayed,
                ack_missed: true,
            }
        }
    }

    fn replay_from<F>(&mut self, base_state: S, simulate: &mut F) -> usize
    where
        F: FnMut(&S, &I, f32) -> S,
    {
        let mut current = base_state;
        let mut replayed = 0usize;
        for entry in self.buffer.iter_mut() {
            current = simulate(&current, &entry.input, entry.dt);
            entry.predicted_state = current.clone();
            replayed += 1;
        }
        self.state = current;
        replayed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step_pos(pos: &Vec3, vel: &Vec3, dt: f32) -> Vec3 {
        *pos + *vel * dt
    }

    #[test]
    fn predict_advances_state_and_records_sequence_numbers() {
        let mut pred = ClientPrediction::new(8, Vec3::ZERO);
        let s1 = pred.predict(Vec3::new(1.0, 0.0, 0.0), 1.0, step_pos);
        let s2 = pred.predict(Vec3::new(0.0, 2.0, 0.0), 0.5, step_pos);

        assert_eq!(s1, 1);
        assert_eq!(s2, 2);
        assert_eq!(pred.pending_len(), 2);
        assert_eq!(*pred.state(), Vec3::new(1.0, 1.0, 0.0));
        assert_eq!(pred.next_seq(), 3);
    }

    #[test]
    fn ring_buffer_evicts_oldest_entries_when_full() {
        let mut pred = ClientPrediction::new(3, 0.0_f32);
        for _ in 0..5 {
            pred.predict(1.0_f32, 1.0, |s, i, dt| s + i * dt);
        }

        assert_eq!(pred.pending_len(), 3);
        let seqs: Vec<u32> = pred.pending().map(|p| p.seq).collect();
        assert_eq!(seqs, vec![3, 4, 5]);
        assert_eq!(*pred.state(), 5.0);
    }

    #[test]
    fn reconcile_matching_state_prunes_without_replay() {
        let mut pred = ClientPrediction::new(8, Vec3::ZERO);
        let s1 = pred.predict(Vec3::X, 1.0, step_pos);
        pred.predict(Vec3::X, 1.0, step_pos);
        pred.predict(Vec3::X, 1.0, step_pos);

        let report = pred.reconcile(s1, Vec3::new(1.0, 0.0, 0.0), step_pos, |a, b| {
            approx_eq_vec3(a, b, 1e-4)
        });

        assert_eq!(
            report,
            ReconcileReport {
                mismatched: false,
                acknowledged: 1,
                replayed: 0,
                ack_missed: false,
            }
        );
        assert_eq!(pred.pending_len(), 2);
        assert_eq!(pred.last_ack_seq(), Some(s1));
        assert_eq!(*pred.state(), Vec3::new(3.0, 0.0, 0.0));
    }

    #[test]
    fn reconcile_mismatch_rewinds_and_replays_pending_inputs() {
        let mut pred = ClientPrediction::new(8, Vec3::ZERO);
        let s1 = pred.predict(Vec3::X, 1.0, step_pos); // predicted (1, 0, 0)
        pred.predict(Vec3::X * 2.0, 1.0, step_pos); // predicted (3, 0, 0)
        pred.predict(Vec3::Y, 1.0, step_pos); // predicted (3, 1, 0)

        // Server says at seq 1 player was actually pushed to (10, 0, 0)
        let report = pred.reconcile(s1, Vec3::new(10.0, 0.0, 0.0), step_pos, |a, b| {
            approx_eq_vec3(a, b, 1e-4)
        });

        assert_eq!(
            report,
            ReconcileReport {
                mismatched: true,
                acknowledged: 1,
                replayed: 2,
                ack_missed: false,
            }
        );
        assert_eq!(pred.pending_len(), 2);
        // Replayed: (10,0,0) + (2,0,0) + (0,1,0) = (12, 1, 0)
        assert_eq!(*pred.state(), Vec3::new(12.0, 1.0, 0.0));

        // Stored predicted states in remaining buffer must also be updated
        let replayed_states: Vec<Vec3> = pred.pending().map(|p| p.predicted_state).collect();
        assert_eq!(
            replayed_states,
            vec![Vec3::new(12.0, 0.0, 0.0), Vec3::new(12.0, 1.0, 0.0)]
        );
    }

    #[test]
    fn reconcile_ignores_duplicate_and_stale_acks() {
        let mut pred = ClientPrediction::new(8, Vec3::ZERO);
        let s1 = pred.predict(Vec3::X, 1.0, step_pos);
        let s2 = pred.predict(Vec3::X, 1.0, step_pos);

        let r2 = pred.reconcile(s2, Vec3::new(2.0, 0.0, 0.0), step_pos, |a, b| {
            approx_eq_vec3(a, b, 1e-4)
        });
        assert!(!r2.mismatched);
        assert_eq!(r2.acknowledged, 2);

        // Stale ack s1 and duplicate ack s2 are ignored
        let r_stale = pred.reconcile(s1, Vec3::new(99.0, 0.0, 0.0), step_pos, |a, b| {
            approx_eq_vec3(a, b, 1e-4)
        });
        assert_eq!(
            r_stale,
            ReconcileReport {
                mismatched: false,
                acknowledged: 0,
                replayed: 0,
                ack_missed: true,
            }
        );
        assert_eq!(*pred.state(), Vec3::new(2.0, 0.0, 0.0));
    }

    #[test]
    fn reconcile_missing_ack_evicts_older_and_replays_remaining() {
        let mut pred = ClientPrediction::new(2, 0.0_f32);
        let s1 = pred.predict(1.0_f32, 1.0, |s, i, dt| s + i * dt); // evicted later
        let _s2 = pred.predict(1.0_f32, 1.0, |s, i, dt| s + i * dt);
        let _s3 = pred.predict(1.0_f32, 1.0, |s, i, dt| s + i * dt);

        // s1 was evicted from the capacity-2 buffer; reconciling s1 snaps and replays s2 & s3
        let report = pred.reconcile(
            s1,
            5.0_f32,
            |s, i, dt| s + i * dt,
            |a, b| (a - b).abs() < 1e-4,
        );

        assert!(report.mismatched);
        assert!(report.ack_missed);
        assert_eq!(report.acknowledged, 0);
        assert_eq!(report.replayed, 2);
        assert_eq!(*pred.state(), 7.0);
    }

    #[test]
    fn wrapping_seq_comparison_handles_u32_boundary() {
        assert!(seq_gt(0, u32::MAX));
        assert!(seq_gt(5, u32::MAX - 2));
        assert!(seq_le(u32::MAX, 0));
        assert!(!seq_gt(42, 42));
        assert!(seq_le(42, 42));
    }
}
