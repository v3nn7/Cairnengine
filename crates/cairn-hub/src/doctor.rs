//! Hub environment diagnostic checker.
//!
//! Provides structured checks for disk budgets, required paths, graphics backend
//! recommendations, severity summaries, and formatted text/JSON diagnostic reports.

use std::fmt::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Severity level for a diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Check passed with no issues.
    Ok,
    /// Informational note that does not indicate a problem.
    Info,
    /// Non-blocking issue that should be reviewed.
    Warning,
    /// Blocking issue that prevents reliable hub operation.
    Error,
}

impl Severity {
    /// Returns a short uppercase tag for text reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ok => "OK",
            Self::Info => "INFO",
            Self::Warning => "WARN",
            Self::Error => "ERROR",
        }
    }

    /// Returns `true` if this severity blocks healthy operation.
    #[must_use]
    pub const fn is_blocking(self) -> bool {
        matches!(self, Self::Error)
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Logical category grouping for diagnostic checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckCategory {
    /// Operating system, architecture, and runtime environment checks.
    Environment,
    /// Available storage and disk budget checks.
    Disk,
    /// Filesystem path existence, kind, and permission checks.
    Paths,
    /// Graphics API backend availability and recommendation checks.
    Graphics,
    /// External toolchain or SDK checks.
    Toolchain,
    /// Hub configuration validation checks.
    Config,
}

impl CheckCategory {
    /// Returns a display name for the category.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::Disk => "disk",
            Self::Paths => "paths",
            Self::Graphics => "graphics",
            Self::Toolchain => "toolchain",
            Self::Config => "config",
        }
    }
}

impl fmt::Display for CheckCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Result of a single diagnostic check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticCheck {
    /// Stable machine-readable identifier (e.g. `"disk.workspace"`).
    pub id: String,
    /// Category this check belongs to.
    pub category: CheckCategory,
    /// Severity outcome of the check.
    pub severity: Severity,
    /// Short human-readable title.
    pub title: String,
    /// Detailed explanation of the observed state.
    pub message: String,
    /// Optional actionable hint to fix a warning or error.
    pub remediation: Option<String>,
}

impl DiagnosticCheck {
    /// Constructs a new diagnostic check.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        category: CheckCategory,
        severity: Severity,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            category,
            severity,
            title: title.into(),
            message: message.into(),
            remediation: None,
        }
    }

    /// Constructs a passing (`Severity::Ok`) check.
    #[must_use]
    pub fn ok(
        id: impl Into<String>,
        category: CheckCategory,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(id, category, Severity::Ok, title, message)
    }

    /// Constructs an informational (`Severity::Info`) check.
    #[must_use]
    pub fn info(
        id: impl Into<String>,
        category: CheckCategory,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(id, category, Severity::Info, title, message)
    }

    /// Constructs a warning (`Severity::Warning`) check.
    #[must_use]
    pub fn warning(
        id: impl Into<String>,
        category: CheckCategory,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(id, category, Severity::Warning, title, message)
    }

    /// Constructs an error (`Severity::Error`) check.
    #[must_use]
    pub fn error(
        id: impl Into<String>,
        category: CheckCategory,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::new(id, category, Severity::Error, title, message)
    }

    /// Attaches a remediation hint to this check.
    #[must_use]
    pub fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = Some(remediation.into());
        self
    }
}

/// Aggregated counts of diagnostic checks by severity.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeveritySummary {
    /// Number of checks with `Severity::Ok`.
    pub ok: usize,
    /// Number of checks with `Severity::Info`.
    pub info: usize,
    /// Number of checks with `Severity::Warning`.
    pub warning: usize,
    /// Number of checks with `Severity::Error`.
    pub error: usize,
}

impl SeveritySummary {
    /// Computes a summary from a slice of diagnostic checks.
    #[must_use]
    pub fn from_checks(checks: &[DiagnosticCheck]) -> Self {
        let mut summary = Self::default();
        for check in checks {
            match check.severity {
                Severity::Ok => summary.ok += 1,
                Severity::Info => summary.info += 1,
                Severity::Warning => summary.warning += 1,
                Severity::Error => summary.error += 1,
            }
        }
        summary
    }

    /// Total number of checks summarized.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.ok + self.info + self.warning + self.error
    }

    /// Returns `true` if at least one error was recorded.
    #[must_use]
    pub const fn has_errors(&self) -> bool {
        self.error > 0
    }

    /// Returns `true` if at least one warning was recorded.
    #[must_use]
    pub const fn has_warnings(&self) -> bool {
        self.warning > 0
    }

    /// Returns `true` if no errors were recorded.
    #[must_use]
    pub const fn is_healthy(&self) -> bool {
        self.error == 0
    }

    /// Returns the highest severity present, or `Severity::Ok` if empty.
    #[must_use]
    pub const fn highest_severity(&self) -> Severity {
        if self.error > 0 {
            Severity::Error
        } else if self.warning > 0 {
            Severity::Warning
        } else if self.info > 0 {
            Severity::Info
        } else {
            Severity::Ok
        }
    }
}

/// Formats a byte count using binary IEC units (B, KiB, MiB, GiB, TiB).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;

    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let value = bytes as f64;
    if value < MIB {
        format!("{:.1} KiB", value / KIB)
    } else if value < GIB {
        format!("{:.1} MiB", value / MIB)
    } else if value < TIB {
        format!("{:.2} GiB", value / GIB)
    } else {
        format!("{:.2} TiB", value / TIB)
    }
}

/// Disk space budget specification for a hub volume or directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskBudget {
    /// Stable identifier suffix for the check.
    pub id: String,
    /// Human-readable label for the volume/location.
    pub label: String,
    /// Currently available bytes on the volume.
    pub available_bytes: u64,
    /// Threshold below which a warning is emitted.
    pub min_warning_bytes: u64,
    /// Threshold below which an error is emitted.
    pub min_required_bytes: u64,
}

impl DiskBudget {
    /// Creates a new disk budget specification.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        available_bytes: u64,
        min_warning_bytes: u64,
        min_required_bytes: u64,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            available_bytes,
            min_warning_bytes,
            min_required_bytes,
        }
    }
}

/// Evaluates a single disk budget against its required and warning thresholds.
#[must_use]
pub fn check_disk_budget(budget: &DiskBudget) -> DiagnosticCheck {
    let check_id = format!("disk.{}", budget.id);
    let title = format!("Disk space: {}", budget.label);
    let available = format_bytes(budget.available_bytes);
    let required = format_bytes(budget.min_required_bytes);
    let recommended = format_bytes(budget.min_warning_bytes);

    if budget.available_bytes < budget.min_required_bytes {
        DiagnosticCheck::error(
            check_id,
            CheckCategory::Disk,
            title,
            format!("{available} available; requires at least {required}."),
        )
        .with_remediation(format!(
            "Free at least {} on {} or relocate hub caches to a larger volume.",
            format_bytes(budget.min_required_bytes - budget.available_bytes),
            budget.label
        ))
    } else if budget.available_bytes < budget.min_warning_bytes {
        DiagnosticCheck::warning(
            check_id,
            CheckCategory::Disk,
            title,
            format!("{available} available; recommended at least {recommended}."),
        )
        .with_remediation(format!(
            "Consider freeing {} on {} to maintain comfortable build and asset headroom.",
            format_bytes(budget.min_warning_bytes - budget.available_bytes),
            budget.label
        ))
    } else {
        DiagnosticCheck::ok(
            check_id,
            CheckCategory::Disk,
            title,
            format!("{available} available (recommended >= {recommended})."),
        )
    }
}

/// Evaluates multiple disk budgets.
#[must_use]
pub fn check_disk_budgets(budgets: &[DiskBudget]) -> Vec<DiagnosticCheck> {
    budgets.iter().map(check_disk_budget).collect()
}

/// Expected filesystem state for a validated path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathExpectation {
    /// Path must already exist as a directory.
    MustExistDir,
    /// Path must already exist as a regular file.
    MustExistFile,
    /// Path must already exist (either file or directory).
    MustExist,
    /// Path may be missing if its nearest existing ancestor is a directory.
    CreatableDir,
}

/// Specification for validating a hub-related filesystem path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathSpec {
    /// Stable identifier suffix for the check.
    pub id: String,
    /// Human-readable label for the path.
    pub label: String,
    /// Target filesystem path to inspect.
    pub path: PathBuf,
    /// Required state of the path.
    pub expectation: PathExpectation,
    /// Whether the target (or nearest ancestor for `CreatableDir`) must not be read-only.
    pub require_writable: bool,
}

impl PathSpec {
    /// Creates a new path validation specification.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        path: impl Into<PathBuf>,
        expectation: PathExpectation,
        require_writable: bool,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            path: path.into(),
            expectation,
            require_writable,
        }
    }
}

/// Validates a single filesystem path against its specification without mutating disk state.
#[must_use]
pub fn validate_path(spec: &PathSpec) -> DiagnosticCheck {
    let check_id = format!("path.{}", spec.id);
    let title = format!("Path: {}", spec.label);
    let raw = spec.path.as_os_str();

    if raw.is_empty() {
        return DiagnosticCheck::error(
            check_id,
            CheckCategory::Paths,
            title,
            "Configured path is empty.",
        )
        .with_remediation("Set a valid filesystem path in hub configuration.");
    }

    if raw.to_string_lossy().contains('\0') {
        return DiagnosticCheck::error(
            check_id,
            CheckCategory::Paths,
            title,
            "Configured path contains a NUL byte.",
        )
        .with_remediation("Remove invalid control characters from the configured path.");
    }

    let display_path = spec.path.display().to_string();
    match std::fs::metadata(&spec.path) {
        Ok(meta) => {
            let kind_error = match spec.expectation {
                PathExpectation::MustExistDir | PathExpectation::CreatableDir if !meta.is_dir() => {
                    Some("Expected a directory, but found a non-directory entry.")
                }
                PathExpectation::MustExistFile if !meta.is_file() => {
                    Some("Expected a regular file, but found a non-file entry.")
                }
                _ => None,
            };

            if let Some(reason) = kind_error {
                return DiagnosticCheck::error(
                    check_id,
                    CheckCategory::Paths,
                    title,
                    format!("{display_path}: {reason}"),
                )
                .with_remediation("Update the path or replace the conflicting filesystem entry.");
            }

            if spec.require_writable && meta.permissions().readonly() {
                return DiagnosticCheck::error(
                    check_id,
                    CheckCategory::Paths,
                    title,
                    format!("{display_path} is read-only."),
                )
                .with_remediation("Grant write permissions or choose a writable directory.");
            }

            DiagnosticCheck::ok(
                check_id,
                CheckCategory::Paths,
                title,
                format!("{display_path} is valid."),
            )
        }
        Err(err) => {
            if spec.expectation == PathExpectation::CreatableDir
                && err.kind() == std::io::ErrorKind::NotFound
            {
                return validate_creatable_ancestor(
                    &check_id,
                    &title,
                    &spec.path,
                    spec.require_writable,
                );
            }

            DiagnosticCheck::error(
                check_id,
                CheckCategory::Paths,
                title,
                format!("{display_path} could not be accessed: {err}"),
            )
            .with_remediation("Verify the path exists and that the current user can access it.")
        }
    }
}

fn validate_creatable_ancestor(
    check_id: &str,
    title: &str,
    path: &Path,
    require_writable: bool,
) -> DiagnosticCheck {
    let mut ancestor = path.parent();
    while let Some(dir) = ancestor {
        if dir.as_os_str().is_empty() {
            break;
        }
        if let Ok(meta) = std::fs::metadata(dir) {
            if !meta.is_dir() {
                return DiagnosticCheck::error(
                    check_id,
                    CheckCategory::Paths,
                    title,
                    format!(
                        "{} cannot be created because ancestor {} is not a directory.",
                        path.display(),
                        dir.display()
                    ),
                )
                .with_remediation("Choose a path beneath an existing directory.");
            }
            if require_writable && meta.permissions().readonly() {
                return DiagnosticCheck::error(
                    check_id,
                    CheckCategory::Paths,
                    title,
                    format!(
                        "{} cannot be created because ancestor {} is read-only.",
                        path.display(),
                        dir.display()
                    ),
                )
                .with_remediation("Grant write permissions on the parent directory.");
            }
            return DiagnosticCheck::info(
                check_id,
                CheckCategory::Paths,
                title,
                format!(
                    "{} does not exist yet; will be created under {}.",
                    path.display(),
                    dir.display()
                ),
            );
        }
        ancestor = dir.parent();
    }

    DiagnosticCheck::warning(
        check_id,
        CheckCategory::Paths,
        title,
        format!(
            "{} does not exist and no existing parent directory could be verified.",
            path.display()
        ),
    )
    .with_remediation("Ensure the target directory path or its parent exists.")
}

/// Validates multiple filesystem path specifications.
#[must_use]
pub fn validate_paths(specs: &[PathSpec]) -> Vec<DiagnosticCheck> {
    specs.iter().map(validate_path).collect()
}

/// Supported graphics API backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsBackend {
    /// Vulkan API.
    Vulkan,
    /// DirectX 12 API.
    Dx12,
    /// Apple Metal API.
    Metal,
    /// OpenGL / OpenGL ES.
    Gl,
    /// WebGPU.
    WebGpu,
    /// Software rasterizer fallback.
    Software,
}

impl GraphicsBackend {
    /// Returns a human-readable backend name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vulkan => "Vulkan",
            Self::Dx12 => "DirectX 12",
            Self::Metal => "Metal",
            Self::Gl => "OpenGL",
            Self::WebGpu => "WebGPU",
            Self::Software => "Software",
        }
    }

    /// Returns `true` if this backend typically uses hardware GPU acceleration.
    #[must_use]
    pub const fn is_hardware(self) -> bool {
        !matches!(self, Self::Software)
    }
}

impl fmt::Display for GraphicsBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Observed graphics environment used for backend selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuEnvironment {
    /// Operating system identifier (e.g. `"windows"`, `"macos"`, `"linux"`).
    pub os: String,
    /// Backends detected as available on the host.
    pub available_backends: Vec<GraphicsBackend>,
    /// Optional user-preferred backend override.
    pub preferred_backend: Option<GraphicsBackend>,
    /// Whether a dedicated (discrete) GPU was detected.
    pub has_dedicated_gpu: bool,
    /// Optional reported VRAM capacity in MiB.
    pub vram_mb: Option<u64>,
    /// Whether the hub is running in a headless environment.
    pub is_headless: bool,
}

/// Recommended graphics backend ordering and explanation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendRecommendation {
    /// Primary recommended backend, or `None` if none are available.
    pub primary: Option<GraphicsBackend>,
    /// Ordered fallback backends.
    pub fallbacks: Vec<GraphicsBackend>,
    /// Human-readable explanation for the recommendation.
    pub rationale: String,
}

/// Computes the recommended graphics backend priority order for the given environment.
#[must_use]
pub fn recommend_backend(env: &GpuEnvironment) -> BackendRecommendation {
    if env.available_backends.is_empty() {
        return BackendRecommendation {
            primary: None,
            fallbacks: Vec::new(),
            rationale: "No graphics backends were detected on this host.".to_string(),
        };
    }

    let os_lower = env.os.to_ascii_lowercase();
    let os_priority: &[GraphicsBackend] = match os_lower.as_str() {
        "macos" | "ios" => &[
            GraphicsBackend::Metal,
            GraphicsBackend::Vulkan,
            GraphicsBackend::WebGpu,
            GraphicsBackend::Gl,
            GraphicsBackend::Software,
        ],
        "windows" => &[
            GraphicsBackend::Dx12,
            GraphicsBackend::Vulkan,
            GraphicsBackend::WebGpu,
            GraphicsBackend::Gl,
            GraphicsBackend::Software,
        ],
        _ => &[
            GraphicsBackend::Vulkan,
            GraphicsBackend::WebGpu,
            GraphicsBackend::Gl,
            GraphicsBackend::Dx12,
            GraphicsBackend::Metal,
            GraphicsBackend::Software,
        ],
    };

    let mut ordered = Vec::new();
    let mut used_preference = false;
    if let Some(pref) = env.preferred_backend
        && env.available_backends.contains(&pref)
    {
        ordered.push(pref);
        used_preference = true;
    }

    for &candidate in os_priority {
        if env.available_backends.contains(&candidate) && !ordered.contains(&candidate) {
            ordered.push(candidate);
        }
    }

    for &candidate in &env.available_backends {
        if !ordered.contains(&candidate) {
            ordered.push(candidate);
        }
    }

    let primary = ordered.first().copied();
    let fallbacks = ordered.iter().skip(1).copied().collect();

    let rationale = if used_preference {
        format!(
            "Using user-preferred backend {} (available on {}).",
            primary.map_or("none", GraphicsBackend::label),
            env.os
        )
    } else if env.is_headless {
        format!(
            "Headless environment detected; selected {} with fallback chain.",
            primary.map_or("none", GraphicsBackend::label)
        )
    } else if primary == Some(GraphicsBackend::Software) {
        "Only software rendering is available; performance will be degraded.".to_string()
    } else {
        let gpu_note = if env.has_dedicated_gpu {
            "dedicated GPU"
        } else {
            "integrated/shared GPU"
        };
        format!(
            "Selected {} as best native backend for {} ({gpu_note}).",
            primary.map_or("none", GraphicsBackend::label),
            env.os
        )
    };

    BackendRecommendation {
        primary,
        fallbacks,
        rationale,
    }
}

/// Evaluates the graphics environment and produces a diagnostic check.
#[must_use]
pub fn check_graphics_backend(env: &GpuEnvironment) -> DiagnosticCheck {
    let rec = recommend_backend(env);
    let Some(primary) = rec.primary else {
        return DiagnosticCheck::error(
            "graphics.backend",
            CheckCategory::Graphics,
            "Graphics backend",
            rec.rationale,
        )
        .with_remediation(
            "Install up-to-date GPU drivers or enable a software rasterizer fallback.",
        );
    };

    if let Some(pref) = env.preferred_backend
        && !env.available_backends.contains(&pref)
    {
        return DiagnosticCheck::warning(
            "graphics.backend",
            CheckCategory::Graphics,
            "Graphics backend",
            format!("Preferred backend {pref} is unavailable; falling back to {primary}."),
        )
        .with_remediation(
            "Install drivers supporting the preferred backend or clear the override.",
        );
    }

    if !primary.is_hardware() {
        return DiagnosticCheck::warning(
            "graphics.backend",
            CheckCategory::Graphics,
            "Graphics backend",
            rec.rationale,
        )
        .with_remediation("Verify GPU drivers are installed for hardware-accelerated rendering.");
    }

    if let Some(vram) = env.vram_mb
        && vram < 2048
    {
        return DiagnosticCheck::warning(
            "graphics.backend",
            CheckCategory::Graphics,
            "Graphics backend",
            format!("{primary} selected, but detected VRAM ({vram} MiB) is below 2048 MiB."),
        )
        .with_remediation("Close other GPU-heavy applications or reduce hub preview quality.");
    }

    DiagnosticCheck::ok(
        "graphics.backend",
        CheckCategory::Graphics,
        "Graphics backend",
        rec.rationale,
    )
}

/// Produces a basic host environment diagnostic check.
#[must_use]
pub fn check_host_environment(os: &str, arch: &str) -> DiagnosticCheck {
    let os_label = if os.is_empty() { "unknown" } else { os };
    let arch_label = if arch.is_empty() { "unknown" } else { arch };

    if os.is_empty() || arch.is_empty() {
        DiagnosticCheck::warning(
            "env.host",
            CheckCategory::Environment,
            "Host platform",
            format!("Incomplete host metadata (os={os_label}, arch={arch_label})."),
        )
    } else {
        DiagnosticCheck::ok(
            "env.host",
            CheckCategory::Environment,
            "Host platform",
            format!("Detected {os_label} ({arch_label})."),
        )
    }
}

/// Aggregated inputs for running the full hub diagnostic suite.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DoctorInput {
    /// Report title.
    pub title: String,
    /// Host operating system string.
    pub os: String,
    /// Host CPU architecture string.
    pub arch: String,
    /// Disk budgets to evaluate.
    pub disk_budgets: Vec<DiskBudget>,
    /// Filesystem paths to validate.
    pub paths: Vec<PathSpec>,
    /// Optional graphics environment to inspect.
    pub gpu: Option<GpuEnvironment>,
}

/// Complete diagnostic report emitted by the hub doctor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    /// Human-readable report title.
    pub title: String,
    /// Ordered list of diagnostic checks.
    pub checks: Vec<DiagnosticCheck>,
    /// Precomputed severity counts.
    pub summary: SeveritySummary,
    /// Optional graphics backend recommendation.
    pub recommendation: Option<BackendRecommendation>,
}

impl DoctorReport {
    /// Builds a report from a list of checks, automatically computing the summary.
    #[must_use]
    pub fn new(title: impl Into<String>, checks: Vec<DiagnosticCheck>) -> Self {
        let summary = SeveritySummary::from_checks(&checks);
        Self {
            title: title.into(),
            checks,
            summary,
            recommendation: None,
        }
    }

    /// Attaches a graphics backend recommendation to the report.
    #[must_use]
    pub fn with_recommendation(mut self, recommendation: BackendRecommendation) -> Self {
        self.recommendation = Some(recommendation);
        self
    }

    /// Returns `true` if no error checks are present.
    #[must_use]
    pub const fn is_healthy(&self) -> bool {
        self.summary.is_healthy()
    }

    /// Returns `0` when healthy and `1` when one or more errors occurred.
    #[must_use]
    pub const fn exit_code(&self) -> i32 {
        if self.summary.has_errors() { 1 } else { 0 }
    }

    /// Returns all checks at or above the specified severity level.
    #[must_use]
    pub fn filter_by_severity(&self, min_severity: Severity) -> Vec<&DiagnosticCheck> {
        self.checks
            .iter()
            .filter(|c| c.severity >= min_severity)
            .collect()
    }

    /// Returns all checks matching the given category.
    #[must_use]
    pub fn filter_by_category(&self, category: CheckCategory) -> Vec<&DiagnosticCheck> {
        self.checks
            .iter()
            .filter(|c| c.category == category)
            .collect()
    }

    /// Formats the report as a clean, human-readable multi-line text summary.
    #[must_use]
    pub fn format_text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "=== {} ===", self.title);

        for check in &self.checks {
            let _ = writeln!(
                out,
                "[{}] {} ({}) - {}",
                check.severity.label(),
                check.title,
                check.id,
                check.message
            );
            if let Some(hint) = &check.remediation {
                let _ = writeln!(out, "    fix: {hint}");
            }
        }

        if let Some(rec) = &self.recommendation {
            let _ = writeln!(out, "--- Backend Recommendation ---");
            match rec.primary {
                Some(primary) => {
                    let _ = writeln!(out, "Primary: {primary}");
                    if !rec.fallbacks.is_empty() {
                        let fallbacks: Vec<&str> =
                            rec.fallbacks.iter().map(|b| b.label()).collect();
                        let _ = writeln!(out, "Fallbacks: {}", fallbacks.join(", "));
                    }
                }
                None => {
                    let _ = writeln!(out, "Primary: none");
                }
            }
            let _ = writeln!(out, "Reason: {}", rec.rationale);
        }

        let _ = writeln!(
            out,
            "--- Summary ---\n{} checks: {} ok, {} info, {} warning, {} error (highest: {})",
            self.summary.total(),
            self.summary.ok,
            self.summary.info,
            self.summary.warning,
            self.summary.error,
            self.summary.highest_severity().label()
        );

        out
    }

    /// Serializes the report as pretty-printed JSON.
    ///
    /// # Errors
    ///
    /// Returns an error if JSON serialization fails.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }
}

/// Executes all configured hub diagnostic checks and returns a complete report.
#[must_use]
pub fn run_diagnostics(input: &DoctorInput) -> DoctorReport {
    let mut checks = Vec::new();
    checks.push(check_host_environment(&input.os, &input.arch));
    checks.extend(check_disk_budgets(&input.disk_budgets));
    checks.extend(validate_paths(&input.paths));

    let recommendation = input.gpu.as_ref().map(|gpu| {
        checks.push(check_graphics_backend(gpu));
        recommend_backend(gpu)
    });

    let title = if input.title.is_empty() {
        "Cairn Hub Doctor".to_string()
    } else {
        input.title.clone()
    };

    let mut report = DoctorReport::new(title, checks);
    if let Some(rec) = recommendation {
        report = report.with_recommendation(rec);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!(
                "cairn_hub_doctor_{tag}_{}_{stamp}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            Self { path: dir }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn severity_ordering_and_labels() {
        assert!(Severity::Ok < Severity::Info);
        assert!(Severity::Info < Severity::Warning);
        assert!(Severity::Warning < Severity::Error);
        assert!(!Severity::Warning.is_blocking());
        assert!(Severity::Error.is_blocking());
        assert_eq!(Severity::Warning.to_string(), "WARN");
    }

    #[test]
    fn severity_summary_aggregates_counts() {
        let checks = vec![
            DiagnosticCheck::ok("a", CheckCategory::Environment, "A", "ok"),
            DiagnosticCheck::info("b", CheckCategory::Paths, "B", "info"),
            DiagnosticCheck::warning("c", CheckCategory::Disk, "C", "warn"),
            DiagnosticCheck::ok("d", CheckCategory::Graphics, "D", "ok"),
        ];
        let summary = SeveritySummary::from_checks(&checks);
        assert_eq!(summary.ok, 2);
        assert_eq!(summary.info, 1);
        assert_eq!(summary.warning, 1);
        assert_eq!(summary.error, 0);
        assert_eq!(summary.total(), 4);
        assert!(summary.is_healthy());
        assert!(summary.has_warnings());
        assert!(!summary.has_errors());
        assert_eq!(summary.highest_severity(), Severity::Warning);
    }

    #[test]
    fn format_bytes_scales_across_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MiB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024 * 1024), "3.00 TiB");
    }

    #[test]
    fn disk_budget_thresholds() {
        let gib = 1024_u64 * 1024 * 1024;
        let ok = check_disk_budget(&DiskBudget::new(
            "ws",
            "Workspace",
            20 * gib,
            10 * gib,
            2 * gib,
        ));
        assert_eq!(ok.severity, Severity::Ok);
        assert!(ok.remediation.is_none());

        let warn = check_disk_budget(&DiskBudget::new(
            "ws",
            "Workspace",
            5 * gib,
            10 * gib,
            2 * gib,
        ));
        assert_eq!(warn.severity, Severity::Warning);
        assert!(warn.remediation.is_some());

        let err = check_disk_budget(&DiskBudget::new("ws", "Workspace", gib, 10 * gib, 2 * gib));
        assert_eq!(err.severity, Severity::Error);
        assert!(err.remediation.is_some());
    }

    #[test]
    fn validate_path_empty_and_nul() {
        let empty = validate_path(&PathSpec::new(
            "empty",
            "Empty",
            "",
            PathExpectation::MustExist,
            false,
        ));
        assert_eq!(empty.severity, Severity::Error);

        let nul = validate_path(&PathSpec::new(
            "nul",
            "Nul",
            "foo\0bar",
            PathExpectation::MustExist,
            false,
        ));
        assert_eq!(nul.severity, Severity::Error);
    }

    #[test]
    fn validate_path_dir_file_and_creatable() {
        let tmp = TempDirGuard::new("paths");
        let file_path = tmp.path.join("hub.json");
        std::fs::write(&file_path, "{}").expect("write test file");

        let ok_dir = validate_path(&PathSpec::new(
            "root",
            "Root",
            &tmp.path,
            PathExpectation::MustExistDir,
            true,
        ));
        assert_eq!(ok_dir.severity, Severity::Ok);

        let wrong_kind = validate_path(&PathSpec::new(
            "wrong",
            "Wrong kind",
            &file_path,
            PathExpectation::MustExistDir,
            false,
        ));
        assert_eq!(wrong_kind.severity, Severity::Error);

        let ok_file = validate_path(&PathSpec::new(
            "cfg",
            "Config",
            &file_path,
            PathExpectation::MustExistFile,
            false,
        ));
        assert_eq!(ok_file.severity, Severity::Ok);

        let creatable = validate_path(&PathSpec::new(
            "cache",
            "Cache",
            tmp.path.join("nested").join("cache"),
            PathExpectation::CreatableDir,
            true,
        ));
        assert_eq!(creatable.severity, Severity::Info);

        let blocked = validate_path(&PathSpec::new(
            "blocked",
            "Blocked",
            file_path.join("child"),
            PathExpectation::CreatableDir,
            false,
        ));
        assert_eq!(blocked.severity, Severity::Error);
    }

    #[test]
    fn backend_recommendation_respects_os_and_preference() {
        let win = GpuEnvironment {
            os: "windows".to_string(),
            available_backends: vec![
                GraphicsBackend::Gl,
                GraphicsBackend::Vulkan,
                GraphicsBackend::Dx12,
            ],
            preferred_backend: None,
            has_dedicated_gpu: true,
            vram_mb: Some(8192),
            is_headless: false,
        };
        let win_rec = recommend_backend(&win);
        assert_eq!(win_rec.primary, Some(GraphicsBackend::Dx12));
        assert_eq!(
            win_rec.fallbacks,
            vec![GraphicsBackend::Vulkan, GraphicsBackend::Gl]
        );

        let mac_pref = GpuEnvironment {
            os: "macos".to_string(),
            available_backends: vec![GraphicsBackend::Metal, GraphicsBackend::Vulkan],
            preferred_backend: Some(GraphicsBackend::Vulkan),
            has_dedicated_gpu: false,
            vram_mb: Some(4096),
            is_headless: false,
        };
        let mac_rec = recommend_backend(&mac_pref);
        assert_eq!(mac_rec.primary, Some(GraphicsBackend::Vulkan));
        assert_eq!(mac_rec.fallbacks, vec![GraphicsBackend::Metal]);
    }

    #[test]
    fn graphics_check_warns_on_software_or_low_vram_or_missing_pref() {
        let sw = GpuEnvironment {
            os: "linux".to_string(),
            available_backends: vec![GraphicsBackend::Software],
            preferred_backend: None,
            has_dedicated_gpu: false,
            vram_mb: None,
            is_headless: true,
        };
        assert_eq!(check_graphics_backend(&sw).severity, Severity::Warning);

        let low_vram = GpuEnvironment {
            os: "linux".to_string(),
            available_backends: vec![GraphicsBackend::Vulkan],
            preferred_backend: None,
            has_dedicated_gpu: false,
            vram_mb: Some(1024),
            is_headless: false,
        };
        assert_eq!(
            check_graphics_backend(&low_vram).severity,
            Severity::Warning
        );

        let missing_pref = GpuEnvironment {
            os: "windows".to_string(),
            available_backends: vec![GraphicsBackend::Dx12],
            preferred_backend: Some(GraphicsBackend::Vulkan),
            has_dedicated_gpu: true,
            vram_mb: Some(8192),
            is_headless: false,
        };
        assert_eq!(
            check_graphics_backend(&missing_pref).severity,
            Severity::Warning
        );

        let none = GpuEnvironment {
            os: "linux".to_string(),
            available_backends: Vec::new(),
            preferred_backend: None,
            has_dedicated_gpu: false,
            vram_mb: None,
            is_headless: true,
        };
        assert_eq!(check_graphics_backend(&none).severity, Severity::Error);
    }

    #[test]
    fn report_formatting_filtering_and_json_roundtrip() {
        let tmp = TempDirGuard::new("report");
        let input = DoctorInput {
            title: "Hub Check".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            disk_budgets: vec![DiskBudget::new(
                "cache",
                "Cache",
                512 * 1024 * 1024,
                2 * 1024 * 1024 * 1024,
                1024 * 1024 * 1024,
            )],
            paths: vec![PathSpec::new(
                "workspace",
                "Workspace",
                &tmp.path,
                PathExpectation::MustExistDir,
                true,
            )],
            gpu: Some(GpuEnvironment {
                os: "windows".to_string(),
                available_backends: vec![GraphicsBackend::Dx12, GraphicsBackend::Vulkan],
                preferred_backend: None,
                has_dedicated_gpu: true,
                vram_mb: Some(8192),
                is_headless: false,
            }),
        };

        let report = run_diagnostics(&input);
        assert!(!report.is_healthy());
        assert_eq!(report.exit_code(), 1);
        assert_eq!(report.filter_by_severity(Severity::Error).len(), 1);
        assert_eq!(report.filter_by_category(CheckCategory::Paths).len(), 1);

        let text = report.format_text();
        assert!(text.contains("=== Hub Check ==="));
        assert!(text.contains("[ERROR] Disk space: Cache (disk.cache)"));
        assert!(text.contains("Primary: DirectX 12"));
        assert!(text.contains("Fallbacks: Vulkan"));
        assert!(text.contains("1 error"));

        let json = report.to_json_pretty().expect("serialize report");
        let decoded: DoctorReport = serde_json::from_str(&json).expect("deserialize report");
        assert_eq!(decoded, report);
    }
}
