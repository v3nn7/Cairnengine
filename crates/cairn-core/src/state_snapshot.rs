//! Deterministic simulation state snapshots with FNV-1a checksums and mismatch diffs.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Standard 64-bit FNV-1a offset basis.
pub const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// Standard 64-bit FNV-1a prime.
pub const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Feeds `bytes` into an existing 64-bit FNV-1a hash state.
#[inline]
pub fn fnv1a_64_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    hash
}

/// Computes the 64-bit FNV-1a hash of `bytes`.
#[inline]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_64_update(FNV1A_64_OFFSET_BASIS, bytes)
}

/// Computes the deterministic FNV-1a checksum binding `frame` (little-endian) and `payload`.
#[inline]
pub fn snapshot_checksum(frame: u64, payload: &[u8]) -> u64 {
    let h = fnv1a_64_update(FNV1A_64_OFFSET_BASIS, &frame.to_le_bytes());
    fnv1a_64_update(h, payload)
}

/// Immutable snapshot of simulation state at a specific frame index.
///
/// The stored `checksum` is an FNV-1a 64-bit digest over `frame.to_le_bytes()` followed
/// by `payload`, making it deterministic across platforms and endianness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub frame: u64,
    pub payload: Vec<u8>,
    pub checksum: u64,
}

impl StateSnapshot {
    /// Creates a new snapshot and computes its FNV-1a checksum.
    pub fn new(frame: u64, payload: Vec<u8>) -> Self {
        let checksum = snapshot_checksum(frame, &payload);
        Self {
            frame,
            payload,
            checksum,
        }
    }

    /// Creates a new snapshot by copying `payload`.
    pub fn from_bytes(frame: u64, payload: &[u8]) -> Self {
        Self::new(frame, payload.to_vec())
    }

    /// Serializes `value` to JSON bytes and wraps it in a checksummed snapshot.
    pub fn from_json<T: Serialize>(frame: u64, value: &T) -> serde_json::Result<Self> {
        let payload = serde_json::to_vec(value)?;
        Ok(Self::new(frame, payload))
    }

    /// Deserializes the snapshot's payload from JSON bytes.
    pub fn decode_json<T: for<'de> Deserialize<'de>>(&self) -> serde_json::Result<T> {
        serde_json::from_slice(&self.payload)
    }

    /// Constructs a snapshot from raw parts without recomputing `checksum`.
    ///
    /// Useful when loading untrusted/wire snapshots and validating them with [`Self::verify`].
    pub fn from_parts(frame: u64, payload: Vec<u8>, checksum: u64) -> Self {
        Self {
            frame,
            payload,
            checksum,
        }
    }

    /// Recomputes the FNV-1a checksum from the current `frame` and `payload`.
    #[inline]
    pub fn computed_checksum(&self) -> u64 {
        snapshot_checksum(self.frame, &self.payload)
    }

    /// Returns `true` if the stored checksum matches the recomputed checksum.
    #[inline]
    pub fn verify(&self) -> bool {
        self.checksum == self.computed_checksum()
    }

    /// Computes the FNV-1a hash of the payload bytes alone (excluding the frame index).
    #[inline]
    pub fn payload_hash(&self) -> u64 {
        fnv1a_64(&self.payload)
    }

    /// Returns the length of the serialized payload in bytes.
    #[inline]
    pub fn len(&self) -> usize {
        self.payload.len()
    }

    /// Returns `true` if the serialized payload is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.payload.is_empty()
    }

    /// Formats the stored checksum as a 16-character lowercase hexadecimal string.
    pub fn checksum_hex(&self) -> String {
        format!("{:016x}", self.checksum)
    }

    /// Returns `true` if `self` and `other` have identical frame, checksum, and payload bytes.
    pub fn matches(&self, other: &Self) -> bool {
        self.frame == other.frame
            && self.checksum == other.checksum
            && self.payload == other.payload
    }

    /// Compares `self` (expected) against `other` (actual) and returns a diff on mismatch.
    pub fn diff(&self, other: &Self) -> Option<SnapshotDiff> {
        diff_snapshots(self, other)
    }
}

/// First byte-level divergence between two snapshot payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteMismatch {
    pub offset: usize,
    pub expected: Option<u8>,
    pub actual: Option<u8>,
}

/// Diagnostic description of a mismatch between two [`StateSnapshot`] values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotDiff {
    pub frame_expected: u64,
    pub frame_actual: u64,
    pub checksum_expected: u64,
    pub checksum_actual: u64,
    pub len_expected: usize,
    pub len_actual: usize,
    pub first_mismatch: Option<ByteMismatch>,
    pub differing_bytes: usize,
    pub expected_valid: bool,
    pub actual_valid: bool,
}

impl SnapshotDiff {
    /// Returns `true` if the frame indices differ.
    #[inline]
    pub fn frame_mismatch(&self) -> bool {
        self.frame_expected != self.frame_actual
    }

    /// Returns `true` if the stored checksums differ.
    #[inline]
    pub fn checksum_mismatch(&self) -> bool {
        self.checksum_expected != self.checksum_actual
    }

    /// Returns `true` if the payload lengths differ.
    #[inline]
    pub fn length_mismatch(&self) -> bool {
        self.len_expected != self.len_actual
    }

    /// Formats a concise human-readable summary of the mismatch.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.frame_mismatch() {
            parts.push(format!(
                "frame {} != {}",
                self.frame_expected, self.frame_actual
            ));
        } else {
            parts.push(format!("frame {}", self.frame_expected));
        }
        if self.checksum_mismatch() {
            parts.push(format!(
                "checksum {:016x} != {:016x}",
                self.checksum_expected, self.checksum_actual
            ));
        }
        if self.length_mismatch() {
            parts.push(format!("len {} != {}", self.len_expected, self.len_actual));
        }
        if let Some(m) = self.first_mismatch {
            let exp = m
                .expected
                .map(|b| format!("{b:#04x}"))
                .unwrap_or_else(|| "EOF".to_string());
            let act = m
                .actual
                .map(|b| format!("{b:#04x}"))
                .unwrap_or_else(|| "EOF".to_string());
            parts.push(format!(
                "first diff at byte {} ({exp} != {act}), {} differing byte(s)",
                m.offset, self.differing_bytes
            ));
        }
        if !self.expected_valid {
            parts.push("expected checksum invalid".to_string());
        }
        if !self.actual_valid {
            parts.push("actual checksum invalid".to_string());
        }
        format!("StateSnapshot mismatch: {}", parts.join("; "))
    }
}

impl fmt::Display for SnapshotDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.summary())
    }
}

/// Compares `expected` against `actual` and returns `Some(SnapshotDiff)` on any mismatch.
///
/// A mismatch is reported if the frame indices differ, the stored checksums differ, the
/// payload bytes differ, or either snapshot fails its own checksum verification.
pub fn diff_snapshots(expected: &StateSnapshot, actual: &StateSnapshot) -> Option<SnapshotDiff> {
    let expected_valid = expected.verify();
    let actual_valid = actual.verify();

    if expected.matches(actual) && expected_valid && actual_valid {
        return None;
    }

    let min_len = expected.payload.len().min(actual.payload.len());
    let mut first_mismatch = None;
    let mut differing_bytes = expected.payload.len().abs_diff(actual.payload.len());

    for i in 0..min_len {
        let a = expected.payload[i];
        let b = actual.payload[i];
        if a != b {
            if first_mismatch.is_none() {
                first_mismatch = Some(ByteMismatch {
                    offset: i,
                    expected: Some(a),
                    actual: Some(b),
                });
            }
            differing_bytes += 1;
        }
    }

    if first_mismatch.is_none() && expected.payload.len() != actual.payload.len() {
        first_mismatch = Some(ByteMismatch {
            offset: min_len,
            expected: expected.payload.get(min_len).copied(),
            actual: actual.payload.get(min_len).copied(),
        });
    }

    Some(SnapshotDiff {
        frame_expected: expected.frame,
        frame_actual: actual.frame,
        checksum_expected: expected.checksum,
        checksum_actual: actual.checksum,
        len_expected: expected.payload.len(),
        len_actual: actual.payload.len(),
        first_mismatch,
        differing_bytes,
        expected_valid,
        actual_valid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct SimState {
        tick: u32,
        entities: Vec<(u64, i32, i32)>,
    }

    #[test]
    fn fnv1a_known_test_vectors() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn fnv1a_update_is_chunk_invariant() {
        let full = fnv1a_64(b"cairn-deterministic-sim");
        let chunked = fnv1a_64_update(
            fnv1a_64_update(FNV1A_64_OFFSET_BASIS, b"cairn-"),
            b"deterministic-sim",
        );
        assert_eq!(full, chunked);
    }

    #[test]
    fn snapshot_checksum_binds_frame_and_payload() {
        let a = StateSnapshot::from_bytes(1, b"state");
        let b = StateSnapshot::from_bytes(2, b"state");
        let c = StateSnapshot::from_bytes(1, b"statf");

        assert!(a.verify());
        assert!(b.verify());
        assert!(c.verify());
        assert_ne!(a.checksum, b.checksum);
        assert_ne!(a.checksum, c.checksum);
        assert_eq!(a.payload_hash(), b.payload_hash());
        assert_eq!(a.checksum_hex().len(), 16);
    }

    #[test]
    fn json_round_trip_is_deterministic() {
        let state = SimState {
            tick: 42,
            entities: vec![(1, 10, -4), (2, 0, 9)],
        };
        let s1 = StateSnapshot::from_json(42, &state).unwrap();
        let s2 = StateSnapshot::from_json(42, &state).unwrap();
        assert_eq!(s1, s2);
        assert!(s1.diff(&s2).is_none());
        assert_eq!(s1.decode_json::<SimState>().unwrap(), state);
    }

    #[test]
    fn diff_reports_payload_mismatch() {
        let expected = StateSnapshot::from_bytes(10, b"abcdef");
        let actual = StateSnapshot::from_bytes(10, b"abXdeY");
        let diff = diff_snapshots(&expected, &actual).expect("expected mismatch");

        assert!(!diff.frame_mismatch());
        assert!(diff.checksum_mismatch());
        assert!(!diff.length_mismatch());
        assert_eq!(diff.differing_bytes, 2);
        assert_eq!(
            diff.first_mismatch,
            Some(ByteMismatch {
                offset: 2,
                expected: Some(b'c'),
                actual: Some(b'X'),
            })
        );
        let msg = diff.to_string();
        assert!(msg.contains("frame 10"));
        assert!(msg.contains("first diff at byte 2"));
        assert!(msg.contains("2 differing byte(s)"));
    }

    #[test]
    fn diff_reports_length_mismatch() {
        let expected = StateSnapshot::from_bytes(5, b"hello");
        let actual = StateSnapshot::from_bytes(5, b"hello!");
        let diff = expected.diff(&actual).expect("expected length mismatch");

        assert!(diff.length_mismatch());
        assert_eq!(diff.differing_bytes, 1);
        assert_eq!(
            diff.first_mismatch,
            Some(ByteMismatch {
                offset: 5,
                expected: None,
                actual: Some(b'!'),
            })
        );
    }

    #[test]
    fn diff_detects_corrupted_checksum() {
        let expected = StateSnapshot::from_bytes(7, b"same");
        let corrupted = StateSnapshot::from_parts(7, b"same".to_vec(), expected.checksum ^ 1);
        assert!(!corrupted.verify());

        let diff = expected
            .diff(&corrupted)
            .expect("expected checksum mismatch");
        assert!(diff.expected_valid);
        assert!(!diff.actual_valid);
        assert!(diff.checksum_mismatch());
        assert_eq!(diff.first_mismatch, None);
        assert!(diff.summary().contains("actual checksum invalid"));
    }

    #[test]
    fn diff_detects_frame_mismatch_with_identical_payload() {
        let a = StateSnapshot::from_bytes(100, b"payload");
        let b = StateSnapshot::from_bytes(101, b"payload");
        let diff = a.diff(&b).expect("expected frame mismatch");
        assert!(diff.frame_mismatch());
        assert!(diff.checksum_mismatch());
        assert_eq!(diff.differing_bytes, 0);
        assert_eq!(diff.first_mismatch, None);
    }
}
