//! Lightweight header inspector for `.cepak` and `.carin` encrypted bundles.
//!
//! Reads only the 6-byte archive magic header (no decryption or full-file
//! buffering required) to report the archive kind, format version, file size,
//! header validity, and cipher suite label.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const HEADER_LEN: usize = 6;
const CEPAK_MAGIC: [u8; 4] = *b"CEPK";
const CARIN_MAGIC: [u8; 4] = *b"CRNP";
const UNKNOWN_CIPHER_LABEL: &str = "Unknown";

/// Recognized Cairn encrypted bundle types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArchiveKind {
    /// `.cepak` encrypted asset bundle (`CEPK` magic).
    CepakAssets,
    /// `.carin` encrypted project bundle (`CRNP` magic).
    CarinProject,
    /// Unrecognized file magic or empty/too-short header.
    Unknown,
}

/// Summary metadata parsed from an archive's unencrypted 6-byte header.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveHeaderInfo {
    /// Detected archive kind based on the leading 4-byte magic.
    pub kind: ArchiveKind,
    /// Format version byte extracted from a structurally valid header (`0` if invalid/unknown).
    pub version: u8,
    /// Total byte length of the inspected slice or file on disk.
    pub file_size: u64,
    /// `true` when the header matches a supported magic, version, and trailer byte.
    pub header_ok: bool,
    /// Human-readable description of the cipher suite, or `"Unknown"`.
    pub cipher_label: String,
}

fn detect_kind(bytes: &[u8]) -> ArchiveKind {
    if bytes.starts_with(&CEPAK_MAGIC) {
        ArchiveKind::CepakAssets
    } else if bytes.starts_with(&CARIN_MAGIC) {
        ArchiveKind::CarinProject
    } else {
        ArchiveKind::Unknown
    }
}

fn cipher_label_for_version(version: u8) -> Option<&'static str> {
    match version {
        3 => Some("XChaCha20-Poly1305 + Miasma1024 Double-AEAD"),
        2 => Some("XChaCha20-Poly1305"),
        1 => Some("AES-256-CTR + Poly1305"),
        _ => None,
    }
}

/// Inspects an in-memory byte slice for a `.cepak` or `.carin` bundle header.
#[must_use]
pub fn inspect_archive_bytes(bytes: &[u8]) -> ArchiveHeaderInfo {
    let file_size = bytes.len() as u64;
    let kind = detect_kind(bytes);

    if kind == ArchiveKind::Unknown || bytes.len() < HEADER_LEN || bytes[5] != 0 {
        return ArchiveHeaderInfo {
            kind,
            version: 0,
            file_size,
            header_ok: false,
            cipher_label: UNKNOWN_CIPHER_LABEL.to_string(),
        };
    }

    let version = bytes[4];
    match cipher_label_for_version(version) {
        Some(label) => ArchiveHeaderInfo {
            kind,
            version,
            file_size,
            header_ok: true,
            cipher_label: label.to_string(),
        },
        None => ArchiveHeaderInfo {
            kind,
            version,
            file_size,
            header_ok: false,
            cipher_label: UNKNOWN_CIPHER_LABEL.to_string(),
        },
    }
}

/// Inspects a `.cepak` or `.carin` archive on disk by reading only its 6-byte header.
pub fn inspect_archive_file(path: &Path) -> std::io::Result<ArchiveHeaderInfo> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();

    let mut header = [0u8; HEADER_LEN];
    let mut filled = 0usize;
    while filled < HEADER_LEN {
        match file.read(&mut header[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }

    let mut info = inspect_archive_bytes(&header[..filled]);
    info.file_size = file_size;
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_temp_path(tag: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "cairn_hub_archive_inspector_{}_{}_{}.bin",
            tag,
            std::process::id(),
            id
        ))
    }

    #[test]
    fn recognizes_all_supported_cepak_and_carin_versions() {
        let cases = [
            (
                *b"CEPK\x03\x00",
                ArchiveKind::CepakAssets,
                3u8,
                "XChaCha20-Poly1305 + Miasma1024 Double-AEAD",
            ),
            (
                *b"CRNP\x03\x00",
                ArchiveKind::CarinProject,
                3u8,
                "XChaCha20-Poly1305 + Miasma1024 Double-AEAD",
            ),
            (
                *b"CEPK\x02\x00",
                ArchiveKind::CepakAssets,
                2u8,
                "XChaCha20-Poly1305",
            ),
            (
                *b"CRNP\x02\x00",
                ArchiveKind::CarinProject,
                2u8,
                "XChaCha20-Poly1305",
            ),
            (
                *b"CEPK\x01\x00",
                ArchiveKind::CepakAssets,
                1u8,
                "AES-256-CTR + Poly1305",
            ),
            (
                *b"CRNP\x01\x00",
                ArchiveKind::CarinProject,
                1u8,
                "AES-256-CTR + Poly1305",
            ),
        ];

        for (header, expected_kind, expected_version, expected_label) in cases {
            let mut payload = Vec::from(header);
            payload.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);

            let info = inspect_archive_bytes(&payload);
            assert_eq!(info.kind, expected_kind);
            assert_eq!(info.version, expected_version);
            assert_eq!(info.file_size, 10);
            assert!(info.header_ok);
            assert_eq!(info.cipher_label, expected_label);
        }
    }

    #[test]
    fn rejects_empty_truncated_and_unknown_headers() {
        let empty = inspect_archive_bytes(b"");
        assert_eq!(empty.kind, ArchiveKind::Unknown);
        assert_eq!(empty.version, 0);
        assert_eq!(empty.file_size, 0);
        assert!(!empty.header_ok);
        assert_eq!(empty.cipher_label, "Unknown");

        let truncated = inspect_archive_bytes(b"CEPK\x03");
        assert_eq!(truncated.kind, ArchiveKind::CepakAssets);
        assert_eq!(truncated.version, 0);
        assert_eq!(truncated.file_size, 5);
        assert!(!truncated.header_ok);
        assert_eq!(truncated.cipher_label, "Unknown");

        let bad_trailer = inspect_archive_bytes(b"CRNP\x03\x01payload");
        assert_eq!(bad_trailer.kind, ArchiveKind::CarinProject);
        assert_eq!(bad_trailer.version, 0);
        assert_eq!(bad_trailer.file_size, 13);
        assert!(!bad_trailer.header_ok);
        assert_eq!(bad_trailer.cipher_label, "Unknown");

        let unsupported_version = inspect_archive_bytes(b"CEPK\x09\x00");
        assert_eq!(unsupported_version.kind, ArchiveKind::CepakAssets);
        assert_eq!(unsupported_version.version, 9);
        assert_eq!(unsupported_version.file_size, 6);
        assert!(!unsupported_version.header_ok);
        assert_eq!(unsupported_version.cipher_label, "Unknown");

        let unrelated = inspect_archive_bytes(b"PK\x03\x04zip-archive");
        assert_eq!(unrelated.kind, ArchiveKind::Unknown);
        assert_eq!(unrelated.version, 0);
        assert_eq!(unrelated.file_size, 15);
        assert!(!unrelated.header_ok);
        assert_eq!(unrelated.cipher_label, "Unknown");
    }

    #[test]
    fn inspect_archive_file_reads_header_and_reports_full_size() {
        let path = unique_temp_path("valid_cepak");
        let mut content = Vec::from(*b"CEPK\x03\x00");
        content.extend_from_slice(&[0x5Au8; 128]);
        std::fs::write(&path, &content).unwrap();

        let result = inspect_archive_file(&path);
        let _ = std::fs::remove_file(&path);

        let info = result.unwrap();
        assert_eq!(info.kind, ArchiveKind::CepakAssets);
        assert_eq!(info.version, 3);
        assert_eq!(info.file_size, 134);
        assert!(info.header_ok);
        assert_eq!(
            info.cipher_label,
            "XChaCha20-Poly1305 + Miasma1024 Double-AEAD"
        );
    }

    #[test]
    fn inspect_archive_file_handles_short_and_missing_files() {
        let short_path = unique_temp_path("short_carin");
        std::fs::write(&short_path, b"CRNP\x02").unwrap();
        let short_res = inspect_archive_file(&short_path);
        let _ = std::fs::remove_file(&short_path);

        let short_info = short_res.unwrap();
        assert_eq!(short_info.kind, ArchiveKind::CarinProject);
        assert_eq!(short_info.version, 0);
        assert_eq!(short_info.file_size, 5);
        assert!(!short_info.header_ok);

        let missing_path = unique_temp_path("does_not_exist");
        let err = inspect_archive_file(&missing_path).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }
}
