//! The wire credential is opaque. It has no room name, player ID or state.

use super::SessionError;
use std::fmt;

/// A bearer credential. Only send it over a private, authenticated channel.
/// Do not log, persist, broadcast or include it in a world snapshot.
#[derive(Clone)]
pub struct ResumeTicket([u8; 32]);

impl fmt::Debug for ResumeTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResumeTicket([redacted])")
    }
}

impl ResumeTicket {
    /// The transport must decode exactly 32 bytes. This does not authenticate them.
    pub fn from_wire(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Expose the secret only to the handshake encoder.
    pub fn for_wire(&self) -> &[u8; 32] {
        &self.0
    }

    pub(super) fn issue() -> Result<Self, SessionError> {
        let mut bytes = [0; 32];
        fill_secret(&mut bytes)?;
        if bytes == [0; 32] {
            return Err(SessionError::EntropyUnavailable);
        }
        Ok(Self(bytes))
    }

    pub(super) fn matches(&self, other: &Self) -> bool {
        // Compare every byte. Avoid a prefix-dependent early return.
        let mut diff = 0u8;
        for (&a, &b) in self.0.iter().zip(&other.0) {
            diff |= std::hint::black_box(a ^ b);
        }
        diff == 0
    }
}

// Fail closed. Asset UUIDs depend on counters and time. The existing
// cairn_crypto::os_random_bytes API does not report OS entropy failures.
#[cfg(windows)]
fn fill_secret(bytes: &mut [u8; 32]) -> Result<(), SessionError> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            algorithm: *mut std::ffi::c_void,
            buffer: *mut u8,
            length: u32,
            flags: u32,
        ) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    // SAFETY: The system provider takes a null handle and writes synchronously
    // into the exclusive 32-byte slice for the duration of this call.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(SessionError::EntropyUnavailable);
    }
    Ok(())
}

#[cfg(unix)]
fn fill_secret(bytes: &mut [u8; 32]) -> Result<(), SessionError> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(bytes))
        .map_err(|_| SessionError::EntropyUnavailable)
}

#[cfg(not(any(unix, windows)))]
fn fill_secret(_: &mut [u8; 32]) -> Result<(), SessionError> {
    Err(SessionError::EntropyUnavailable)
}
