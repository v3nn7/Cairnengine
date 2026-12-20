//! Standalone game export bundler (`.pak` archive builder, reader, and verifier).
//!
//! Provides:
//! - Safe asset path normalization and classification.
//! - Transitive asset dependency closure with deterministic ordering and cycle handling.
//! - Deterministic binary `.pak` writer/reader with aligned payloads and a JSON table of contents.
//! - FNV-1a 64-bit integrity verification at entry, TOC, and archive granularity.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Magic header identifying a Cairn `.pak` archive.
pub const PAK_MAGIC: [u8; 8] = *b"CAIRNPAK";

/// Current binary format version for `.pak` archives.
pub const PAK_VERSION: u32 = 1;

/// Fixed byte size of the serialized [`PakHeader`].
pub const PAK_HEADER_SIZE: usize = 56;

/// Default payload alignment in bytes.
pub const DEFAULT_ALIGNMENT: u64 = 16;

/// Default flags value (reserved for future compression/encryption bits).
pub const PAK_FLAG_NONE: u32 = 0;

/// FNV-1a 64-bit offset basis.
pub const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a 64-bit prime multiplier.
pub const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Computes the 64-bit FNV-1a checksum of a byte slice.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hasher = Fnv1a64Hasher::new();
    hasher.update(bytes);
    hasher.finish()
}

/// Computes the 64-bit FNV-1a checksum of a UTF-8 string slice.
#[must_use]
pub fn fnv1a_64_str(s: &str) -> u64 {
    fnv1a_64(s.as_bytes())
}

/// Streaming 64-bit FNV-1a hasher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fnv1a64Hasher {
    state: u64,
}

impl Default for Fnv1a64Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv1a64Hasher {
    /// Creates a new hasher initialized to [`FNV1A_64_OFFSET_BASIS`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: FNV1A_64_OFFSET_BASIS,
        }
    }

    /// Feeds bytes into the running hash.
    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state ^= u64::from(byte);
            self.state = self.state.wrapping_mul(FNV1A_64_PRIME);
        }
    }

    /// Finalizes and returns the 64-bit digest.
    #[must_use]
    pub const fn finish(self) -> u64 {
        self.state
    }
}

/// Errors produced by asset normalization, dependency resolution, or `.pak` I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PakError {
    /// Asset path is empty, absolute, contains a Windows drive prefix, or escapes root.
    InvalidPath(String),
    /// Alignment is zero or not a power of two.
    InvalidAlignment(u64),
    /// Archive header magic bytes do not match [`PAK_MAGIC`].
    InvalidMagic([u8; 8]),
    /// Archive format version is unsupported by this reader.
    UnsupportedVersion(u32),
    /// Archive buffer ended before the expected byte count.
    TruncatedArchive { expected: usize, actual: usize },
    /// An entry or TOC byte range falls outside the archive buffer.
    OutOfBounds {
        label: String,
        offset: u64,
        size: u64,
        archive_len: usize,
    },
    /// Two archive regions (header, TOC, or entries) overlap illegally.
    OverlappingRegion { first: String, second: String },
    /// Table-of-contents FNV-1a checksum mismatch.
    TocChecksumMismatch { expected: u64, actual: u64 },
    /// Whole-archive payload+TOC FNV-1a checksum mismatch.
    ArchiveChecksumMismatch { expected: u64, actual: u64 },
    /// Single-entry payload FNV-1a checksum mismatch.
    EntryChecksumMismatch {
        path: String,
        expected: u64,
        actual: u64,
    },
    /// Requested asset entry does not exist in the archive.
    EntryNotFound(String),
    /// A required dependency is missing from the dependency graph or staged builder.
    MissingDependency { asset: String, dependency: String },
    /// Duplicate normalized asset path was encountered.
    DuplicateEntry(String),
    /// TOC JSON serialization or deserialization failed.
    Serialization(String),
    /// Filesystem or writer I/O failed.
    Io(String),
}

impl fmt::Display for PakError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath(p) => write!(f, "invalid asset path: {p:?}"),
            Self::InvalidAlignment(a) => {
                write!(f, "invalid alignment {a}: must be a non-zero power of two")
            }
            Self::InvalidMagic(m) => write!(f, "invalid pak magic bytes: {m:?}"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported pak version: {v}"),
            Self::TruncatedArchive { expected, actual } => {
                write!(
                    f,
                    "truncated pak archive: expected >= {expected} bytes, got {actual}"
                )
            }
            Self::OutOfBounds {
                label,
                offset,
                size,
                archive_len,
            } => write!(
                f,
                "pak region {label:?} ({offset}+{size}) exceeds archive length {archive_len}"
            ),
            Self::OverlappingRegion { first, second } => {
                write!(f, "pak regions overlap: {first:?} and {second:?}")
            }
            Self::TocChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "pak TOC checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
                )
            }
            Self::ArchiveChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "pak archive checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
                )
            }
            Self::EntryChecksumMismatch {
                path,
                expected,
                actual,
            } => write!(
                f,
                "pak entry {path:?} checksum mismatch: expected {expected:#018x}, got {actual:#018x}"
            ),
            Self::EntryNotFound(p) => write!(f, "pak entry not found: {p:?}"),
            Self::MissingDependency { asset, dependency } => {
                write!(f, "asset {asset:?} depends on missing asset {dependency:?}")
            }
            Self::DuplicateEntry(p) => write!(f, "duplicate pak entry: {p:?}"),
            Self::Serialization(msg) => write!(f, "pak serialization error: {msg}"),
            Self::Io(msg) => write!(f, "pak I/O error: {msg}"),
        }
    }
}

impl std::error::Error for PakError {}

impl From<io::Error> for PakError {
    fn from(err: io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// High-level asset category inferred from file extension or provided explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AssetKind {
    Scene,
    Mesh,
    Texture,
    Material,
    Shader,
    Audio,
    Script,
    Font,
    Prefab,
    Config,
    Data,
    Unknown,
}

impl AssetKind {
    /// Classifies an asset from its path extension (case-insensitive).
    #[must_use]
    pub fn from_path(path: &str) -> Self {
        let ext = path
            .rsplit('.')
            .next()
            .filter(|_| path.contains('.'))
            .map(str::to_ascii_lowercase);

        match ext.as_deref() {
            Some("scene" | "lvl" | "map") => Self::Scene,
            Some("obj" | "gltf" | "glb" | "fbx" | "mesh") => Self::Mesh,
            Some("png" | "jpg" | "jpeg" | "tga" | "bmp" | "webp" | "dds" | "ktx2") => Self::Texture,
            Some("mat" | "mtl" | "material") => Self::Material,
            Some("wgsl" | "glsl" | "hlsl" | "vert" | "frag" | "comp" | "spv") => Self::Shader,
            Some("wav" | "ogg" | "mp3" | "flac") => Self::Audio,
            Some("lua" | "rhai" | "wasm" | "script") => Self::Script,
            Some("ttf" | "otf" | "woff" | "woff2") => Self::Font,
            Some("prefab") => Self::Prefab,
            Some("toml" | "yaml" | "yml" | "ini" | "cfg" | "ron") => Self::Config,
            Some("json" | "bin" | "dat" | "txt") => Self::Data,
            _ => Self::Unknown,
        }
    }
}

/// Normalizes an asset path into a canonical forward-slash relative path.
///
/// - Converts `\` to `/`.
/// - Strips leading `./` and redundant `/` separators.
/// - Resolves internal `.` and `..` segments.
/// - Rejects empty paths, Windows drive prefixes (e.g. `C:`), and `..` escaping the root.
pub fn normalize_asset_path(raw: &str) -> Result<String, PakError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PakError::InvalidPath(raw.to_string()));
    }

    let replaced = trimmed.replace('\\', "/");

    // Reject Windows drive prefixes like "C:/foo" or "C:foo".
    let bytes = replaced.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PakError::InvalidPath(raw.to_string()));
    }

    let mut segments: Vec<&str> = Vec::new();
    for part in replaced.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if segments.pop().is_none() {
                    return Err(PakError::InvalidPath(raw.to_string()));
                }
            }
            seg => segments.push(seg),
        }
    }

    if segments.is_empty() {
        return Err(PakError::InvalidPath(raw.to_string()));
    }

    Ok(segments.join("/"))
}

/// Entry describing a single asset node in a [`DependencyGraph`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetDependencyEntry {
    pub path: String,
    pub kind: AssetKind,
    pub dependencies: Vec<String>,
    pub metadata: BTreeMap<String, String>,
}

/// Output of computing a transitive asset dependency closure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosureReport {
    /// Normalized, sorted root asset paths requested for export.
    pub roots: Vec<String>,
    /// All reachable assets present in the graph, sorted deterministically.
    pub included: Vec<String>,
    /// Referenced asset paths not found in the graph, sorted deterministically.
    pub missing: Vec<String>,
}

/// Directed asset dependency graph supporting deterministic transitive closure resolution.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DependencyGraph {
    nodes: BTreeMap<String, AssetDependencyEntry>,
}

impl DependencyGraph {
    /// Creates an empty dependency graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the number of registered assets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if no assets are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Inserts or replaces an asset entry after normalizing its path and dependency list.
    pub fn insert(&mut self, mut entry: AssetDependencyEntry) -> Result<(), PakError> {
        let path = normalize_asset_path(&entry.path)?;
        let mut deps = BTreeSet::new();
        for dep in &entry.dependencies {
            deps.insert(normalize_asset_path(dep)?);
        }
        entry.path = path.clone();
        entry.dependencies = deps.into_iter().collect();
        self.nodes.insert(path, entry);
        Ok(())
    }

    /// Convenience helper to register an asset path and its direct dependencies.
    pub fn register_path(&mut self, path: &str, dependencies: &[&str]) -> Result<(), PakError> {
        let normalized = normalize_asset_path(path)?;
        let kind = AssetKind::from_path(&normalized);
        let deps = dependencies.iter().map(|s| (*s).to_string()).collect();
        self.insert(AssetDependencyEntry {
            path: normalized,
            kind,
            dependencies: deps,
            metadata: BTreeMap::new(),
        })
    }

    /// Looks up a registered asset by path (normalizing before lookup).
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&AssetDependencyEntry> {
        let normalized = normalize_asset_path(path).ok()?;
        self.nodes.get(&normalized)
    }

    /// Computes the deterministic transitive dependency closure starting from `roots`.
    ///
    /// Cycles are handled safely by tracking visited nodes. Unregistered roots and
    /// unresolved dependencies are reported in [`ClosureReport::missing`].
    pub fn closure<S: AsRef<str>>(&self, roots: &[S]) -> Result<ClosureReport, PakError> {
        let mut root_set = BTreeSet::new();
        for root in roots {
            root_set.insert(normalize_asset_path(root.as_ref())?);
        }

        let mut queue: VecDeque<String> = root_set.iter().cloned().collect();
        let mut visited: BTreeSet<String> = root_set.clone();
        let mut included = BTreeSet::new();
        let mut missing = BTreeSet::new();

        while let Some(current) = queue.pop_front() {
            if let Some(node) = self.nodes.get(&current) {
                included.insert(current);
                for dep in &node.dependencies {
                    if visited.insert(dep.clone()) {
                        queue.push_back(dep.clone());
                    }
                }
            } else {
                missing.insert(current);
            }
        }

        Ok(ClosureReport {
            roots: root_set.into_iter().collect(),
            included: included.into_iter().collect(),
            missing: missing.into_iter().collect(),
        })
    }

    /// Computes the transitive closure and fails if any root or dependency is missing.
    pub fn strict_closure<S: AsRef<str>>(&self, roots: &[S]) -> Result<Vec<String>, PakError> {
        let report = self.closure(roots)?;
        if let Some(first_missing) = report.missing.first() {
            let referrer = self
                .find_referrer(first_missing)
                .unwrap_or_else(|| "<root>".to_string());
            return Err(PakError::MissingDependency {
                asset: referrer,
                dependency: first_missing.clone(),
            });
        }
        Ok(report.included)
    }

    fn find_referrer(&self, target: &str) -> Option<String> {
        self.nodes
            .values()
            .find(|node| node.dependencies.iter().any(|d| d == target))
            .map(|node| node.path.clone())
    }
}

/// Fixed-size binary header at the start of every `.pak` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PakHeader {
    pub magic: [u8; 8],
    pub version: u32,
    pub flags: u32,
    pub entry_count: u32,
    pub reserved: u32,
    pub toc_offset: u64,
    pub toc_length: u64,
    pub toc_checksum: u64,
    pub archive_checksum: u64,
}

impl PakHeader {
    /// Encodes the header into a fixed 56-byte little-endian buffer.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; PAK_HEADER_SIZE] {
        let mut buf = [0u8; PAK_HEADER_SIZE];
        buf[0..8].copy_from_slice(&self.magic);
        buf[8..12].copy_from_slice(&self.version.to_le_bytes());
        buf[12..16].copy_from_slice(&self.flags.to_le_bytes());
        buf[16..20].copy_from_slice(&self.entry_count.to_le_bytes());
        buf[20..24].copy_from_slice(&self.reserved.to_le_bytes());
        buf[24..32].copy_from_slice(&self.toc_offset.to_le_bytes());
        buf[32..40].copy_from_slice(&self.toc_length.to_le_bytes());
        buf[40..48].copy_from_slice(&self.toc_checksum.to_le_bytes());
        buf[48..56].copy_from_slice(&self.archive_checksum.to_le_bytes());
        buf
    }

    /// Decodes a header from the beginning of a byte slice and checks magic/version.
    pub fn from_bytes(data: &[u8]) -> Result<Self, PakError> {
        if data.len() < PAK_HEADER_SIZE {
            return Err(PakError::TruncatedArchive {
                expected: PAK_HEADER_SIZE,
                actual: data.len(),
            });
        }

        let magic: [u8; 8] = data[0..8]
            .try_into()
            .map_err(|_| PakError::TruncatedArchive {
                expected: 8,
                actual: data.len(),
            })?;
        if magic != PAK_MAGIC {
            return Err(PakError::InvalidMagic(magic));
        }

        let version = read_u32_le(data, 8);
        if version != PAK_VERSION {
            return Err(PakError::UnsupportedVersion(version));
        }

        Ok(Self {
            magic,
            version,
            flags: read_u32_le(data, 12),
            entry_count: read_u32_le(data, 16),
            reserved: read_u32_le(data, 20),
            toc_offset: read_u64_le(data, 24),
            toc_length: read_u64_le(data, 32),
            toc_checksum: read_u64_le(data, 40),
            archive_checksum: read_u64_le(data, 48),
        })
    }
}

fn read_u32_le(data: &[u8], start: usize) -> u32 {
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&data[start..start + 4]);
    u32::from_le_bytes(bytes)
}

fn read_u64_le(data: &[u8], start: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[start..start + 8]);
    u64::from_le_bytes(bytes)
}

/// Metadata for a single packed asset inside a [`PakToc`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PakTocEntry {
    pub path: String,
    pub kind: AssetKind,
    pub offset: u64,
    pub size: u64,
    pub checksum: u64,
    pub dependencies: Vec<String>,
}

/// Serialized JSON table of contents stored at the end of a `.pak` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PakToc {
    pub version: u32,
    pub alignment: u64,
    pub build_label: Option<String>,
    pub entries: Vec<PakTocEntry>,
}

impl PakToc {
    /// Finds an entry by normalized path using binary search.
    #[must_use]
    pub fn find(&self, path: &str) -> Option<&PakTocEntry> {
        let normalized = normalize_asset_path(path).ok()?;
        let idx = self
            .entries
            .binary_search_by(|e| e.path.as_str().cmp(normalized.as_str()))
            .ok()?;
        self.entries.get(idx)
    }
}

/// Summary returned after writing a `.pak` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PakManifest {
    pub entry_count: usize,
    pub total_payload_bytes: u64,
    pub total_archive_bytes: u64,
    pub toc_checksum: u64,
    pub archive_checksum: u64,
    pub entries: Vec<String>,
}

/// Details of a single entry whose FNV-1a checksum did not match its TOC record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecksumMismatch {
    pub path: String,
    pub expected: u64,
    pub actual: u64,
}

/// Diagnostic result returned by [`PakReader::verify_all`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationReport {
    pub ok: bool,
    pub checked_entries: usize,
    pub archive_checksum_ok: bool,
    pub toc_checksum_ok: bool,
    pub corrupted_entries: Vec<ChecksumMismatch>,
}

#[derive(Debug, Clone)]
struct StagedAsset {
    kind: AssetKind,
    bytes: Vec<u8>,
    dependencies: Vec<String>,
}

/// Deterministic `.pak` archive builder.
///
/// Assets are stored in a [`BTreeMap`] keyed by normalized path so output bytes
/// are independent of insertion order.
#[derive(Debug, Clone)]
pub struct PakBuilder {
    alignment: u64,
    build_label: Option<String>,
    assets: BTreeMap<String, StagedAsset>,
}

impl Default for PakBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PakBuilder {
    /// Creates an empty builder using [`DEFAULT_ALIGNMENT`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            alignment: DEFAULT_ALIGNMENT,
            build_label: None,
            assets: BTreeMap::new(),
        }
    }

    /// Sets payload byte alignment (must be a non-zero power of two).
    pub fn with_alignment(mut self, alignment: u64) -> Result<Self, PakError> {
        if alignment == 0 || !alignment.is_power_of_two() {
            return Err(PakError::InvalidAlignment(alignment));
        }
        self.alignment = alignment;
        Ok(self)
    }

    /// Sets an optional deterministic build label stored in the TOC.
    #[must_use]
    pub fn with_build_label(mut self, label: impl Into<String>) -> Self {
        self.build_label = Some(label.into());
        self
    }

    /// Returns the number of staged assets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Returns `true` if no assets are staged.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }

    /// Stages raw bytes at `path`, inferring [`AssetKind`] from the extension.
    pub fn add_bytes(
        &mut self,
        path: impl AsRef<str>,
        bytes: Vec<u8>,
    ) -> Result<&mut Self, PakError> {
        let normalized = normalize_asset_path(path.as_ref())?;
        let kind = AssetKind::from_path(&normalized);
        self.add_asset(normalized, kind, bytes, Vec::new())
    }

    /// Stages an asset with explicit kind and direct dependencies.
    pub fn add_asset(
        &mut self,
        path: impl AsRef<str>,
        kind: AssetKind,
        bytes: Vec<u8>,
        dependencies: Vec<String>,
    ) -> Result<&mut Self, PakError> {
        let normalized = normalize_asset_path(path.as_ref())?;
        if self.assets.contains_key(&normalized) {
            return Err(PakError::DuplicateEntry(normalized));
        }

        let mut dep_set = BTreeSet::new();
        for dep in dependencies {
            dep_set.insert(normalize_asset_path(&dep)?);
        }

        self.assets.insert(
            normalized,
            StagedAsset {
                kind,
                bytes,
                dependencies: dep_set.into_iter().collect(),
            },
        );
        Ok(self)
    }

    /// Serializes all staged assets into a deterministic `.pak` byte buffer.
    pub fn build_bytes(&self) -> Result<Vec<u8>, PakError> {
        let paths: Vec<&String> = self.assets.keys().collect();
        let (bytes, _) = self.build_subset(&paths)?;
        Ok(bytes)
    }

    /// Builds a deterministic `.pak` containing only assets in the transitive closure
    /// of `roots` resolved through `graph`.
    pub fn build_from_closure<S: AsRef<str>>(
        &self,
        graph: &DependencyGraph,
        roots: &[S],
        strict: bool,
    ) -> Result<(Vec<u8>, ClosureReport), PakError> {
        let report = graph.closure(roots)?;
        if strict && let Some(first_missing) = report.missing.first() {
            let referrer = graph
                .find_referrer(first_missing)
                .unwrap_or_else(|| "<root>".to_string());
            return Err(PakError::MissingDependency {
                asset: referrer,
                dependency: first_missing.clone(),
            });
        }

        let mut selected = Vec::with_capacity(report.included.len());
        for path in &report.included {
            if self.assets.contains_key(path) {
                selected.push(path);
            } else if strict {
                return Err(PakError::EntryNotFound(path.clone()));
            }
        }

        let (bytes, _) = self.build_subset(&selected)?;
        Ok((bytes, report))
    }

    /// Writes the deterministic `.pak` archive to any [`Write`] sink.
    pub fn write_to<W: Write>(&self, writer: &mut W) -> Result<PakManifest, PakError> {
        let paths: Vec<&String> = self.assets.keys().collect();
        let (bytes, manifest) = self.build_subset(&paths)?;
        writer.write_all(&bytes)?;
        Ok(manifest)
    }

    /// Writes the deterministic `.pak` archive to a file on disk.
    pub fn write_to_file(&self, path: impl AsRef<Path>) -> Result<PakManifest, PakError> {
        let paths: Vec<&String> = self.assets.keys().collect();
        let (bytes, manifest) = self.build_subset(&paths)?;
        fs::write(path, &bytes)?;
        Ok(manifest)
    }

    fn build_subset(&self, ordered_paths: &[&String]) -> Result<(Vec<u8>, PakManifest), PakError> {
        let entry_count = u32::try_from(ordered_paths.len())
            .map_err(|_| PakError::Serialization("entry count exceeds u32::MAX".to_string()))?;

        let mut body = Vec::new();
        let mut toc_entries = Vec::with_capacity(ordered_paths.len());
        let mut total_payload_bytes: u64 = 0;

        for path in ordered_paths {
            let asset = self
                .assets
                .get(*path)
                .ok_or_else(|| PakError::EntryNotFound((*path).clone()))?;

            let abs_offset = (PAK_HEADER_SIZE as u64)
                .checked_add(body.len() as u64)
                .ok_or_else(|| PakError::Serialization("archive offset overflow".to_string()))?;
            let aligned_offset = align_up(abs_offset, self.alignment)?;
            let pad = aligned_offset - abs_offset;
            if pad > 0 {
                let pad_usize = usize::try_from(pad)
                    .map_err(|_| PakError::Serialization("padding size overflow".to_string()))?;
                body.resize(body.len() + pad_usize, 0u8);
            }

            let size = asset.bytes.len() as u64;
            let checksum = fnv1a_64(&asset.bytes);
            body.extend_from_slice(&asset.bytes);
            total_payload_bytes = total_payload_bytes
                .checked_add(size)
                .ok_or_else(|| PakError::Serialization("payload size overflow".to_string()))?;

            toc_entries.push(PakTocEntry {
                path: (*path).clone(),
                kind: asset.kind,
                offset: aligned_offset,
                size,
                checksum,
                dependencies: asset.dependencies.clone(),
            });
        }

        let toc = PakToc {
            version: PAK_VERSION,
            alignment: self.alignment,
            build_label: self.build_label.clone(),
            entries: toc_entries,
        };
        let toc_bytes =
            serde_json::to_vec(&toc).map_err(|e| PakError::Serialization(e.to_string()))?;
        let toc_offset = (PAK_HEADER_SIZE as u64)
            .checked_add(body.len() as u64)
            .ok_or_else(|| PakError::Serialization("TOC offset overflow".to_string()))?;
        let toc_length = toc_bytes.len() as u64;
        let toc_checksum = fnv1a_64(&toc_bytes);

        body.extend_from_slice(&toc_bytes);
        let archive_checksum = fnv1a_64(&body);

        let header = PakHeader {
            magic: PAK_MAGIC,
            version: PAK_VERSION,
            flags: PAK_FLAG_NONE,
            entry_count,
            reserved: 0,
            toc_offset,
            toc_length,
            toc_checksum,
            archive_checksum,
        };

        let mut archive = Vec::with_capacity(PAK_HEADER_SIZE + body.len());
        archive.extend_from_slice(&header.to_bytes());
        archive.extend_from_slice(&body);

        let manifest = PakManifest {
            entry_count: ordered_paths.len(),
            total_payload_bytes,
            total_archive_bytes: archive.len() as u64,
            toc_checksum,
            archive_checksum,
            entries: ordered_paths.iter().map(|p| (*p).clone()).collect(),
        };

        Ok((archive, manifest))
    }
}

fn align_up(value: u64, alignment: u64) -> Result<u64, PakError> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return Err(PakError::InvalidAlignment(alignment));
    }
    let mask = alignment - 1;
    value
        .checked_add(mask)
        .map(|v| v & !mask)
        .ok_or_else(|| PakError::Serialization("alignment overflow".to_string()))
}

/// Reader and integrity verifier for `.pak` archives.
#[derive(Debug, Clone)]
pub struct PakReader {
    data: Vec<u8>,
    header: PakHeader,
    toc: PakToc,
}

impl PakReader {
    /// Parses a `.pak` buffer and verifies header, TOC checksum, bounds, and archive checksum.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, PakError> {
        let reader = Self::from_bytes_unchecked(data)?;

        let actual_archive_checksum = fnv1a_64(&reader.data[PAK_HEADER_SIZE..]);
        if actual_archive_checksum != reader.header.archive_checksum {
            return Err(PakError::ArchiveChecksumMismatch {
                expected: reader.header.archive_checksum,
                actual: actual_archive_checksum,
            });
        }

        let toc_slice = reader.toc_slice()?;
        let actual_toc_checksum = fnv1a_64(toc_slice);
        if actual_toc_checksum != reader.header.toc_checksum {
            return Err(PakError::TocChecksumMismatch {
                expected: reader.header.toc_checksum,
                actual: actual_toc_checksum,
            });
        }

        Ok(reader)
    }

    /// Parses a `.pak` header, TOC JSON, and region bounds without verifying checksums.
    ///
    /// Useful when inspecting a potentially corrupted archive via [`Self::verify_all`].
    pub fn from_bytes_unchecked(data: Vec<u8>) -> Result<Self, PakError> {
        let header = PakHeader::from_bytes(&data)?;

        let toc_start =
            checked_range_start(header.toc_offset, header.toc_length, data.len(), "TOC")?;
        let toc_end = checked_range_end(toc_start, header.toc_length, data.len(), "TOC")?;
        if toc_start < PAK_HEADER_SIZE {
            return Err(PakError::OverlappingRegion {
                first: "header".to_string(),
                second: "TOC".to_string(),
            });
        }

        let toc: PakToc = serde_json::from_slice(&data[toc_start..toc_end])
            .map_err(|e| PakError::Serialization(e.to_string()))?;

        if toc.version != PAK_VERSION {
            return Err(PakError::UnsupportedVersion(toc.version));
        }

        // Validate every entry lies inside [PAK_HEADER_SIZE, toc_start) and is sorted/unique.
        let mut prev_path: Option<&str> = None;
        let mut occupied: Vec<(usize, usize, &str)> = Vec::with_capacity(toc.entries.len());
        for entry in &toc.entries {
            if let Some(prev) = prev_path
                && entry.path.as_str() <= prev
            {
                return Err(PakError::Serialization(format!(
                    "TOC entries are not strictly sorted at {:?}",
                    entry.path
                )));
            }
            prev_path = Some(entry.path.as_str());

            let start = checked_range_start(entry.offset, entry.size, data.len(), &entry.path)?;
            let end = checked_range_end(start, entry.size, data.len(), &entry.path)?;
            if start < PAK_HEADER_SIZE {
                return Err(PakError::OverlappingRegion {
                    first: "header".to_string(),
                    second: entry.path.clone(),
                });
            }
            if end > toc_start {
                return Err(PakError::OverlappingRegion {
                    first: entry.path.clone(),
                    second: "TOC".to_string(),
                });
            }
            occupied.push((start, end, entry.path.as_str()));
        }

        occupied.sort_by_key(|r| (r.0, r.1));
        for pair in occupied.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err(PakError::OverlappingRegion {
                    first: pair[0].2.to_string(),
                    second: pair[1].2.to_string(),
                });
            }
        }

        if header.entry_count as usize != toc.entries.len() {
            return Err(PakError::Serialization(format!(
                "header entry_count {} does not match TOC entry count {}",
                header.entry_count,
                toc.entries.len()
            )));
        }

        Ok(Self { data, header, toc })
    }

    /// Reads and strictly verifies a `.pak` archive from disk.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, PakError> {
        let data = fs::read(path)?;
        Self::from_bytes(data)
    }

    /// Returns the parsed archive header.
    #[must_use]
    pub const fn header(&self) -> &PakHeader {
        &self.header
    }

    /// Returns the parsed table of contents.
    #[must_use]
    pub const fn toc(&self) -> &PakToc {
        &self.toc
    }

    /// Returns `true` if the archive contains an entry for `path`.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        self.toc.find(path).is_some()
    }

    /// Lists all normalized entry paths in deterministic sorted order.
    #[must_use]
    pub fn list_paths(&self) -> Vec<&str> {
        self.toc.entries.iter().map(|e| e.path.as_str()).collect()
    }

    /// Returns the raw payload slice for `path` without re-checking its FNV-1a checksum.
    pub fn read_entry_raw(&self, path: &str) -> Result<&[u8], PakError> {
        let entry = self
            .toc
            .find(path)
            .ok_or_else(|| PakError::EntryNotFound(path.to_string()))?;
        self.slice_for_entry(entry)
    }

    /// Returns the payload slice for `path` after verifying its FNV-1a checksum.
    pub fn read_entry_verified(&self, path: &str) -> Result<&[u8], PakError> {
        let entry = self
            .toc
            .find(path)
            .ok_or_else(|| PakError::EntryNotFound(path.to_string()))?;
        let slice = self.slice_for_entry(entry)?;
        let actual = fnv1a_64(slice);
        if actual != entry.checksum {
            return Err(PakError::EntryChecksumMismatch {
                path: entry.path.clone(),
                expected: entry.checksum,
                actual,
            });
        }
        Ok(slice)
    }

    /// Verifies a single entry's FNV-1a checksum.
    pub fn verify_entry(&self, path: &str) -> Result<(), PakError> {
        let _ = self.read_entry_verified(path)?;
        Ok(())
    }

    /// Verifies the archive checksum, TOC checksum, and every entry's FNV-1a checksum.
    pub fn verify_all(&self) -> Result<VerificationReport, PakError> {
        let archive_checksum_ok =
            fnv1a_64(&self.data[PAK_HEADER_SIZE..]) == self.header.archive_checksum;
        let toc_checksum_ok = fnv1a_64(self.toc_slice()?) == self.header.toc_checksum;

        let mut corrupted_entries = Vec::new();
        for entry in &self.toc.entries {
            let slice = self.slice_for_entry(entry)?;
            let actual = fnv1a_64(slice);
            if actual != entry.checksum {
                corrupted_entries.push(ChecksumMismatch {
                    path: entry.path.clone(),
                    expected: entry.checksum,
                    actual,
                });
            }
        }

        let ok = archive_checksum_ok && toc_checksum_ok && corrupted_entries.is_empty();
        Ok(VerificationReport {
            ok,
            checked_entries: self.toc.entries.len(),
            archive_checksum_ok,
            toc_checksum_ok,
            corrupted_entries,
        })
    }

    /// Extracts all archive entries into `output_dir`, optionally verifying checksums.
    pub fn extract_to_dir(
        &self,
        output_dir: impl AsRef<Path>,
        verify: bool,
    ) -> Result<usize, PakError> {
        let root = output_dir.as_ref();
        fs::create_dir_all(root)?;

        for entry in &self.toc.entries {
            let safe_rel = normalize_asset_path(&entry.path)?;
            let dest = root.join(safe_rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            let bytes = if verify {
                self.read_entry_verified(&entry.path)?
            } else {
                self.slice_for_entry(entry)?
            };
            fs::write(dest, bytes)?;
        }

        Ok(self.toc.entries.len())
    }

    fn toc_slice(&self) -> Result<&[u8], PakError> {
        let start = checked_range_start(
            self.header.toc_offset,
            self.header.toc_length,
            self.data.len(),
            "TOC",
        )?;
        let end = checked_range_end(start, self.header.toc_length, self.data.len(), "TOC")?;
        Ok(&self.data[start..end])
    }

    fn slice_for_entry(&self, entry: &PakTocEntry) -> Result<&[u8], PakError> {
        let start = checked_range_start(entry.offset, entry.size, self.data.len(), &entry.path)?;
        let end = checked_range_end(start, entry.size, self.data.len(), &entry.path)?;
        Ok(&self.data[start..end])
    }
}

fn checked_range_start(
    offset: u64,
    size: u64,
    archive_len: usize,
    label: &str,
) -> Result<usize, PakError> {
    let start = usize::try_from(offset).map_err(|_| PakError::OutOfBounds {
        label: label.to_string(),
        offset,
        size,
        archive_len,
    })?;
    if start > archive_len {
        return Err(PakError::OutOfBounds {
            label: label.to_string(),
            offset,
            size,
            archive_len,
        });
    }
    Ok(start)
}

fn checked_range_end(
    start: usize,
    size: u64,
    archive_len: usize,
    label: &str,
) -> Result<usize, PakError> {
    let len = usize::try_from(size).map_err(|_| PakError::OutOfBounds {
        label: label.to_string(),
        offset: start as u64,
        size,
        archive_len,
    })?;
    let end = start
        .checked_add(len)
        .ok_or_else(|| PakError::OutOfBounds {
            label: label.to_string(),
            offset: start as u64,
            size,
            archive_len,
        })?;
    if end > archive_len {
        return Err(PakError::OutOfBounds {
            label: label.to_string(),
            offset: start as u64,
            size,
            archive_len,
        });
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn fnv1a_64_known_vectors() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64_str("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn fnv1a_64_streaming_matches_oneshot() {
        let data = b"cairn-engine-deterministic-pak-format";
        let mut hasher = Fnv1a64Hasher::new();
        hasher.update(&data[..10]);
        hasher.update(&data[10..22]);
        hasher.update(&data[22..]);
        assert_eq!(hasher.finish(), fnv1a_64(data));
    }

    #[test]
    fn normalize_asset_path_cleans_and_rejects_traversal() {
        assert_eq!(
            normalize_asset_path(r".\textures\\albedo/../diffuse.png").unwrap(),
            "textures/diffuse.png"
        );
        assert_eq!(
            normalize_asset_path("/scenes/level01.scene").unwrap(),
            "scenes/level01.scene"
        );
        assert!(matches!(
            normalize_asset_path(""),
            Err(PakError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_asset_path("../secret.bin"),
            Err(PakError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_asset_path("textures/../../secret.bin"),
            Err(PakError::InvalidPath(_))
        ));
        assert!(matches!(
            normalize_asset_path("C:/windows/system32/cmd.exe"),
            Err(PakError::InvalidPath(_))
        ));
    }

    #[test]
    fn asset_kind_classification() {
        assert_eq!(AssetKind::from_path("levels/main.SCENE"), AssetKind::Scene);
        assert_eq!(AssetKind::from_path("meshes/hero.glb"), AssetKind::Mesh);
        assert_eq!(AssetKind::from_path("tex/sky.png"), AssetKind::Texture);
        assert_eq!(AssetKind::from_path("shaders/pbr.wgsl"), AssetKind::Shader);
        assert_eq!(AssetKind::from_path("audio/bgm.ogg"), AssetKind::Audio);
        assert_eq!(AssetKind::from_path("data/README"), AssetKind::Unknown);
    }

    #[test]
    fn dependency_closure_handles_cycles_diamonds_and_missing() {
        let mut graph = DependencyGraph::new();
        graph
            .register_path(
                "scenes/main.scene",
                &["prefabs/player.prefab", "missing.tex"],
            )
            .unwrap();
        graph
            .register_path(
                "prefabs/player.prefab",
                &["meshes/player.glb", "mats/player.mat"],
            )
            .unwrap();
        graph
            .register_path("meshes/player.glb", &["mats/player.mat"])
            .unwrap();
        // Intentional cycle back to prefab.
        graph
            .register_path(
                "mats/player.mat",
                &["tex/player.png", "prefabs/player.prefab"],
            )
            .unwrap();
        graph.register_path("tex/player.png", &[]).unwrap();
        graph.register_path("scenes/unused.scene", &[]).unwrap();

        let report = graph.closure(&["scenes/main.scene"]).unwrap();
        assert_eq!(
            report.included,
            vec![
                "mats/player.mat",
                "meshes/player.glb",
                "prefabs/player.prefab",
                "scenes/main.scene",
                "tex/player.png",
            ]
        );
        assert_eq!(report.missing, vec!["missing.tex"]);

        let err = graph.strict_closure(&["scenes/main.scene"]).unwrap_err();
        assert_eq!(
            err,
            PakError::MissingDependency {
                asset: "scenes/main.scene".to_string(),
                dependency: "missing.tex".to_string(),
            }
        );
    }

    #[test]
    fn deterministic_output_is_order_independent() {
        let mut a = PakBuilder::new().with_build_label("v1");
        a.add_bytes("z/last.bin", vec![1, 2, 3]).unwrap();
        a.add_bytes("a/first.txt", b"hello".to_vec()).unwrap();
        a.add_bytes("m/mid.wgsl", b"@vertex fn main() {}".to_vec())
            .unwrap();

        let mut b = PakBuilder::new().with_build_label("v1");
        b.add_bytes("m/mid.wgsl", b"@vertex fn main() {}".to_vec())
            .unwrap();
        b.add_bytes("z/last.bin", vec![1, 2, 3]).unwrap();
        b.add_bytes(r"./a\first.txt", b"hello".to_vec()).unwrap();

        assert_eq!(a.build_bytes().unwrap(), b.build_bytes().unwrap());
    }

    #[test]
    fn alignment_and_roundtrip_read() {
        let mut builder = PakBuilder::new().with_alignment(64).unwrap();
        builder.add_bytes("a.bin", vec![0xAA; 17]).unwrap();
        builder.add_bytes("b.bin", vec![0xBB; 33]).unwrap();
        builder.add_bytes("c.bin", vec![0xCC; 5]).unwrap();

        let bytes = builder.build_bytes().unwrap();
        let reader = PakReader::from_bytes(bytes).unwrap();

        assert_eq!(reader.toc().alignment, 64);
        assert_eq!(reader.list_paths(), vec!["a.bin", "b.bin", "c.bin"]);
        for entry in &reader.toc().entries {
            assert_eq!(
                entry.offset % 64,
                0,
                "entry {} not 64-byte aligned",
                entry.path
            );
        }

        assert_eq!(reader.read_entry_verified("a.bin").unwrap(), &[0xAA; 17]);
        assert_eq!(reader.read_entry_verified(r".\b.bin").unwrap(), &[0xBB; 33]);
        assert_eq!(reader.read_entry_verified("c.bin").unwrap(), &[0xCC; 5]);

        let report = reader.verify_all().unwrap();
        assert!(report.ok);
        assert_eq!(report.checked_entries, 3);
        assert!(report.archive_checksum_ok);
        assert!(report.toc_checksum_ok);
        assert!(report.corrupted_entries.is_empty());
    }

    #[test]
    fn build_from_closure_excludes_unreferenced_assets() {
        let mut graph = DependencyGraph::new();
        graph
            .register_path("scenes/boot.scene", &["tex/logo.png"])
            .unwrap();
        graph.register_path("tex/logo.png", &[]).unwrap();
        graph.register_path("tex/unused.png", &[]).unwrap();

        let mut builder = PakBuilder::new();
        builder
            .add_bytes("scenes/boot.scene", b"scene".to_vec())
            .unwrap();
        builder.add_bytes("tex/logo.png", b"logo".to_vec()).unwrap();
        builder
            .add_bytes("tex/unused.png", b"unused".to_vec())
            .unwrap();

        let (archive, report) = builder
            .build_from_closure(&graph, &["scenes/boot.scene"], true)
            .unwrap();
        assert_eq!(report.included, vec!["scenes/boot.scene", "tex/logo.png"]);

        let reader = PakReader::from_bytes(archive).unwrap();
        assert!(reader.contains("scenes/boot.scene"));
        assert!(reader.contains("tex/logo.png"));
        assert!(!reader.contains("tex/unused.png"));
    }

    #[test]
    fn tamper_detection_reports_payload_and_header_errors() {
        let mut builder = PakBuilder::new();
        builder
            .add_bytes("alpha.bin", b"alpha-payload".to_vec())
            .unwrap();
        builder
            .add_bytes("beta.bin", b"beta-payload".to_vec())
            .unwrap();
        let original = builder.build_bytes().unwrap();

        // Corrupt magic bytes.
        let mut bad_magic = original.clone();
        bad_magic[0] ^= 0xFF;
        assert!(matches!(
            PakReader::from_bytes(bad_magic),
            Err(PakError::InvalidMagic(_))
        ));

        // Corrupt version.
        let mut bad_ver = original.clone();
        bad_ver[8] = 99;
        assert!(matches!(
            PakReader::from_bytes(bad_ver),
            Err(PakError::UnsupportedVersion(99))
        ));

        // Truncated buffer.
        assert!(matches!(
            PakReader::from_bytes(original[..12].to_vec()),
            Err(PakError::TruncatedArchive { .. })
        ));

        // Flip a single byte inside alpha.bin payload.
        let reader_ok = PakReader::from_bytes(original.clone()).unwrap();
        let alpha_offset = reader_ok.toc().find("alpha.bin").unwrap().offset as usize;
        let mut bad_payload = original.clone();
        bad_payload[alpha_offset] ^= 0x01;

        assert!(matches!(
            PakReader::from_bytes(bad_payload.clone()),
            Err(PakError::ArchiveChecksumMismatch { .. })
        ));

        let unchecked = PakReader::from_bytes_unchecked(bad_payload).unwrap();
        let report = unchecked.verify_all().unwrap();
        assert!(!report.ok);
        assert!(!report.archive_checksum_ok);
        assert!(report.toc_checksum_ok);
        assert_eq!(report.corrupted_entries.len(), 1);
        assert_eq!(report.corrupted_entries[0].path, "alpha.bin");
        assert!(matches!(
            unchecked.read_entry_verified("alpha.bin"),
            Err(PakError::EntryChecksumMismatch { .. })
        ));
        assert!(unchecked.read_entry_verified("beta.bin").is_ok());
    }

    #[test]
    fn duplicate_and_invalid_alignment_are_rejected() {
        assert!(matches!(
            PakBuilder::new().with_alignment(0),
            Err(PakError::InvalidAlignment(0))
        ));
        assert!(matches!(
            PakBuilder::new().with_alignment(12),
            Err(PakError::InvalidAlignment(12))
        ));

        let mut builder = PakBuilder::new();
        builder.add_bytes("a/b.txt", b"one".to_vec()).unwrap();
        assert!(matches!(
            builder.add_bytes(r".\a\b.txt", b"two".to_vec()),
            Err(PakError::DuplicateEntry(_))
        ));
    }

    #[test]
    fn file_roundtrip_and_extract() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base_dir = std::env::temp_dir().join(format!("cairn_pak_test_{nanos}"));
        let pak_path = base_dir.join("export.pak");
        let out_dir = base_dir.join("extracted");
        fs::create_dir_all(&base_dir).unwrap();

        let mut builder = PakBuilder::new();
        builder
            .add_bytes("scenes/start.scene", b"start".to_vec())
            .unwrap();
        builder
            .add_bytes("shaders/unlit.wgsl", b"fn vs() {}".to_vec())
            .unwrap();

        let manifest = builder.write_to_file(&pak_path).unwrap();
        assert_eq!(manifest.entry_count, 2);

        let reader = PakReader::from_file(&pak_path).unwrap();
        let extracted = reader.extract_to_dir(&out_dir, true).unwrap();
        assert_eq!(extracted, 2);
        assert_eq!(
            fs::read(out_dir.join("scenes/start.scene")).unwrap(),
            b"start"
        );
        assert_eq!(
            fs::read(out_dir.join("shaders/unlit.wgsl")).unwrap(),
            b"fn vs() {}"
        );

        let _ = fs::remove_dir_all(&base_dir);
    }
}
