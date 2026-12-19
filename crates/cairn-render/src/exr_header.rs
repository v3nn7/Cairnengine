//! Safe, zero-dependency OpenEXR header parser.
//!
//! Parses the OpenEXR magic number, version/flags word, header attributes,
//! channel list (`chlist`), and common image metadata (`dataWindow`,
//! `displayWindow`, `compression`, `lineOrder`) without allocating for large
//! attribute payloads or panicking on truncated/malformed input.

use std::fmt;

/// OpenEXR file magic number (`0x01312f76`, little-endian bytes `[0x76, 0x2f, 0x31, 0x01]`).
pub const EXR_MAGIC: u32 = 0x0131_2f76;

/// Expected OpenEXR container format version stored in the low byte of the version field.
pub const EXR_VERSION_2: u8 = 2;

/// Version field flag: single-part tiled image (`0x200`).
pub const EXR_FLAG_TILED: u32 = 0x0000_0200;
/// Version field flag: long attribute/channel names up to 255 bytes (`0x400`).
pub const EXR_FLAG_LONG_NAMES: u32 = 0x0000_0400;
/// Version field flag: non-image / deep data (`0x800`).
pub const EXR_FLAG_DEEP: u32 = 0x0000_0800;
/// Version field flag: multi-part file (`0x1000`).
pub const EXR_FLAG_MULTI_PART: u32 = 0x0000_1000;

/// Bitmask of all OpenEXR 2.x flags recognized by this parser.
pub const EXR_KNOWN_FLAGS_MASK: u32 =
    EXR_FLAG_TILED | EXR_FLAG_LONG_NAMES | EXR_FLAG_DEEP | EXR_FLAG_MULTI_PART;

const SHORT_NAME_MAX_LEN: usize = 31;
const LONG_NAME_MAX_LEN: usize = 255;
const MAX_ATTRIBUTES_PER_HEADER: usize = 4096;
const MAX_CHANNELS: usize = 1024;
const MAX_PARTS: usize = 256;

/// Errors returned when parsing an OpenEXR header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExrError {
    /// Input ended before the required field could be read.
    UnexpectedEof { context: &'static str },
    /// Magic number did not match [`EXR_MAGIC`].
    InvalidMagic(u32),
    /// Format version byte is not supported (expected [`EXR_VERSION_2`]).
    UnsupportedVersion(u8),
    /// Unrecognized reserved bits were set in the version/flags word.
    UnsupportedFlags(u32),
    /// Null-terminated string was missing its terminator within bounds.
    UnterminatedString { context: &'static str },
    /// Null-terminated string exceeded the allowed length for the header's flags.
    NameTooLong {
        context: &'static str,
        max_len: usize,
    },
    /// Null-terminated string was not valid UTF-8.
    InvalidUtf8 { context: &'static str },
    /// An attribute payload declared a size that extends past the end of the buffer.
    AttributeOutOfBounds {
        name: String,
        size: u32,
        remaining: usize,
    },
    /// Header contained more attributes than allowed by the parser safety limit.
    TooManyAttributes,
    /// `chlist` contained more channels than allowed by the parser safety limit.
    TooManyChannels,
    /// Multi-part file contained more header parts than allowed by the parser safety limit.
    TooManyParts,
    /// A `chlist` entry used an unrecognized pixel type code.
    InvalidChannelPixelType { channel: String, pixel_type: i32 },
    /// A known attribute type had an unexpected byte length.
    InvalidAttributeSize {
        name: String,
        expected: usize,
        actual: usize,
    },
    /// `chlist` attribute had trailing bytes after its null terminator.
    InvalidChannelList(&'static str),
}

impl fmt::Display for ExrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof { context } => write!(f, "unexpected EOF while reading {context}"),
            Self::InvalidMagic(magic) => write!(
                f,
                "invalid OpenEXR magic 0x{magic:08x} (expected 0x{EXR_MAGIC:08x})"
            ),
            Self::UnsupportedVersion(v) => {
                write!(
                    f,
                    "unsupported OpenEXR version {v} (expected {EXR_VERSION_2})"
                )
            }
            Self::UnsupportedFlags(flags) => {
                write!(f, "unsupported OpenEXR flags 0x{flags:08x}")
            }
            Self::UnterminatedString { context } => {
                write!(f, "unterminated string while reading {context}")
            }
            Self::NameTooLong { context, max_len } => {
                write!(f, "{context} exceeds maximum length of {max_len} bytes")
            }
            Self::InvalidUtf8 { context } => {
                write!(f, "invalid UTF-8 while reading {context}")
            }
            Self::AttributeOutOfBounds {
                name,
                size,
                remaining,
            } => write!(
                f,
                "attribute '{name}' declares {size} bytes, but only {remaining} bytes remain"
            ),
            Self::TooManyAttributes => {
                write!(
                    f,
                    "header exceeds maximum attribute count ({MAX_ATTRIBUTES_PER_HEADER})"
                )
            }
            Self::TooManyChannels => {
                write!(
                    f,
                    "channel list exceeds maximum channel count ({MAX_CHANNELS})"
                )
            }
            Self::TooManyParts => {
                write!(
                    f,
                    "multi-part file exceeds maximum part count ({MAX_PARTS})"
                )
            }
            Self::InvalidChannelPixelType {
                channel,
                pixel_type,
            } => write!(f, "channel '{channel}' has invalid pixel type {pixel_type}"),
            Self::InvalidAttributeSize {
                name,
                expected,
                actual,
            } => write!(
                f,
                "attribute '{name}' has invalid size {actual} (expected {expected})"
            ),
            Self::InvalidChannelList(msg) => write!(f, "invalid channel list: {msg}"),
        }
    }
}

impl std::error::Error for ExrError {}

/// Decoded version and flag bits from the OpenEXR header preamble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExrVersionFlags {
    /// Raw 32-bit version/flags word.
    pub raw: u32,
    /// File format version number (low byte, typically `2`).
    pub version: u8,
    /// Flag bits with the low version byte masked out.
    pub flags: u32,
    /// Single-part tiled image bit (`0x200`).
    pub is_tiled: bool,
    /// Long attribute/channel names bit (`0x400`).
    pub long_names: bool,
    /// Non-image / deep data bit (`0x800`).
    pub is_deep: bool,
    /// Multi-part file bit (`0x1000`).
    pub is_multipart: bool,
}

impl ExrVersionFlags {
    /// Maximum allowed attribute/channel/type name length for these flags.
    pub fn max_name_len(self) -> usize {
        if self.long_names {
            LONG_NAME_MAX_LEN
        } else {
            SHORT_NAME_MAX_LEN
        }
    }
}

/// OpenEXR channel pixel storage type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExrPixelType {
    /// 32-bit unsigned integer (`0`).
    Uint,
    /// 16-bit IEEE half-float (`1`).
    Half,
    /// 32-bit IEEE float (`2`).
    Float,
}

impl ExrPixelType {
    /// Returns the size in bytes of a single sample of this pixel type.
    pub fn byte_size(self) -> usize {
        match self {
            Self::Uint | Self::Float => 4,
            Self::Half => 2,
        }
    }
}

/// Summary of a single channel entry from the `channels` (`chlist`) attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExrChannel {
    pub name: String,
    pub pixel_type: ExrPixelType,
    pub p_linear: bool,
    pub x_sampling: i32,
    pub y_sampling: i32,
}

/// Inclusive 2D integer bounding box (`box2i`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExrBox2i {
    pub x_min: i32,
    pub y_min: i32,
    pub x_max: i32,
    pub y_max: i32,
}

impl ExrBox2i {
    /// Inclusive pixel width, or `0` if `x_max < x_min`. Uses `i64` to prevent overflow.
    pub fn width(self) -> u64 {
        if self.x_max < self.x_min {
            0
        } else {
            (self.x_max as i64 - self.x_min as i64 + 1) as u64
        }
    }

    /// Inclusive pixel height, or `0` if `y_max < y_min`. Uses `i64` to prevent overflow.
    pub fn height(self) -> u64 {
        if self.y_max < self.y_min {
            0
        } else {
            (self.y_max as i64 - self.y_min as i64 + 1) as u64
        }
    }
}

/// OpenEXR compression algorithm identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExrCompression {
    None,
    Rle,
    Zips,
    Zip,
    Piz,
    Pxr24,
    B44,
    B44a,
    Dwaa,
    Dwab,
    Unknown(u8),
}

impl From<u8> for ExrCompression {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::None,
            1 => Self::Rle,
            2 => Self::Zips,
            3 => Self::Zip,
            4 => Self::Piz,
            5 => Self::Pxr24,
            6 => Self::B44,
            7 => Self::B44a,
            8 => Self::Dwaa,
            9 => Self::Dwab,
            other => Self::Unknown(other),
        }
    }
}

/// OpenEXR scanline ordering identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExrLineOrder {
    IncreasingY,
    DecreasingY,
    RandomY,
    Unknown(u8),
}

impl From<u8> for ExrLineOrder {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::IncreasingY,
            1 => Self::DecreasingY,
            2 => Self::RandomY,
            other => Self::Unknown(other),
        }
    }
}

/// Lightweight summary of a header attribute without retaining its raw payload bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExrAttributeSummary {
    pub name: String,
    pub attr_type: String,
    pub size: u32,
}

/// Parsed summary of a single OpenEXR part header.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExrPartHeader {
    pub attributes: Vec<ExrAttributeSummary>,
    pub channels: Vec<ExrChannel>,
    pub data_window: Option<ExrBox2i>,
    pub display_window: Option<ExrBox2i>,
    pub compression: Option<ExrCompression>,
    pub line_order: Option<ExrLineOrder>,
}

impl ExrPartHeader {
    /// Looks up an attribute summary by exact name.
    pub fn find_attribute(&self, name: &str) -> Option<&ExrAttributeSummary> {
        self.attributes.iter().find(|attr| attr.name == name)
    }
}

/// Top-level summary produced by parsing an OpenEXR file header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExrHeader {
    /// Decoded version byte and header flags.
    pub version: ExrVersionFlags,
    /// Primary (first) header part's attributes.
    pub attributes: Vec<ExrAttributeSummary>,
    /// Primary (first) header part's parsed channels.
    pub channels: Vec<ExrChannel>,
    /// Primary (first) header part's `dataWindow`, if present.
    pub data_window: Option<ExrBox2i>,
    /// Primary (first) header part's `displayWindow`, if present.
    pub display_window: Option<ExrBox2i>,
    /// Primary (first) header part's compression, if present.
    pub compression: Option<ExrCompression>,
    /// Primary (first) header part's line order, if present.
    pub line_order: Option<ExrLineOrder>,
    /// Additional part headers for multi-part files (empty for single-part files).
    pub extra_parts: Vec<ExrPartHeader>,
    /// Total number of bytes consumed from the input slice (offset of the offset table).
    pub header_byte_len: usize,
}

impl ExrHeader {
    /// Returns the total number of header parts parsed (`>= 1`).
    pub fn part_count(&self) -> usize {
        1 + self.extra_parts.len()
    }

    /// Looks up an attribute summary in the primary header by exact name.
    pub fn find_attribute(&self, name: &str) -> Option<&ExrAttributeSummary> {
        self.attributes.iter().find(|attr| attr.name == name)
    }

    /// Convenience helper for `version.is_tiled`.
    pub fn is_tiled(&self) -> bool {
        self.version.is_tiled
    }

    /// Convenience helper for `version.is_deep`.
    pub fn is_deep(&self) -> bool {
        self.version.is_deep
    }

    /// Convenience helper for `version.is_multipart`.
    pub fn is_multipart(&self) -> bool {
        self.version.is_multipart
    }
}

/// Returns `true` if `bytes` begins with the 4-byte OpenEXR magic number.
pub fn is_exr(bytes: &[u8]) -> bool {
    bytes
        .get(0..4)
        .and_then(|s| <[u8; 4]>::try_from(s).ok())
        .map(u32::from_le_bytes)
        == Some(EXR_MAGIC)
}

/// Parses an OpenEXR file header (single-part or multi-part) from the start of `bytes`.
///
/// Only the header section is inspected; pixel data and chunk offset tables are not read.
pub fn parse_exr_header(bytes: &[u8]) -> Result<ExrHeader, ExrError> {
    let mut cursor = ByteCursor::new(bytes);

    let magic = cursor.read_u32_le("magic number")?;
    if magic != EXR_MAGIC {
        return Err(ExrError::InvalidMagic(magic));
    }

    let raw_version = cursor.read_u32_le("version/flags field")?;
    let version = parse_version_flags(raw_version)?;
    let max_name_len = version.max_name_len();

    let first_part = parse_part_header(&mut cursor, max_name_len)?;
    let mut extra_parts = Vec::new();

    if version.is_multipart {
        loop {
            let next = cursor.peek_u8("multi-part terminator")?;
            if next == 0 {
                cursor.read_u8("multi-part terminator")?;
                break;
            }
            if 1 + extra_parts.len() >= MAX_PARTS {
                return Err(ExrError::TooManyParts);
            }
            extra_parts.push(parse_part_header(&mut cursor, max_name_len)?);
        }
    }

    Ok(ExrHeader {
        version,
        attributes: first_part.attributes,
        channels: first_part.channels,
        data_window: first_part.data_window,
        display_window: first_part.display_window,
        compression: first_part.compression,
        line_order: first_part.line_order,
        extra_parts,
        header_byte_len: cursor.offset,
    })
}

fn parse_version_flags(raw: u32) -> Result<ExrVersionFlags, ExrError> {
    let version = (raw & 0x0000_00ff) as u8;
    if version != EXR_VERSION_2 {
        return Err(ExrError::UnsupportedVersion(version));
    }

    let flags = raw & !0x0000_00ff;
    let unknown = flags & !EXR_KNOWN_FLAGS_MASK;
    if unknown != 0 {
        return Err(ExrError::UnsupportedFlags(flags));
    }

    Ok(ExrVersionFlags {
        raw,
        version,
        flags,
        is_tiled: (flags & EXR_FLAG_TILED) != 0,
        long_names: (flags & EXR_FLAG_LONG_NAMES) != 0,
        is_deep: (flags & EXR_FLAG_DEEP) != 0,
        is_multipart: (flags & EXR_FLAG_MULTI_PART) != 0,
    })
}

fn parse_part_header(
    cursor: &mut ByteCursor<'_>,
    max_name_len: usize,
) -> Result<ExrPartHeader, ExrError> {
    let mut part = ExrPartHeader::default();

    loop {
        let first = cursor.peek_u8("attribute name")?;
        if first == 0 {
            cursor.read_u8("header terminator")?;
            break;
        }

        if part.attributes.len() >= MAX_ATTRIBUTES_PER_HEADER {
            return Err(ExrError::TooManyAttributes);
        }

        let name = cursor.read_cstring("attribute name", max_name_len)?;
        let attr_type = cursor.read_cstring("attribute type", max_name_len)?;
        let size = cursor.read_u32_le("attribute size")?;

        let size_usize = usize::try_from(size).map_err(|_| ExrError::AttributeOutOfBounds {
            name: name.clone(),
            size,
            remaining: cursor.remaining(),
        })?;
        let payload =
            cursor
                .read_bytes(size_usize)
                .ok_or_else(|| ExrError::AttributeOutOfBounds {
                    name: name.clone(),
                    size,
                    remaining: cursor.remaining(),
                })?;

        match (name.as_str(), attr_type.as_str()) {
            ("channels", "chlist") => {
                part.channels = parse_chlist(payload, max_name_len)?;
            }
            ("dataWindow", "box2i") => {
                part.data_window = Some(parse_box2i(&name, payload)?);
            }
            ("displayWindow", "box2i") => {
                part.display_window = Some(parse_box2i(&name, payload)?);
            }
            ("compression", "compression") => {
                if payload.len() != 1 {
                    return Err(ExrError::InvalidAttributeSize {
                        name,
                        expected: 1,
                        actual: payload.len(),
                    });
                }
                part.compression = Some(ExrCompression::from(payload[0]));
            }
            ("lineOrder", "lineOrder") => {
                if payload.len() != 1 {
                    return Err(ExrError::InvalidAttributeSize {
                        name,
                        expected: 1,
                        actual: payload.len(),
                    });
                }
                part.line_order = Some(ExrLineOrder::from(payload[0]));
            }
            _ => {}
        }

        part.attributes.push(ExrAttributeSummary {
            name,
            attr_type,
            size,
        });
    }

    Ok(part)
}

fn parse_chlist(payload: &[u8], max_name_len: usize) -> Result<Vec<ExrChannel>, ExrError> {
    let mut cursor = ByteCursor::new(payload);
    let mut channels = Vec::new();

    loop {
        let first = cursor.peek_u8("channel name")?;
        if first == 0 {
            cursor.read_u8("channel list terminator")?;
            break;
        }

        if channels.len() >= MAX_CHANNELS {
            return Err(ExrError::TooManyChannels);
        }

        let name = cursor.read_cstring("channel name", max_name_len)?;
        let pixel_type_raw = cursor.read_i32_le("channel pixel type")?;
        let pixel_type = match pixel_type_raw {
            0 => ExrPixelType::Uint,
            1 => ExrPixelType::Half,
            2 => ExrPixelType::Float,
            other => {
                return Err(ExrError::InvalidChannelPixelType {
                    channel: name,
                    pixel_type: other,
                });
            }
        };
        let p_linear = cursor.read_u8("channel pLinear")? != 0;
        let _reserved = cursor.read_bytes(3).ok_or(ExrError::UnexpectedEof {
            context: "channel reserved bytes",
        })?;
        let x_sampling = cursor.read_i32_le("channel xSampling")?;
        let y_sampling = cursor.read_i32_le("channel ySampling")?;

        channels.push(ExrChannel {
            name,
            pixel_type,
            p_linear,
            x_sampling,
            y_sampling,
        });
    }

    if cursor.remaining() != 0 {
        return Err(ExrError::InvalidChannelList(
            "unexpected trailing bytes after terminator",
        ));
    }

    Ok(channels)
}

fn parse_box2i(name: &str, payload: &[u8]) -> Result<ExrBox2i, ExrError> {
    if payload.len() != 16 {
        return Err(ExrError::InvalidAttributeSize {
            name: name.to_string(),
            expected: 16,
            actual: payload.len(),
        });
    }
    let mut cursor = ByteCursor::new(payload);
    Ok(ExrBox2i {
        x_min: cursor.read_i32_le("box2i x_min")?,
        y_min: cursor.read_i32_le("box2i y_min")?,
        x_max: cursor.read_i32_le("box2i x_max")?,
        y_max: cursor.read_i32_le("box2i y_max")?,
    })
}

struct ByteCursor<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.offset)
    }

    fn peek_u8(&self, context: &'static str) -> Result<u8, ExrError> {
        self.data
            .get(self.offset)
            .copied()
            .ok_or(ExrError::UnexpectedEof { context })
    }

    fn read_u8(&mut self, context: &'static str) -> Result<u8, ExrError> {
        let b = self.peek_u8(context)?;
        self.offset += 1;
        Ok(b)
    }

    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(len)?;
        let slice = self.data.get(self.offset..end)?;
        self.offset = end;
        Some(slice)
    }

    fn read_u32_le(&mut self, context: &'static str) -> Result<u32, ExrError> {
        let bytes = self
            .read_bytes(4)
            .ok_or(ExrError::UnexpectedEof { context })?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i32_le(&mut self, context: &'static str) -> Result<i32, ExrError> {
        let bytes = self
            .read_bytes(4)
            .ok_or(ExrError::UnexpectedEof { context })?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_cstring(&mut self, context: &'static str, max_len: usize) -> Result<String, ExrError> {
        let start = self.offset;
        let rest = self
            .data
            .get(start..)
            .ok_or(ExrError::UnexpectedEof { context })?;
        let nul_pos = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(ExrError::UnterminatedString { context })?;
        if nul_pos > max_len {
            return Err(ExrError::NameTooLong { context, max_len });
        }
        let raw = &rest[..nul_pos];
        let s = std::str::from_utf8(raw)
            .map_err(|_| ExrError::InvalidUtf8 { context })?
            .to_string();
        self.offset = start + nul_pos + 1;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_cstr(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(s.as_bytes());
        buf.push(0);
    }

    fn push_attr(buf: &mut Vec<u8>, name: &str, attr_type: &str, value: &[u8]) {
        push_cstr(buf, name);
        push_cstr(buf, attr_type);
        buf.extend_from_slice(&(value.len() as u32).to_le_bytes());
        buf.extend_from_slice(value);
    }

    fn encode_chlist(channels: &[(&str, i32, u8, i32, i32)]) -> Vec<u8> {
        let mut out = Vec::new();
        for &(name, pixel_type, p_linear, xs, ys) in channels {
            push_cstr(&mut out, name);
            out.extend_from_slice(&pixel_type.to_le_bytes());
            out.push(p_linear);
            out.extend_from_slice(&[0, 0, 0]);
            out.extend_from_slice(&xs.to_le_bytes());
            out.extend_from_slice(&ys.to_le_bytes());
        }
        out.push(0);
        out
    }

    fn encode_box2i(x_min: i32, y_min: i32, x_max: i32, y_max: i32) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&x_min.to_le_bytes());
        out[4..8].copy_from_slice(&y_min.to_le_bytes());
        out[8..12].copy_from_slice(&x_max.to_le_bytes());
        out[12..16].copy_from_slice(&y_max.to_le_bytes());
        out
    }

    fn build_minimal_exr(flags: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        buf.extend_from_slice(&((EXR_VERSION_2 as u32) | flags).to_le_bytes());

        let chlist = encode_chlist(&[
            ("B", 1, 0, 1, 1),
            ("G", 1, 0, 1, 1),
            ("R", 1, 0, 1, 1),
            ("Z", 2, 1, 1, 1),
        ]);
        push_attr(&mut buf, "channels", "chlist", &chlist);
        push_attr(&mut buf, "compression", "compression", &[3]); // Zip
        let win = encode_box2i(0, 0, 1919, 1079);
        push_attr(&mut buf, "dataWindow", "box2i", &win);
        push_attr(&mut buf, "displayWindow", "box2i", &win);
        push_attr(&mut buf, "lineOrder", "lineOrder", &[0]); // IncreasingY
        buf.push(0);
        buf
    }

    #[test]
    fn parses_valid_scanline_header() {
        let bytes = build_minimal_exr(0);
        assert!(is_exr(&bytes));

        let header = parse_exr_header(&bytes).expect("header should parse");
        assert_eq!(header.version.version, 2);
        assert!(!header.is_tiled());
        assert!(!header.is_deep());
        assert!(!header.is_multipart());
        assert_eq!(header.part_count(), 1);
        assert_eq!(header.header_byte_len, bytes.len());
        assert_eq!(header.attributes.len(), 5);
        assert_eq!(header.compression, Some(ExrCompression::Zip));
        assert_eq!(header.line_order, Some(ExrLineOrder::IncreasingY));

        let dw = header.data_window.expect("dataWindow present");
        assert_eq!(dw.width(), 1920);
        assert_eq!(dw.height(), 1080);

        assert_eq!(header.channels.len(), 4);
        assert_eq!(header.channels[0].name, "B");
        assert_eq!(header.channels[0].pixel_type, ExrPixelType::Half);
        assert!(!header.channels[0].p_linear);
        assert_eq!(header.channels[3].name, "Z");
        assert_eq!(header.channels[3].pixel_type, ExrPixelType::Float);
        assert!(header.channels[3].p_linear);
    }

    #[test]
    fn parses_tiled_deep_and_long_names_flags() {
        let flags = EXR_FLAG_TILED | EXR_FLAG_DEEP | EXR_FLAG_LONG_NAMES;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&((EXR_VERSION_2 as u32) | flags).to_le_bytes());

        let long_name = "a".repeat(48);
        push_attr(&mut bytes, &long_name, "string", b"hello");
        bytes.push(0);

        let header = parse_exr_header(&bytes).expect("long-name header should parse");
        assert!(header.is_tiled());
        assert!(header.is_deep());
        assert!(header.version.long_names);
        assert!(!header.is_multipart());
        assert_eq!(header.find_attribute(&long_name).map(|a| a.size), Some(5));
    }

    #[test]
    fn rejects_long_name_without_flag() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&(EXR_VERSION_2 as u32).to_le_bytes());
        let long_name = "x".repeat(32);
        push_attr(&mut bytes, &long_name, "string", b"ok");
        bytes.push(0);

        let err = parse_exr_header(&bytes).unwrap_err();
        assert_eq!(
            err,
            ExrError::NameTooLong {
                context: "attribute name",
                max_len: SHORT_NAME_MAX_LEN,
            }
        );
    }

    #[test]
    fn parses_multipart_header() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bytes.extend_from_slice(&((EXR_VERSION_2 as u32) | EXR_FLAG_MULTI_PART).to_le_bytes());

        // Part 0
        push_attr(&mut bytes, "name", "string", b"beauty");
        bytes.push(0);
        // Part 1
        push_attr(&mut bytes, "name", "string", b"depth");
        push_attr(&mut bytes, "compression", "compression", &[0]);
        bytes.push(0);
        // End of multi-part headers
        bytes.push(0);

        let header = parse_exr_header(&bytes).expect("multipart header should parse");
        assert!(header.is_multipart());
        assert_eq!(header.part_count(), 2);
        assert_eq!(
            header.extra_parts[0].compression,
            Some(ExrCompression::None)
        );
        assert_eq!(header.header_byte_len, bytes.len());
    }

    #[test]
    fn rejects_invalid_magic_and_version_and_flags() {
        assert!(!is_exr(b"PNG\r"));
        assert!(matches!(
            parse_exr_header(b"\x89PNG\r\n\x1a\n"),
            Err(ExrError::InvalidMagic(_))
        ));

        let mut bad_ver = Vec::new();
        bad_ver.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bad_ver.extend_from_slice(&9u32.to_le_bytes());
        assert_eq!(
            parse_exr_header(&bad_ver).unwrap_err(),
            ExrError::UnsupportedVersion(9)
        );

        let mut bad_flags = Vec::new();
        bad_flags.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bad_flags.extend_from_slice(&((EXR_VERSION_2 as u32) | 0x0002_0000).to_le_bytes());
        assert_eq!(
            parse_exr_header(&bad_flags).unwrap_err(),
            ExrError::UnsupportedFlags(0x0002_0000)
        );
    }

    #[test]
    fn rejects_truncated_inputs_cleanly() {
        let valid = build_minimal_exr(0);
        for len in 0..valid.len() {
            let err = parse_exr_header(&valid[..len]);
            assert!(err.is_err(), "truncated length {len} must fail");
        }
    }

    #[test]
    fn rejects_invalid_channel_pixel_type_and_bad_box_size() {
        let mut bad_ch = Vec::new();
        bad_ch.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bad_ch.extend_from_slice(&(EXR_VERSION_2 as u32).to_le_bytes());
        let chlist = encode_chlist(&[("A", 99, 0, 1, 1)]);
        push_attr(&mut bad_ch, "channels", "chlist", &chlist);
        bad_ch.push(0);
        assert_eq!(
            parse_exr_header(&bad_ch).unwrap_err(),
            ExrError::InvalidChannelPixelType {
                channel: "A".to_string(),
                pixel_type: 99,
            }
        );

        let mut bad_box = Vec::new();
        bad_box.extend_from_slice(&EXR_MAGIC.to_le_bytes());
        bad_box.extend_from_slice(&(EXR_VERSION_2 as u32).to_le_bytes());
        push_attr(&mut bad_box, "dataWindow", "box2i", &[0u8; 8]);
        bad_box.push(0);
        assert_eq!(
            parse_exr_header(&bad_box).unwrap_err(),
            ExrError::InvalidAttributeSize {
                name: "dataWindow".to_string(),
                expected: 16,
                actual: 8,
            }
        );
    }

    #[test]
    fn box2i_handles_inverted_and_extreme_bounds() {
        let inverted = ExrBox2i {
            x_min: 10,
            y_min: 20,
            x_max: 5,
            y_max: 19,
        };
        assert_eq!(inverted.width(), 0);
        assert_eq!(inverted.height(), 0);

        let extreme = ExrBox2i {
            x_min: i32::MIN,
            y_min: 0,
            x_max: i32::MAX,
            y_max: 0,
        };
        assert_eq!(extreme.width(), (u32::MAX as u64) + 1);
        assert_eq!(extreme.height(), 1);
    }
}
