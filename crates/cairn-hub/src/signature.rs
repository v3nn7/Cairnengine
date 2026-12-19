use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// Expected length of a hex-encoded SHA-256 digest (32 bytes = 64 hex chars).
pub const SHA256_HEX_LEN: usize = 64;

/// Standard FNV-1a 64-bit offset basis.
pub const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// Standard FNV-1a 64-bit prime.
pub const FNV1A_64_PRIME: u64 = 0x0100_0000_01b3;

const STREAM_BUFFER_SIZE: usize = 16 * 1024;

/// Release integrity and signature metadata published alongside a Cairn release archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseSignature {
    /// Semantic version string of the release (e.g. `"0.1.0"`).
    pub version: String,
    /// Hex-encoded SHA-256 digest of the release payload (64 ASCII hex digits).
    pub sha256_hex: String,
    /// Optional FNV-1a 64-bit checksum for fast payload integrity verification.
    #[serde(default)]
    pub fnv1a64: Option<u64>,
    /// Optional signing key identifier matched against [`SignatureVerifier`] trusted keys.
    #[serde(default)]
    pub key_id: Option<String>,
    /// Optional hex-encoded detached signature bytes.
    #[serde(default)]
    pub signature_hex: Option<String>,
}

impl ReleaseSignature {
    /// Creates a new [`ReleaseSignature`] with a version and hex-encoded SHA-256 digest.
    pub fn new(version: impl Into<String>, sha256_hex: impl Into<String>) -> Self {
        Self {
            version: version.into(),
            sha256_hex: sha256_hex.into(),
            fnv1a64: None,
            key_id: None,
            signature_hex: None,
        }
    }

    /// Attaches an expected FNV-1a 64-bit payload checksum.
    pub fn with_fnv1a64(mut self, checksum: u64) -> Self {
        self.fnv1a64 = Some(checksum);
        self
    }

    /// Attaches a signing key identifier.
    pub fn with_key_id(mut self, key_id: impl Into<String>) -> Self {
        self.key_id = Some(key_id.into());
        self
    }

    /// Attaches a hex-encoded detached signature string.
    pub fn with_signature_hex(mut self, signature_hex: impl Into<String>) -> Self {
        self.signature_hex = Some(signature_hex.into());
        self
    }

    /// Validates that required fields and hex encodings are structurally well-formed.
    pub fn validate_format(&self) -> Result<()> {
        if self.version.trim().is_empty() {
            bail!("Release signature version cannot be empty");
        }
        validate_sha256_hex(&self.sha256_hex)
            .with_context(|| format!("Invalid sha256_hex for release '{}'", self.version))?;
        if let Some(sig_hex) = &self.signature_hex {
            if sig_hex.is_empty() {
                bail!(
                    "Invalid signature_hex for release '{}': cannot be empty when present",
                    self.version
                );
            }
            if sig_hex.len() % 2 != 0 || !sig_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                bail!(
                    "Invalid signature_hex for release '{}': must be even-length ASCII hex",
                    self.version
                );
            }
        }
        Ok(())
    }
}

/// Returns `true` if `hex` is exactly 64 ASCII hexadecimal characters.
pub fn is_valid_sha256_hex(hex: &str) -> bool {
    hex.len() == SHA256_HEX_LEN && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validates that `hex` is a well-formed 64-character SHA-256 hex digest.
pub fn validate_sha256_hex(hex: &str) -> Result<()> {
    if hex.is_empty() {
        bail!("SHA-256 hex digest cannot be empty");
    }
    if hex.len() != SHA256_HEX_LEN {
        bail!(
            "SHA-256 hex digest must be {SHA256_HEX_LEN} characters, got {}",
            hex.len()
        );
    }
    if let Some((idx, ch)) = hex.char_indices().find(|(_, c)| !c.is_ascii_hexdigit()) {
        bail!("SHA-256 hex digest contains invalid hex character '{ch}' at byte index {idx}");
    }
    Ok(())
}

/// Compares two byte slices in constant time with respect to their contents.
pub fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    let max_len = a.len().max(b.len());
    let mut diff: u8 = 0;
    for i in 0..max_len {
        let ab = a.get(i).copied().unwrap_or(0);
        let bb = b.get(i).copied().unwrap_or(0);
        diff |= ab ^ bb;
    }
    diff == 0 && (a.len() ^ b.len()) == 0
}

#[inline]
fn ascii_lower_byte(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b + 32 } else { b }
}

/// Compares two ASCII hex strings case-insensitively in constant time.
///
/// Returns `false` if either input contains a non-hex byte or if their lengths differ.
pub fn constant_time_eq_hex(a: &str, b: &str) -> bool {
    let abytes = a.as_bytes();
    let bbytes = b.as_bytes();
    let max_len = abytes.len().max(bbytes.len());
    let mut diff: u8 = 0;
    let mut invalid: u8 = 0;

    for i in 0..max_len {
        let has_a = i < abytes.len();
        let has_b = i < bbytes.len();
        let ab = if has_a { abytes[i] } else { 0 };
        let bb = if has_b { bbytes[i] } else { 0 };
        if has_a {
            invalid |= u8::from(!ab.is_ascii_hexdigit());
        }
        if has_b {
            invalid |= u8::from(!bb.is_ascii_hexdigit());
        }
        diff |= ascii_lower_byte(ab) ^ ascii_lower_byte(bb);
    }

    diff == 0 && invalid == 0 && (abytes.len() ^ bbytes.len()) == 0
}

/// Computes the 64-bit FNV-1a checksum of `data`.
///
/// Note: FNV-1a is a fast non-cryptographic integrity check for detecting
/// accidental corruption, not a cryptographic hash or signature.
pub fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash = FNV1A_64_OFFSET_BASIS;
    for &byte in data {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    hash
}

/// Returns the 64-bit FNV-1a checksum formatted as 16 lowercase hex digits.
pub fn fnv1a_64_hex(data: &[u8]) -> String {
    format!("{:016x}", fnv1a_64(data))
}

/// Computes the 64-bit FNV-1a checksum by streaming from `reader`.
pub fn fnv1a_64_reader<R: Read>(reader: &mut R) -> Result<u64> {
    let mut buf = [0u8; STREAM_BUFFER_SIZE];
    let mut hash = FNV1A_64_OFFSET_BASIS;
    loop {
        let read = reader
            .read(&mut buf)
            .context("Failed to read payload bytes")?;
        if read == 0 {
            break;
        }
        for &byte in &buf[..read] {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV1A_64_PRIME);
        }
    }
    Ok(hash)
}

/// Computes the 64-bit FNV-1a checksum of the file at `path`.
pub fn fnv1a_64_file(path: &Path) -> Result<u64> {
    let file = File::open(path).with_context(|| {
        format!(
            "Failed to open payload file for checksum: {}",
            path.display()
        )
    })?;
    let mut reader = BufReader::new(file);
    fnv1a_64_reader(&mut reader)
        .with_context(|| format!("Failed to compute FNV-1a checksum for {}", path.display()))
}

/// Verifies release signature metadata, SHA-256 hex digests, and FNV-1a payload integrity.
///
/// This verifier uses constant-time hex comparison and validates key IDs against an
/// optional allowlist. Cryptographic signature verification (e.g. Ed25519) should be
/// layered in once a crypto dependency is added to the workspace.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SignatureVerifier {
    trusted_key_ids: Vec<String>,
}

impl SignatureVerifier {
    /// Creates a [`SignatureVerifier`] that does not restrict `key_id` values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a trusted key identifier to this verifier's allowlist.
    ///
    /// Once at least one trusted key ID is configured, [`Self::verify_release`] and
    /// [`Self::verify_release_file`] require `release.key_id` to be present and match.
    pub fn with_trusted_key_id(mut self, key_id: impl Into<String>) -> Self {
        self.trusted_key_ids.push(key_id.into());
        self
    }

    /// Adds multiple trusted key identifiers to this verifier's allowlist.
    pub fn with_trusted_key_ids<I, S>(mut self, key_ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.trusted_key_ids
            .extend(key_ids.into_iter().map(Into::into));
        self
    }

    /// Validates both SHA-256 hex strings and compares them in constant time.
    pub fn verify_sha256_hex(&self, expected_hex: &str, actual_hex: &str) -> Result<()> {
        validate_sha256_hex(expected_hex).context("Expected SHA-256 digest is invalid")?;
        validate_sha256_hex(actual_hex).context("Actual SHA-256 digest is invalid")?;
        if !constant_time_eq_hex(expected_hex, actual_hex) {
            bail!("SHA-256 digest mismatch");
        }
        Ok(())
    }

    /// Verifies that `payload` matches the expected 64-bit FNV-1a checksum.
    pub fn verify_fnv1a64(&self, expected: u64, payload: &[u8]) -> Result<()> {
        let actual = fnv1a_64(payload);
        if !constant_time_eq_bytes(&expected.to_le_bytes(), &actual.to_le_bytes()) {
            bail!("Payload FNV-1a checksum mismatch: expected {expected:016x}, got {actual:016x}");
        }
        Ok(())
    }

    /// Checks `key_id` against the configured trusted allowlist, if any.
    fn verify_key_id(&self, key_id: Option<&str>) -> Result<()> {
        if self.trusted_key_ids.is_empty() {
            return Ok(());
        }
        let Some(actual_key) = key_id else {
            bail!("Release signature is missing a required key_id");
        };
        if !self.trusted_key_ids.iter().any(|k| k == actual_key) {
            bail!("Untrusted release signing key_id: '{actual_key}'");
        }
        Ok(())
    }

    /// Verifies a [`ReleaseSignature`] against an observed SHA-256 hex digest and in-memory payload.
    pub fn verify_release(
        &self,
        release: &ReleaseSignature,
        actual_sha256_hex: &str,
        payload: &[u8],
    ) -> Result<()> {
        release.validate_format()?;
        self.verify_key_id(release.key_id.as_deref())?;
        self.verify_sha256_hex(&release.sha256_hex, actual_sha256_hex)?;
        if let Some(expected_fnv) = release.fnv1a64 {
            self.verify_fnv1a64(expected_fnv, payload)?;
        }
        Ok(())
    }

    /// Verifies a [`ReleaseSignature`] against an observed SHA-256 hex digest and payload file on disk.
    pub fn verify_release_file(
        &self,
        release: &ReleaseSignature,
        actual_sha256_hex: &str,
        payload_path: &Path,
    ) -> Result<()> {
        release.validate_format()?;
        self.verify_key_id(release.key_id.as_deref())?;
        self.verify_sha256_hex(&release.sha256_hex, actual_sha256_hex)?;
        if let Some(expected_fnv) = release.fnv1a64 {
            let actual = fnv1a_64_file(payload_path)?;
            if !constant_time_eq_bytes(&expected_fnv.to_le_bytes(), &actual.to_le_bytes()) {
                bail!(
                    "Payload FNV-1a checksum mismatch for {}: expected {expected_fnv:016x}, got {actual:016x}",
                    payload_path.display()
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::time::{SystemTime, UNIX_EPOCH};

    const VALID_SHA_LOWER: &str =
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    const VALID_SHA_UPPER: &str =
        "2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824";
    const OTHER_SHA_LOWER: &str =
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9825";

    fn unique_temp_path(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before epoch")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "cairn_hub_signature_{name}_{}_{nanos}.bin",
            std::process::id()
        ))
    }

    #[test]
    fn sha256_hex_validation_accepts_valid_and_rejects_invalid() {
        assert!(is_valid_sha256_hex(VALID_SHA_LOWER));
        assert!(is_valid_sha256_hex(VALID_SHA_UPPER));
        assert!(validate_sha256_hex(VALID_SHA_LOWER).is_ok());

        assert!(!is_valid_sha256_hex(""));
        assert!(validate_sha256_hex("").is_err());

        let short = &VALID_SHA_LOWER[..63];
        assert!(!is_valid_sha256_hex(short));
        assert!(validate_sha256_hex(short).is_err());

        let long = format!("{VALID_SHA_LOWER}0");
        assert!(!is_valid_sha256_hex(&long));
        assert!(validate_sha256_hex(&long).is_err());

        let bad_char = format!("{}g", &VALID_SHA_LOWER[..63]);
        assert!(!is_valid_sha256_hex(&bad_char));
        assert!(validate_sha256_hex(&bad_char).is_err());

        let with_space = format!(" {}", &VALID_SHA_LOWER[..63]);
        assert!(!is_valid_sha256_hex(&with_space));
        assert!(validate_sha256_hex(&with_space).is_err());
    }

    #[test]
    fn constant_time_eq_bytes_handles_equal_diff_and_length_mismatch() {
        assert!(constant_time_eq_bytes(b"", b""));
        assert!(constant_time_eq_bytes(b"cairn-hub", b"cairn-hub"));
        assert!(!constant_time_eq_bytes(b"cairn-hub", b"cairn-huc"));
        assert!(!constant_time_eq_bytes(b"abc", b"abcd"));

        let zeros_0 = vec![0u8; 0];
        let zeros_256 = vec![0u8; 256];
        assert!(!constant_time_eq_bytes(&zeros_0, &zeros_256));
    }

    #[test]
    fn constant_time_eq_hex_is_case_insensitive_and_rejects_non_hex() {
        assert!(constant_time_eq_hex(VALID_SHA_LOWER, VALID_SHA_LOWER));
        assert!(constant_time_eq_hex(VALID_SHA_LOWER, VALID_SHA_UPPER));
        assert!(!constant_time_eq_hex(VALID_SHA_LOWER, OTHER_SHA_LOWER));
        assert!(!constant_time_eq_hex("abcd", "abcdef"));
        assert!(!constant_time_eq_hex("zz", "zz"));
        assert!(!constant_time_eq_hex("ab", "ag"));
    }

    #[test]
    fn fnv1a_64_matches_standard_test_vectors() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_64_hex(b"foobar"), "85944171f73967e8");
    }

    #[test]
    fn fnv1a_64_reader_and_file_match_slice() {
        let mut payload = Vec::with_capacity(40_000);
        for i in 0..40_000usize {
            payload.push((i.wrapping_mul(31) ^ (i >> 3)) as u8);
        }
        let expected = fnv1a_64(&payload);

        let mut cursor = Cursor::new(&payload);
        assert_eq!(fnv1a_64_reader(&mut cursor).unwrap(), expected);

        let path = unique_temp_path("stream");
        std::fs::write(&path, &payload).unwrap();
        let file_hash = fnv1a_64_file(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(file_hash.unwrap(), expected);
    }

    #[test]
    fn release_signature_serde_roundtrip_and_format_validation() {
        let sig = ReleaseSignature::new("0.2.0", VALID_SHA_UPPER)
            .with_fnv1a64(fnv1a_64(b"payload"))
            .with_key_id("release-key-2026")
            .with_signature_hex("deadbeef");
        assert!(sig.validate_format().is_ok());

        let json = serde_json::to_string(&sig).unwrap();
        let parsed: ReleaseSignature = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, sig);

        assert!(
            ReleaseSignature::new("   ", VALID_SHA_LOWER)
                .validate_format()
                .is_err()
        );
        assert!(
            ReleaseSignature::new("0.2.0", "bad")
                .validate_format()
                .is_err()
        );
        assert!(
            ReleaseSignature::new("0.2.0", VALID_SHA_LOWER)
                .with_signature_hex("")
                .validate_format()
                .is_err()
        );
        assert!(
            ReleaseSignature::new("0.2.0", VALID_SHA_LOWER)
                .with_signature_hex("abc")
                .validate_format()
                .is_err()
        );
    }

    #[test]
    fn signature_verifier_checks_digest_checksum_and_trusted_keys() {
        let payload = b"cairn-editor-release-archive-bytes";
        let sig = ReleaseSignature::new("0.1.0", VALID_SHA_LOWER)
            .with_fnv1a64(fnv1a_64(payload))
            .with_key_id("primary-key");

        let verifier = SignatureVerifier::new().with_trusted_key_id("primary-key");
        assert!(
            verifier
                .verify_release(&sig, VALID_SHA_UPPER, payload)
                .is_ok()
        );
        assert!(
            verifier
                .verify_release(&sig, OTHER_SHA_LOWER, payload)
                .is_err()
        );

        let mut corrupted = payload.to_vec();
        corrupted[5] ^= 0x01;
        assert!(
            verifier
                .verify_release(&sig, VALID_SHA_LOWER, &corrupted)
                .is_err()
        );

        let strict_other = SignatureVerifier::new().with_trusted_key_ids(["other-key"]);
        assert!(
            strict_other
                .verify_release(&sig, VALID_SHA_LOWER, payload)
                .is_err()
        );

        let keyless_sig = ReleaseSignature::new("0.1.0", VALID_SHA_LOWER);
        assert!(
            verifier
                .verify_release(&keyless_sig, VALID_SHA_LOWER, payload)
                .is_err()
        );
        assert!(
            SignatureVerifier::new()
                .verify_release(&keyless_sig, VALID_SHA_LOWER, payload)
                .is_ok()
        );
    }

    #[test]
    fn signature_verifier_verifies_release_file() {
        let payload = b"file-backed-release-payload";
        let path = unique_temp_path("verify");
        std::fs::write(&path, payload).unwrap();

        let sig = ReleaseSignature::new("0.1.0", VALID_SHA_LOWER).with_fnv1a64(fnv1a_64(payload));
        let verifier = SignatureVerifier::new();

        let ok_res = verifier.verify_release_file(&sig, VALID_SHA_UPPER, &path);
        std::fs::write(&path, b"tampered-release-payload").unwrap();
        let bad_res = verifier.verify_release_file(&sig, VALID_SHA_UPPER, &path);
        let _ = std::fs::remove_file(&path);

        assert!(ok_res.is_ok());
        assert!(bad_res.is_err());
    }
}
