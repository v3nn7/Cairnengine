//! Exact static directional shadow atlas reuse. No virtual page addressing.
//! A recorded command buffer is not evidence that its depth writes executed;
//! the caller explicitly acknowledges the submitted ticket before reuse.
use std::{
    ops::Range,
    sync::atomic::{AtomicU64, Ordering},
};

/// Opaque acknowledgement for one renderer and one recorded sun pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SunShadowSubmission {
    renderer: u64,
    sequence: u64,
}
static NEXT_RENDERER: AtomicU64 = AtomicU64::new(1);

/// Buffer identity is deliberately exact (real renderer uses cloned immutable
/// wgpu handles), rather than a probabilistic hash of object IDs or transforms.
#[derive(PartialEq, Eq)]
pub(crate) struct DrawStamp<H> {
    pub vertex: H,
    pub index: H,
    pub index_width: u8,
    pub range: Range<u32>,
    pub start: u32,
    pub count: u32,
}
#[derive(PartialEq, Eq)]
pub(crate) struct AtlasStamp<H> {
    pub cascades: Vec<[u32; 16]>,
    pub tiles: Vec<[u32; 3]>,
    pub camera_view: [u32; 16],
    pub camera_projection: [u32; 16],
    pub sun: [u32; 3],
    pub asset_epoch: u64,
    pub instance_models: Vec<[u32; 16]>,
    pub draws: Vec<DrawStamp<H>>,
}

pub(crate) struct Cache<T> {
    renderer: u64,
    sequence: u64,
    confirmed: Option<T>,
    pending: Option<(SunShadowSubmission, T)>,
    reused: bool,
}
impl<T> Default for Cache<T> {
    fn default() -> Self {
        Self {
            renderer: NEXT_RENDERER.fetch_add(1, Ordering::Relaxed),
            sequence: 0,
            confirmed: None,
            pending: None,
            reused: false,
        }
    }
}
impl<T: Eq> Cache<T> {
    pub fn invalidate(&mut self) {
        self.pending = None;
        self.confirmed = None;
        self.reused = false;
    }
    /// True only when the exact stamp was acknowledged after an actual submit.
    pub fn plan(&mut self, stamp: T) -> bool {
        if self.pending.take().is_some() {
            // The previous recording was not acknowledged: its commands may
            // have been abandoned. Do not retain a stale confirmed stamp.
            self.confirmed = None;
        }
        self.reused = self.confirmed.as_ref() == Some(&stamp);
        if !self.reused {
            self.confirmed = None;
            self.sequence = self.sequence.wrapping_add(1);
            let ticket = SunShadowSubmission {
                renderer: self.renderer,
                sequence: self.sequence,
            };
            self.pending = Some((ticket, stamp));
        }
        self.reused
    }
    pub fn ticket(&self) -> Option<SunShadowSubmission> {
        self.pending.as_ref().map(|(ticket, _)| *ticket)
    }
    /// Call immediately after the matching encoder's queue submission. A
    /// missing/mismatched acknowledgement fails open instead of reusing depth.
    /// Recorded views on a single renderer must still be submitted in order.
    pub fn confirm(&mut self, ticket: Option<SunShadowSubmission>) {
        if self.pending.is_none() && ticket.is_none() {
            return;
        }
        match (self.pending.take(), ticket) {
            (Some((expected, stamp)), Some(actual)) if expected == actual => {
                self.confirmed = Some(stamp)
            }
            _ => self.invalidate(),
        }
    }
    pub fn reused(&self) -> bool {
        self.reused
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stamp() -> AtlasStamp<u64> {
        AtlasStamp {
            cascades: vec![[1; 16]; 4],
            tiles: vec![[0, 0, 1024]; 4],
            camera_view: [2; 16],
            camera_projection: [3; 16],
            sun: [4; 3],
            asset_epoch: 5,
            instance_models: vec![[6; 16]],
            draws: vec![DrawStamp {
                vertex: 7,
                index: 8,
                index_width: 32,
                range: 0..9,
                start: 0,
                count: 1,
            }],
        }
    }

    #[test]
    fn only_a_matching_submission_unlocks_stationary_reuse() {
        let mut c = Cache::default();
        assert!(!c.plan(stamp()));
        let abandoned = c.ticket().unwrap();
        assert!(!c.plan(stamp()));
        let next = c.ticket().unwrap();
        assert_ne!(abandoned, next);
        c.confirm(Some(abandoned)); // cannot claim old commands executed
        assert!(!c.plan(stamp()));
        c.confirm(c.ticket());
        assert!(c.plan(stamp()));
        assert!(c.reused());
        assert!(c.ticket().is_none());
        c.confirm(None);
        assert!(c.plan(stamp()));
    }
    #[test]
    fn every_depth_input_invalidates_and_fallback_clears_ack() {
        let mut c = Cache::default();
        let mut verify = |change: fn(&mut AtlasStamp<u64>)| {
            assert!(!c.plan(stamp()));
            c.confirm(c.ticket());
            assert!(c.plan(stamp()));
            let mut changed = stamp();
            change(&mut changed);
            assert!(!c.plan(changed));
            c.confirm(c.ticket());
        };
        verify(|s| s.instance_models[0][12] = 99);
        verify(|s| s.camera_view[12] = 99);
        verify(|s| s.camera_projection[0] = 99);
        verify(|s| s.sun[0] = 99);
        verify(|s| s.cascades[1][12] = 99);
        verify(|s| s.tiles[1][0] = 99);
        verify(|s| s.draws[0].vertex = 99);
        verify(|s| s.draws[0].index = 99);
        verify(|s| s.draws[0].range = 0..6);
        verify(|s| s.asset_epoch = 99);
        verify(|s| s.draws.clear());
        assert!(!c.plan(stamp()));
        c.confirm(c.ticket());
        assert!(c.plan(stamp()));
        c.invalidate(); // fallback, dynamic/deforming caster, or reload
        assert!(!c.plan(stamp()));
    }
    #[test]
    fn another_renderer_ticket_can_never_commit_this_atlas() {
        let mut a = Cache::default();
        let mut b = Cache::default();
        assert!(!a.plan(stamp()));
        assert!(!b.plan(stamp()));
        a.confirm(b.ticket());
        assert!(!a.plan(stamp()));
        a.confirm(a.ticket());
        assert!(a.plan(stamp()));
    }
}
