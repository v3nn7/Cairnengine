//! Safe header inspector for binary and ASCII FBX files.
//!
//! Validates the container magic, reserved padding, and format version without
//! panicking or allocating unbounded memory on untrusted or truncated inputs.

use std::fmt;

/// 21-byte magic signature at the start of every binary FBX file
/// (`"Kaydara FBX Binary  \0"`).
pub const FBX_BINARY_MAGIC: &[u8; 21] = b"Kaydara FBX Binary  \0";

/// Expected reserved bytes immediately following [`FBX_BINARY_MAGIC`].
pub const FBX_BINARY_PADDING: [u8; 2] = [0x1A, 0x00];

/// Total byte length of the fixed binary FBX file header
/// (21-byte magic + 2-byte reserved padding + 4-byte little-endian version).
pub const FBX_BINARY_HEADER_LEN: usize = 27;

/// Maximum number of leading bytes inspected when probing an ASCII FBX header.
const MAX_ASCII_PROBE_LEN: usize = 4096;

/// Prefix of the standard ASCII FBX header banner.
const FBX_ASCII_BANNER_PREFIX: &str = "; FBX ";

/// Detected FBX container encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FbxFormat {
    /// Binary FBX container (`Kaydara FBX Binary  \0`).
    Binary,
    /// ASCII FBX text container (`; FBX <version> ...`).
    Ascii,
}

impl fmt::Display for FbxFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binary => f.write_str("binary"),
            Self::Ascii => f.write_str("ascii"),
        }
    }
}

/// Summary extracted from a validated FBX file header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FbxHeaderSummary {
    /// Container encoding (binary or ASCII).
    pub format: FbxFormat,
    /// Raw encoded version number (e.g. `7400` for FBX 7.4.0, `7500` for 7.5.0).
    pub version: u32,
    /// Human-readable `(major, minor)` version pair derived from [`Self::version`].
    pub major_minor: (u32, u32),
    /// Whether binary FBX node records use 64-bit offsets (`version >= 7500`).
    pub uses_64bit_offsets: bool,
    /// Total length of the input slice passed to [`inspect_fbx_header`].
    pub input_len: usize,
    /// Trimmed first banner line for ASCII FBX headers; `None` for binary headers.
    pub ascii_banner: Option<String>,
}

/// Error returned when an input buffer does not contain a valid FBX header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FbxHeaderError {
    /// The input slice was empty.
    EmptyInput,
    /// The input ended before the required header bytes were available.
    TruncatedHeader { expected: usize, actual: usize },
    /// Binary magic bytes did not match [`FBX_BINARY_MAGIC`].
    InvalidBinaryMagic,
    /// Reserved bytes at offset `21..23` did not match [`FBX_BINARY_PADDING`].
    InvalidBinaryPadding { bytes: [u8; 2] },
    /// The extracted version number was missing, unparseable, or out of range.
    InvalidVersion { raw: String },
    /// The input was not valid UTF-8 when probing for an ASCII FBX header.
    InvalidUtf8,
    /// The text header did not begin with a valid `; FBX ` banner.
    InvalidAsciiHeader,
}

impl fmt::Display for FbxHeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => f.write_str("FBX input is empty"),
            Self::TruncatedHeader { expected, actual } => write!(
                f,
                "truncated FBX header: expected at least {expected} bytes, got {actual}"
            ),
            Self::InvalidBinaryMagic => f.write_str("invalid FBX binary magic signature"),
            Self::InvalidBinaryPadding { bytes } => write!(
                f,
                "invalid FBX binary reserved bytes: [{:#04x}, {:#04x}]",
                bytes[0], bytes[1]
            ),
            Self::InvalidVersion { raw } => write!(f, "invalid FBX version: {raw:?}"),
            Self::InvalidUtf8 => f.write_str("invalid UTF-8 in ASCII FBX header"),
            Self::InvalidAsciiHeader => {
                f.write_str("unrecognized FBX header (expected binary magic or '; FBX ' banner)")
            }
        }
    }
}

impl std::error::Error for FbxHeaderError {}

/// Inspect the leading bytes of an FBX binary or ASCII buffer and return a
/// validated [`FbxHeaderSummary`].
///
/// This function never panics on truncated, empty, or malformed input.
pub fn inspect_fbx_header(bytes: &[u8]) -> Result<FbxHeaderSummary, FbxHeaderError> {
    if bytes.is_empty() {
        return Err(FbxHeaderError::EmptyInput);
    }

    if looks_like_binary_prefix(bytes) {
        return inspect_binary_header(bytes);
    }

    inspect_ascii_header(bytes)
}

/// Returns `true` if `bytes` begins with a valid binary or ASCII FBX header.
pub fn is_fbx_header(bytes: &[u8]) -> bool {
    inspect_fbx_header(bytes).is_ok()
}

fn looks_like_binary_prefix(bytes: &[u8]) -> bool {
    let prefix_len = bytes.len().min(FBX_BINARY_MAGIC.len());
    // Treat any buffer matching at least "Kaydara" (or a strict prefix of it when
    // the buffer is shorter than 7 bytes) as a binary header attempt so truncated
    // binary headers report TruncatedHeader instead of InvalidAsciiHeader.
    if prefix_len < 7 {
        bytes == &FBX_BINARY_MAGIC[..prefix_len]
    } else {
        bytes.starts_with(b"Kaydara")
    }
}

fn inspect_binary_header(bytes: &[u8]) -> Result<FbxHeaderSummary, FbxHeaderError> {
    if bytes.len() < FBX_BINARY_HEADER_LEN {
        return Err(FbxHeaderError::TruncatedHeader {
            expected: FBX_BINARY_HEADER_LEN,
            actual: bytes.len(),
        });
    }

    if &bytes[..FBX_BINARY_MAGIC.len()] != FBX_BINARY_MAGIC {
        return Err(FbxHeaderError::InvalidBinaryMagic);
    }

    let padding = [bytes[21], bytes[22]];
    if padding != FBX_BINARY_PADDING {
        return Err(FbxHeaderError::InvalidBinaryPadding { bytes: padding });
    }

    let version = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
    if !is_plausible_version(version) {
        return Err(FbxHeaderError::InvalidVersion {
            raw: version.to_string(),
        });
    }

    Ok(FbxHeaderSummary {
        format: FbxFormat::Binary,
        version,
        major_minor: split_major_minor(version),
        uses_64bit_offsets: version >= 7500,
        input_len: bytes.len(),
        ascii_banner: None,
    })
}

fn inspect_ascii_header(bytes: &[u8]) -> Result<FbxHeaderSummary, FbxHeaderError> {
    let probe_len = bytes.len().min(MAX_ASCII_PROBE_LEN);
    let probe = &bytes[..probe_len];

    let text = match std::str::from_utf8(probe) {
        Ok(s) => s,
        Err(err) => {
            // If truncation occurred mid-codepoint right at MAX_ASCII_PROBE_LEN,
            // accept the valid UTF-8 prefix rather than failing on a cut boundary.
            if probe_len == MAX_ASCII_PROBE_LEN && err.error_len().is_none() {
                std::str::from_utf8(&probe[..err.valid_up_to()])
                    .map_err(|_| FbxHeaderError::InvalidUtf8)?
            } else {
                return Err(FbxHeaderError::InvalidUtf8);
            }
        }
    };

    let trimmed = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .trim_start_matches(|c: char| c.is_ascii_whitespace());

    if trimmed.is_empty() {
        return Err(FbxHeaderError::InvalidAsciiHeader);
    }

    if trimmed.len() < FBX_ASCII_BANNER_PREFIX.len() && FBX_ASCII_BANNER_PREFIX.starts_with(trimmed)
    {
        return Err(FbxHeaderError::TruncatedHeader {
            expected: FBX_ASCII_BANNER_PREFIX.len(),
            actual: trimmed.len(),
        });
    }

    let first_line = trimmed.lines().next().unwrap_or_default().trim_end();

    let Some(after_prefix) = first_line.strip_prefix(FBX_ASCII_BANNER_PREFIX) else {
        return Err(FbxHeaderError::InvalidAsciiHeader);
    };

    let version_token = after_prefix
        .split_ascii_whitespace()
        .next()
        .unwrap_or_default();

    let version = parse_ascii_version(version_token)?;
    if !is_plausible_version(version) {
        return Err(FbxHeaderError::InvalidVersion {
            raw: version_token.to_owned(),
        });
    }

    Ok(FbxHeaderSummary {
        format: FbxFormat::Ascii,
        version,
        major_minor: split_major_minor(version),
        uses_64bit_offsets: false,
        input_len: bytes.len(),
        ascii_banner: Some(first_line.to_owned()),
    })
}

fn parse_ascii_version(token: &str) -> Result<u32, FbxHeaderError> {
    if token.is_empty() {
        return Err(FbxHeaderError::InvalidVersion { raw: String::new() });
    }

    if token.contains('.') {
        let mut parts = token.split('.');
        let major: u32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| {
            FbxHeaderError::InvalidVersion {
                raw: token.to_owned(),
            }
        })?;
        let minor: u32 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| {
            FbxHeaderError::InvalidVersion {
                raw: token.to_owned(),
            }
        })?;
        let patch: u32 = match parts.next() {
            Some(s) => s.parse().map_err(|_| FbxHeaderError::InvalidVersion {
                raw: token.to_owned(),
            })?,
            None => 0,
        };
        if parts.next().is_some() || minor >= 10 || patch >= 100 {
            return Err(FbxHeaderError::InvalidVersion {
                raw: token.to_owned(),
            });
        }
        major
            .checked_mul(1000)
            .and_then(|v| v.checked_add(minor * 100))
            .and_then(|v| v.checked_add(patch))
            .ok_or_else(|| FbxHeaderError::InvalidVersion {
                raw: token.to_owned(),
            })
    } else {
        token
            .parse::<u32>()
            .map_err(|_| FbxHeaderError::InvalidVersion {
                raw: token.to_owned(),
            })
    }
}

fn is_plausible_version(version: u32) -> bool {
    (1000..=99_999).contains(&version)
}

fn split_major_minor(version: u32) -> (u32, u32) {
    (version / 1000, (version % 1000) / 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_binary_header(version: u32) -> Vec<u8> {
        let mut buf = Vec::with_capacity(FBX_BINARY_HEADER_LEN);
        buf.extend_from_slice(FBX_BINARY_MAGIC);
        buf.extend_from_slice(&FBX_BINARY_PADDING);
        buf.extend_from_slice(&version.to_le_bytes());
        buf
    }

    #[test]
    fn parses_binary_7400_header() {
        let mut bytes = make_binary_header(7400);
        bytes.extend_from_slice(&[0u8; 16]);
        let summary = inspect_fbx_header(&bytes).expect("valid binary 7400 header");
        assert_eq!(summary.format, FbxFormat::Binary);
        assert_eq!(summary.version, 7400);
        assert_eq!(summary.major_minor, (7, 4));
        assert!(!summary.uses_64bit_offsets);
        assert_eq!(summary.input_len, bytes.len());
        assert_eq!(summary.ascii_banner, None);
        assert!(is_fbx_header(&bytes));
    }

    #[test]
    fn parses_binary_7500_64bit_offsets() {
        let bytes = make_binary_header(7500);
        let summary = inspect_fbx_header(&bytes).expect("valid binary 7500 header");
        assert_eq!(summary.format, FbxFormat::Binary);
        assert_eq!(summary.version, 7500);
        assert_eq!(summary.major_minor, (7, 5));
        assert!(summary.uses_64bit_offsets);
    }

    #[test]
    fn parses_ascii_header_with_patch_version() {
        let src = b"; FBX 7.4.0 project file\n; Created by Cairn\nFBXHeaderExtension: {}\n";
        let summary = inspect_fbx_header(src).expect("valid ascii header");
        assert_eq!(summary.format, FbxFormat::Ascii);
        assert_eq!(summary.version, 7400);
        assert_eq!(summary.major_minor, (7, 4));
        assert!(!summary.uses_64bit_offsets);
        assert_eq!(summary.input_len, src.len());
        assert_eq!(
            summary.ascii_banner.as_deref(),
            Some("; FBX 7.4.0 project file")
        );
    }

    #[test]
    fn parses_ascii_header_with_bom_and_major_minor() {
        let src = "\u{feff}\n  ; FBX 7.3 project file\r\n".as_bytes();
        let summary = inspect_fbx_header(src).expect("valid ascii header with BOM");
        assert_eq!(summary.format, FbxFormat::Ascii);
        assert_eq!(summary.version, 7300);
        assert_eq!(summary.major_minor, (7, 3));
        assert_eq!(
            summary.ascii_banner.as_deref(),
            Some("; FBX 7.3 project file")
        );
    }

    #[test]
    fn parses_ascii_header_with_raw_numeric_version() {
        let src = b"; FBX 7100 project file\n";
        let summary = inspect_fbx_header(src).expect("valid raw numeric ascii version");
        assert_eq!(summary.version, 7100);
        assert_eq!(summary.major_minor, (7, 1));
    }

    #[test]
    fn rejects_empty_input() {
        assert_eq!(inspect_fbx_header(&[]), Err(FbxHeaderError::EmptyInput));
        assert!(!is_fbx_header(&[]));
    }

    #[test]
    fn rejects_truncated_binary_headers() {
        let full = make_binary_header(7400);
        for len in 1..FBX_BINARY_HEADER_LEN {
            let err = inspect_fbx_header(&full[..len]).expect_err("truncated binary must fail");
            assert_eq!(
                err,
                FbxHeaderError::TruncatedHeader {
                    expected: FBX_BINARY_HEADER_LEN,
                    actual: len,
                }
            );
        }
    }

    #[test]
    fn rejects_invalid_binary_magic() {
        let mut bytes = make_binary_header(7400);
        bytes[10] = b'Z';
        assert_eq!(
            inspect_fbx_header(&bytes),
            Err(FbxHeaderError::InvalidBinaryMagic)
        );
    }

    #[test]
    fn rejects_invalid_binary_padding() {
        let mut bytes = make_binary_header(7400);
        bytes[21] = 0xFF;
        bytes[22] = 0x01;
        assert_eq!(
            inspect_fbx_header(&bytes),
            Err(FbxHeaderError::InvalidBinaryPadding {
                bytes: [0xFF, 0x01]
            })
        );
    }

    #[test]
    fn rejects_invalid_binary_version() {
        let zero = make_binary_header(0);
        assert_eq!(
            inspect_fbx_header(&zero),
            Err(FbxHeaderError::InvalidVersion {
                raw: "0".to_owned(),
            })
        );

        let too_high = make_binary_header(123_456);
        assert_eq!(
            inspect_fbx_header(&too_high),
            Err(FbxHeaderError::InvalidVersion {
                raw: "123456".to_owned(),
            })
        );
    }

    #[test]
    fn rejects_truncated_ascii_banner() {
        assert_eq!(
            inspect_fbx_header(b"; FB"),
            Err(FbxHeaderError::TruncatedHeader {
                expected: FBX_ASCII_BANNER_PREFIX.len(),
                actual: 4,
            })
        );
    }

    #[test]
    fn rejects_invalid_ascii_and_utf8() {
        assert_eq!(
            inspect_fbx_header(b"not an fbx file"),
            Err(FbxHeaderError::InvalidAsciiHeader)
        );
        assert_eq!(
            inspect_fbx_header(b"; FBX invalid project file\n"),
            Err(FbxHeaderError::InvalidVersion {
                raw: "invalid".to_owned(),
            })
        );
        assert_eq!(
            inspect_fbx_header(b"\xFF\xFE\x00\x01"),
            Err(FbxHeaderError::InvalidUtf8)
        );
    }
}
