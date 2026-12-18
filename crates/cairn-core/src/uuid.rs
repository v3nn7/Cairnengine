//! Zero-dependency 128-bit UUID v4-formatted identifier for assets and entities.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static UUID_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Uuid([u8; 16]);

impl Uuid {
    pub const NIL: Self = Self([0; 16]);

    pub fn new_v4() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let seq = UUID_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut a = nanos ^ 0x9E37_79B9_7F4A_7C15_u64.wrapping_mul(seq);
        let mut b = (std::process::id() as u64)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9)
            .wrapping_add(seq.rotate_left(17));
        // SplitMix64 mixing
        a = (a ^ (a >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        a = (a ^ (a >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        a ^= a >> 31;
        b = (b ^ (b >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        b = (b ^ (b >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        b ^= b >> 31;

        let mut bytes = [0u8; 16];
        bytes[0..8].copy_from_slice(&a.to_be_bytes());
        bytes[8..16].copy_from_slice(&b.to_be_bytes());
        // RFC 4122 version 4 & variant 10
        bytes[6] = (bytes[6] & 0x0F) | 0x40;
        bytes[8] = (bytes[8] & 0x3F) | 0x80;
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0],
            b[1],
            b[2],
            b[3],
            b[4],
            b[5],
            b[6],
            b[7],
            b[8],
            b[9],
            b[10],
            b[11],
            b[12],
            b[13],
            b[14],
            b[15]
        )
    }
}

impl FromStr for Uuid {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 {
            return Err(format!("Expected 32 hex chars in UUID, got {}", hex.len()));
        }
        let mut bytes = [0u8; 16];
        for (i, slot) in bytes.iter_mut().enumerate() {
            let chunk = &hex[i * 2..i * 2 + 2];
            *slot = u8::from_str_radix(chunk, 16)
                .map_err(|_| format!("Invalid hex pair '{chunk}' in UUID"))?;
        }
        Ok(Self(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_v4_roundtrips_and_is_unique() {
        let u1 = Uuid::new_v4();
        let u2 = Uuid::new_v4();
        assert_ne!(u1, u2);
        let s = u1.to_string();
        assert_eq!(s.len(), 36);
        assert_eq!(s.parse::<Uuid>().unwrap(), u1);
        assert_eq!(u1.as_bytes()[6] >> 4, 4);
        assert_eq!(u1.as_bytes()[8] >> 6, 2);
    }
}
