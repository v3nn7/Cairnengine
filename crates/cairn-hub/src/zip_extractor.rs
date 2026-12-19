use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Errors produced when validating an archive entry path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathValidationError {
    /// The path is empty or contains no normal path components (e.g. `""`, `"."`, `"./."`).
    Empty,
    /// The path contains a NUL byte (`\0`).
    NullByte,
    /// The path is absolute (starts with `/`, `\`, or a UNC prefix).
    AbsolutePath,
    /// The path starts with a Windows drive-letter prefix (e.g. `C:`).
    DriveLetter(char),
    /// The path contains a parent-directory traversal component (`..`).
    ParentDir,
    /// The path contains a non-normal component that cannot be safely extracted.
    InvalidComponent(String),
}

impl fmt::Display for PathValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "archive path is empty"),
            Self::NullByte => write!(f, "archive path contains a null byte"),
            Self::AbsolutePath => write!(f, "archive path must be relative, not absolute"),
            Self::DriveLetter(letter) => {
                write!(f, "archive path must not contain drive prefix '{letter}:'")
            }
            Self::ParentDir => write!(f, "archive path must not contain '..' traversal"),
            Self::InvalidComponent(comp) => {
                write!(f, "archive path contains invalid component '{comp}'")
            }
        }
    }
}

impl Error for PathValidationError {}

/// Validates an archive entry path and returns a normalized relative [`PathBuf`].
///
/// Both `/` and `\` are treated as directory separators so archives produced on any
/// platform are validated identically on Linux, macOS, and Windows.
///
/// Rejects:
/// - null bytes (`\0`)
/// - empty or dot-only paths (`""`, `"."`, `"./"`, `"./."`)
/// - absolute paths (`/foo`, `\foo`, `//server/share`, `\\server\share`)
/// - Windows drive-letter prefixes (`C:\foo`, `c:/foo`, `D:bar`)
/// - parent-directory traversal components (`..`)
pub fn validate_archive_path(raw: &str) -> Result<PathBuf, PathValidationError> {
    if raw.contains('\0') {
        return Err(PathValidationError::NullByte);
    }

    if raw.is_empty() {
        return Err(PathValidationError::Empty);
    }

    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(PathValidationError::AbsolutePath);
    }

    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(PathValidationError::DriveLetter(bytes[0] as char));
    }

    let mut normalized = PathBuf::new();
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(PathValidationError::ParentDir);
        }

        let mut comps = Path::new(segment).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(part)), None) => normalized.push(part),
            (Some(Component::ParentDir), _) => return Err(PathValidationError::ParentDir),
            (Some(Component::RootDir), _) => return Err(PathValidationError::AbsolutePath),
            (Some(Component::Prefix(_)), _) => {
                return Err(PathValidationError::InvalidComponent(segment.to_string()));
            }
            _ => {
                return Err(PathValidationError::InvalidComponent(segment.to_string()));
            }
        }
    }

    if normalized.as_os_str().is_empty() {
        return Err(PathValidationError::Empty);
    }

    Ok(normalized)
}

/// Metadata describing a single entry inside an editor archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub archive_path: String,
    pub uncompressed_size: u64,
    pub is_dir: bool,
}

impl ArchiveEntry {
    /// Creates a file archive entry.
    pub fn file(archive_path: impl Into<String>, uncompressed_size: u64) -> Self {
        Self {
            archive_path: archive_path.into(),
            uncompressed_size,
            is_dir: false,
        }
    }

    /// Creates a directory archive entry.
    pub fn dir(archive_path: impl Into<String>) -> Self {
        Self {
            archive_path: archive_path.into(),
            uncompressed_size: 0,
            is_dir: true,
        }
    }
}

/// Resource limits enforced when building an [`ExtractPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractLimits {
    pub max_entries: usize,
    pub max_total_bytes: u64,
    pub max_single_file_bytes: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_entries: 50_000,
            max_total_bytes: 4 * 1024 * 1024 * 1024,
            max_single_file_bytes: 2 * 1024 * 1024 * 1024,
        }
    }
}

/// A validated archive entry mapped to its final destination path on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedEntry {
    pub archive_path: String,
    pub relative_path: PathBuf,
    pub target_path: PathBuf,
    pub uncompressed_size: u64,
    pub is_dir: bool,
}

/// Errors produced while building an [`ExtractPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractPlanError {
    /// An archive entry (or configured strip prefix) failed path validation.
    InvalidPath {
        entry: String,
        reason: PathValidationError,
    },
    /// An entry did not begin with the configured `strip_prefix`.
    StripPrefixMismatch { entry: String, prefix: String },
    /// Two archive entries resolve to the same destination path.
    DuplicateTarget { target: PathBuf },
    /// The number of entries exceeds [`ExtractLimits::max_entries`].
    TooManyEntries { count: usize, max: usize },
    /// A single file exceeds [`ExtractLimits::max_single_file_bytes`].
    FileTooLarge { entry: String, size: u64, max: u64 },
    /// Total uncompressed bytes exceed [`ExtractLimits::max_total_bytes`] (or overflow `u64`).
    TotalSizeExceeded { total: u64, max: u64 },
}

impl fmt::Display for ExtractPlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath { entry, reason } => {
                write!(f, "invalid archive path '{entry}': {reason}")
            }
            Self::StripPrefixMismatch { entry, prefix } => {
                write!(
                    f,
                    "archive entry '{entry}' does not match strip prefix '{prefix}'"
                )
            }
            Self::DuplicateTarget { target } => {
                write!(f, "duplicate extraction target path '{}'", target.display())
            }
            Self::TooManyEntries { count, max } => {
                write!(f, "archive entry count {count} exceeds limit {max}")
            }
            Self::FileTooLarge { entry, size, max } => {
                write!(
                    f,
                    "archive file '{entry}' size {size} exceeds single-file limit {max}"
                )
            }
            Self::TotalSizeExceeded { total, max } => {
                write!(
                    f,
                    "archive total uncompressed size {total} exceeds limit {max}"
                )
            }
        }
    }
}

impl Error for ExtractPlanError {}

/// Validated, side-effect-free extraction plan for installing an editor archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractPlan {
    pub dest_root: PathBuf,
    pub entries: Vec<PlannedEntry>,
    pub total_bytes: u64,
}

impl ExtractPlan {
    /// Creates a new [`ExtractPlanBuilder`] targeting `dest_root`.
    pub fn builder(dest_root: impl Into<PathBuf>) -> ExtractPlanBuilder {
        ExtractPlanBuilder::new(dest_root)
    }

    /// Returns the number of planned file entries.
    pub fn file_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.is_dir).count()
    }

    /// Returns the number of planned directory entries.
    pub fn dir_count(&self) -> usize {
        self.entries.iter().filter(|e| e.is_dir).count()
    }

    /// Returns `true` if no entries are scheduled for extraction.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Builder that validates archive entries and constructs an [`ExtractPlan`].
#[derive(Debug, Clone)]
pub struct ExtractPlanBuilder {
    dest_root: PathBuf,
    strip_prefix: Option<String>,
    limits: ExtractLimits,
    entries: Vec<ArchiveEntry>,
}

impl ExtractPlanBuilder {
    /// Creates a builder targeting `dest_root` with default [`ExtractLimits`].
    pub fn new(dest_root: impl Into<PathBuf>) -> Self {
        Self {
            dest_root: dest_root.into(),
            strip_prefix: None,
            limits: ExtractLimits::default(),
            entries: Vec::new(),
        }
    }

    /// Strips a leading relative archive prefix (e.g. `"cairn-editor-0.5.0/"`) from all entries.
    ///
    /// A directory entry matching the prefix itself is skipped.
    pub fn strip_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.strip_prefix = Some(prefix.into());
        self
    }

    /// Overrides the default [`ExtractLimits`].
    pub fn with_limits(mut self, limits: ExtractLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Queues an [`ArchiveEntry`] for validation and planning.
    pub fn add_entry(mut self, entry: ArchiveEntry) -> Self {
        self.entries.push(entry);
        self
    }

    /// Queues a file entry for validation and planning.
    pub fn add_file(self, archive_path: impl Into<String>, uncompressed_size: u64) -> Self {
        self.add_entry(ArchiveEntry::file(archive_path, uncompressed_size))
    }

    /// Queues a directory entry for validation and planning.
    pub fn add_dir(self, archive_path: impl Into<String>) -> Self {
        self.add_entry(ArchiveEntry::dir(archive_path))
    }

    /// Queues multiple archive entries at once.
    pub fn extend_entries<I>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = ArchiveEntry>,
    {
        self.entries.extend(entries);
        self
    }

    /// Validates all queued entries and returns the final [`ExtractPlan`].
    pub fn build(self) -> Result<ExtractPlan, ExtractPlanError> {
        let validated_prefix = match self.strip_prefix {
            Some(ref raw_prefix) => {
                let path = validate_archive_path(raw_prefix).map_err(|reason| {
                    ExtractPlanError::InvalidPath {
                        entry: raw_prefix.clone(),
                        reason,
                    }
                })?;
                Some((raw_prefix.clone(), path))
            }
            None => None,
        };

        let mut planned = Vec::with_capacity(self.entries.len());
        let mut seen_targets = HashSet::with_capacity(self.entries.len());
        let mut total_bytes: u64 = 0;

        for entry in self.entries {
            let normalized = validate_archive_path(&entry.archive_path).map_err(|reason| {
                ExtractPlanError::InvalidPath {
                    entry: entry.archive_path.clone(),
                    reason,
                }
            })?;

            let relative_path = if let Some((ref raw_prefix, ref prefix_path)) = validated_prefix {
                match normalized.strip_prefix(prefix_path) {
                    Ok(stripped) if stripped.as_os_str().is_empty() => {
                        if entry.is_dir {
                            continue;
                        }
                        return Err(ExtractPlanError::StripPrefixMismatch {
                            entry: entry.archive_path,
                            prefix: raw_prefix.clone(),
                        });
                    }
                    Ok(stripped) => stripped.to_path_buf(),
                    Err(_) => {
                        return Err(ExtractPlanError::StripPrefixMismatch {
                            entry: entry.archive_path,
                            prefix: raw_prefix.clone(),
                        });
                    }
                }
            } else {
                normalized
            };

            if planned.len() >= self.limits.max_entries {
                return Err(ExtractPlanError::TooManyEntries {
                    count: planned.len() + 1,
                    max: self.limits.max_entries,
                });
            }

            if !entry.is_dir {
                if entry.uncompressed_size > self.limits.max_single_file_bytes {
                    return Err(ExtractPlanError::FileTooLarge {
                        entry: entry.archive_path,
                        size: entry.uncompressed_size,
                        max: self.limits.max_single_file_bytes,
                    });
                }

                total_bytes = match total_bytes.checked_add(entry.uncompressed_size) {
                    Some(sum) if sum <= self.limits.max_total_bytes => sum,
                    Some(sum) => {
                        return Err(ExtractPlanError::TotalSizeExceeded {
                            total: sum,
                            max: self.limits.max_total_bytes,
                        });
                    }
                    None => {
                        return Err(ExtractPlanError::TotalSizeExceeded {
                            total: u64::MAX,
                            max: self.limits.max_total_bytes,
                        });
                    }
                };
            }

            let target_path = self.dest_root.join(&relative_path);
            if !seen_targets.insert(target_path.clone()) {
                return Err(ExtractPlanError::DuplicateTarget {
                    target: target_path,
                });
            }

            planned.push(PlannedEntry {
                archive_path: entry.archive_path,
                relative_path,
                target_path,
                uncompressed_size: if entry.is_dir {
                    0
                } else {
                    entry.uncompressed_size
                },
                is_dir: entry.is_dir,
            });
        }

        Ok(ExtractPlan {
            dest_root: self.dest_root,
            entries: planned,
            total_bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_and_normalizes_safe_relative_paths() {
        assert_eq!(
            validate_archive_path("bin/cairn-editor.exe").unwrap(),
            PathBuf::from("bin").join("cairn-editor.exe")
        );
        assert_eq!(
            validate_archive_path(r"assets\icons\app.png").unwrap(),
            PathBuf::from("assets").join("icons").join("app.png")
        );
        assert_eq!(
            validate_archive_path("./bin//./editor/").unwrap(),
            PathBuf::from("bin").join("editor")
        );
    }

    #[test]
    fn rejects_parent_traversal() {
        for bad in ["..", "../secret", "a/../../b", r"a\..\b", "a/b/.."] {
            assert_eq!(
                validate_archive_path(bad),
                Err(PathValidationError::ParentDir),
                "expected ParentDir for '{bad}'"
            );
        }
    }

    #[test]
    fn rejects_absolute_and_unc_paths() {
        for bad in [
            "/etc/passwd",
            "/",
            r"\Windows\System32\cmd.exe",
            r"\\server\share\file",
            "//server/share/file",
            "///",
        ] {
            assert_eq!(
                validate_archive_path(bad),
                Err(PathValidationError::AbsolutePath),
                "expected AbsolutePath for '{bad}'"
            );
        }
    }

    #[test]
    fn rejects_drive_letters() {
        assert_eq!(
            validate_archive_path("C:/Windows/win.ini"),
            Err(PathValidationError::DriveLetter('C'))
        );
        assert_eq!(
            validate_archive_path(r"d:\temp\payload.bin"),
            Err(PathValidationError::DriveLetter('d'))
        );
        assert_eq!(
            validate_archive_path("E:relative.txt"),
            Err(PathValidationError::DriveLetter('E'))
        );
    }

    #[test]
    fn rejects_null_bytes() {
        for bad in ["\0", "bin/editor\0.exe", "a\0/b"] {
            assert_eq!(
                validate_archive_path(bad),
                Err(PathValidationError::NullByte),
                "expected NullByte for '{bad:?}'"
            );
        }
    }

    #[test]
    fn rejects_empty_and_dot_only_paths() {
        for bad in ["", ".", "./", ".\\", "./."] {
            assert_eq!(
                validate_archive_path(bad),
                Err(PathValidationError::Empty),
                "expected Empty for '{bad}'"
            );
        }
    }

    #[test]
    fn builds_extract_plan_with_files_and_dirs() {
        let dest = PathBuf::from("installs/0.5.0");
        let plan = ExtractPlan::builder(&dest)
            .add_dir("bin/")
            .add_file("bin/cairn-editor", 1024)
            .add_file("README.md", 256)
            .build()
            .unwrap();

        assert_eq!(plan.dest_root, dest);
        assert_eq!(plan.dir_count(), 1);
        assert_eq!(plan.file_count(), 2);
        assert_eq!(plan.total_bytes, 1280);
        assert!(!plan.is_empty());
        assert_eq!(
            plan.entries[1].target_path,
            dest.join("bin").join("cairn-editor")
        );
    }

    #[test]
    fn strip_prefix_skips_root_dir_and_strips_children() {
        let dest = PathBuf::from("editors/1.0.0");
        let plan = ExtractPlan::builder(&dest)
            .strip_prefix("cairn-editor-1.0.0/")
            .add_dir("cairn-editor-1.0.0/")
            .add_file("cairn-editor-1.0.0/bin/cairn-editor", 500)
            .build()
            .unwrap();

        assert_eq!(plan.entries.len(), 1);
        assert_eq!(
            plan.entries[0].relative_path,
            PathBuf::from("bin").join("cairn-editor")
        );
        assert_eq!(
            plan.entries[0].target_path,
            dest.join("bin").join("cairn-editor")
        );
    }

    #[test]
    fn strip_prefix_rejects_mismatched_entry() {
        let err = ExtractPlan::builder("editors/1.0.0")
            .strip_prefix("cairn-editor-1.0.0")
            .add_file("other-folder/file.txt", 10)
            .build()
            .unwrap_err();

        assert_eq!(
            err,
            ExtractPlanError::StripPrefixMismatch {
                entry: "other-folder/file.txt".to_string(),
                prefix: "cairn-editor-1.0.0".to_string(),
            }
        );
    }

    #[test]
    fn plan_rejects_unsafe_entry_path() {
        let err = ExtractPlan::builder("editors/1.0.0")
            .add_file("bin/../../evil", 64)
            .build()
            .unwrap_err();

        assert_eq!(
            err,
            ExtractPlanError::InvalidPath {
                entry: "bin/../../evil".to_string(),
                reason: PathValidationError::ParentDir,
            }
        );
    }

    #[test]
    fn plan_rejects_duplicate_targets() {
        let dest = PathBuf::from("editors/1.0.0");
        let err = ExtractPlan::builder(&dest)
            .add_file("bin/cairn-editor", 10)
            .add_file("./bin//cairn-editor", 20)
            .build()
            .unwrap_err();

        assert_eq!(
            err,
            ExtractPlanError::DuplicateTarget {
                target: dest.join("bin").join("cairn-editor"),
            }
        );
    }

    #[test]
    fn plan_enforces_entry_and_size_limits() {
        let err_count = ExtractPlan::builder("out")
            .with_limits(ExtractLimits {
                max_entries: 1,
                max_total_bytes: 100,
                max_single_file_bytes: 100,
            })
            .add_file("a", 1)
            .add_file("b", 1)
            .build()
            .unwrap_err();
        assert_eq!(
            err_count,
            ExtractPlanError::TooManyEntries { count: 2, max: 1 }
        );

        let err_single = ExtractPlan::builder("out")
            .with_limits(ExtractLimits {
                max_entries: 10,
                max_total_bytes: 100,
                max_single_file_bytes: 50,
            })
            .add_file("big.bin", 60)
            .build()
            .unwrap_err();
        assert_eq!(
            err_single,
            ExtractPlanError::FileTooLarge {
                entry: "big.bin".to_string(),
                size: 60,
                max: 50,
            }
        );

        let err_total = ExtractPlan::builder("out")
            .with_limits(ExtractLimits {
                max_entries: 10,
                max_total_bytes: 100,
                max_single_file_bytes: 100,
            })
            .add_file("one.bin", 60)
            .add_file("two.bin", 60)
            .build()
            .unwrap_err();
        assert_eq!(
            err_total,
            ExtractPlanError::TotalSizeExceeded {
                total: 120,
                max: 100,
            }
        );

        let err_overflow = ExtractPlan::builder("out")
            .with_limits(ExtractLimits {
                max_entries: 10,
                max_total_bytes: u64::MAX,
                max_single_file_bytes: u64::MAX,
            })
            .add_file("one.bin", u64::MAX)
            .add_file("two.bin", 1)
            .build()
            .unwrap_err();
        assert_eq!(
            err_overflow,
            ExtractPlanError::TotalSizeExceeded {
                total: u64::MAX,
                max: u64::MAX,
            }
        );
    }
}
