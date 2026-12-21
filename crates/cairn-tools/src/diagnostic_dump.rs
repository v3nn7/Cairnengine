//! Scene and engine health checker and diagnostic dump generator.
//!
//! Provides lightweight, engine-agnostic snapshots of scene entities and
//! runtime metrics, checks them for common structural and numerical issues
//! (NaN/Inf transforms, zero scales, unnormalized rotations, orphan parents,
//! self-parents, parent hierarchy cycles, duplicate entity IDs, and anomalous
//! metrics), summarizes component usage, and formats human-readable Markdown
//! or machine-readable JSON reports.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::{self, Write as _};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Stable numeric identifier for a scene entity within a diagnostic snapshot.
pub type EntityId = u64;

/// Severity level assigned to a [`DiagnosticIssue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    /// Informational finding that does not indicate a fault.
    Info,
    /// Potential issue or degraded quality that should be reviewed.
    Warning,
    /// Definite structural or numerical error that may cause incorrect behavior.
    Error,
    /// Severe failure likely to crash or corrupt simulation state.
    Critical,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Info => f.write_str("INFO"),
            Self::Warning => f.write_str("WARN"),
            Self::Error => f.write_str("ERROR"),
            Self::Critical => f.write_str("CRITICAL"),
        }
    }
}

/// Category of a health-check finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticKind {
    /// Translation, rotation, or scale contains NaN or Infinity.
    NonFiniteTransform,
    /// Scale has a component at or very close to zero.
    ZeroScale,
    /// Rotation quaternion is not unit length within configured tolerance.
    UnnormalizedRotation,
    /// Entity references a parent ID that does not exist in the snapshot.
    OrphanParent,
    /// Entity lists itself as its own parent.
    SelfParent,
    /// Parent chain forms a cycle.
    ParentCycle,
    /// Two or more entities share the same [`EntityId`].
    DuplicateEntityId,
    /// Entity has an empty or whitespace-only name.
    EmptyName,
    /// An engine metric contains NaN or Infinity.
    NonFiniteMetric,
    /// Frame time exceeds the configured threshold.
    HighFrameTime,
}

impl fmt::Display for DiagnosticKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteTransform => f.write_str("NonFiniteTransform"),
            Self::ZeroScale => f.write_str("ZeroScale"),
            Self::UnnormalizedRotation => f.write_str("UnnormalizedRotation"),
            Self::OrphanParent => f.write_str("OrphanParent"),
            Self::SelfParent => f.write_str("SelfParent"),
            Self::ParentCycle => f.write_str("ParentCycle"),
            Self::DuplicateEntityId => f.write_str("DuplicateEntityId"),
            Self::EmptyName => f.write_str("EmptyName"),
            Self::NonFiniteMetric => f.write_str("NonFiniteMetric"),
            Self::HighFrameTime => f.write_str("HighFrameTime"),
        }
    }
}

/// Local or world-space transform sample captured for an entity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TransformSample {
    /// Position in 3D space.
    pub translation: Vec3,
    /// Orientation quaternion.
    pub rotation: Quat,
    /// Per-axis scale factors.
    pub scale: Vec3,
}

impl Default for TransformSample {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl TransformSample {
    /// Creates an identity transform sample.
    #[must_use]
    pub fn identity() -> Self {
        Self::default()
    }

    /// Returns `true` if all components of translation, rotation, and scale are finite.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.translation.is_finite() && self.rotation.is_finite() && self.scale.is_finite()
    }

    /// Lists the names of transform fields containing NaN or Infinity.
    #[must_use]
    pub fn non_finite_fields(&self) -> Vec<&'static str> {
        let mut fields = Vec::new();
        if !self.translation.is_finite() {
            fields.push("translation");
        }
        if !self.rotation.is_finite() {
            fields.push("rotation");
        }
        if !self.scale.is_finite() {
            fields.push("scale");
        }
        fields
    }

    /// Returns `true` if any scale axis is finite and within `epsilon` of zero.
    #[must_use]
    pub fn has_zero_scale(&self, epsilon: f32) -> bool {
        (self.scale.x.is_finite() && self.scale.x.abs() <= epsilon)
            || (self.scale.y.is_finite() && self.scale.y.abs() <= epsilon)
            || (self.scale.z.is_finite() && self.scale.z.abs() <= epsilon)
    }

    /// Returns `true` if the rotation quaternion is finite and its squared
    /// length deviates from `1.0` by more than `epsilon`.
    #[must_use]
    pub fn has_unnormalized_rotation(&self, epsilon: f32) -> bool {
        self.rotation.is_finite() && (self.rotation.length_squared() - 1.0).abs() > epsilon
    }
}

/// Snapshot of a single entity in a scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityRecord {
    /// Unique identifier for the entity.
    pub id: EntityId,
    /// Human-readable entity name.
    pub name: String,
    /// Optional parent entity identifier.
    pub parent: Option<EntityId>,
    /// Entity transform sample.
    pub transform: TransformSample,
    /// Type names of components attached to the entity.
    pub components: Vec<String>,
    /// Whether the entity is currently active in the scene.
    pub active: bool,
}

impl EntityRecord {
    /// Creates an active root entity with an identity transform and no components.
    #[must_use]
    pub fn new(id: EntityId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parent: None,
            transform: TransformSample::default(),
            components: Vec::new(),
            active: true,
        }
    }

    /// Sets the parent entity ID.
    #[must_use]
    pub fn with_parent(mut self, parent: EntityId) -> Self {
        self.parent = Some(parent);
        self
    }

    /// Sets the transform sample.
    #[must_use]
    pub fn with_transform(mut self, transform: TransformSample) -> Self {
        self.transform = transform;
        self
    }

    /// Appends a single component type name.
    #[must_use]
    pub fn with_component(mut self, component: impl Into<String>) -> Self {
        self.components.push(component.into());
        self
    }

    /// Appends multiple component type names.
    #[must_use]
    pub fn with_components<I, S>(mut self, components: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.components
            .extend(components.into_iter().map(Into::into));
        self
    }

    /// Sets the active flag.
    #[must_use]
    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}

/// High-level engine runtime metrics captured alongside a scene snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EngineMetrics {
    /// Current frames per second.
    pub fps: f32,
    /// Most recent frame duration in milliseconds.
    pub frame_time_ms: f32,
    /// Approximate process or engine memory usage in megabytes.
    pub memory_mb: f32,
    /// Number of draw calls submitted in the frame.
    pub draw_calls: u32,
    /// Number of active physics bodies.
    pub active_physics_bodies: u32,
    /// Number of asset loads still pending.
    pub pending_assets: u32,
}

impl Default for EngineMetrics {
    fn default() -> Self {
        Self {
            fps: 60.0,
            frame_time_ms: 16.67,
            memory_mb: 0.0,
            draw_calls: 0,
            active_physics_bodies: 0,
            pending_assets: 0,
        }
    }
}

/// Point-in-time snapshot of a scene and engine state to be diagnosed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneSnapshot {
    /// Name of the scene being inspected.
    pub name: String,
    /// Frame index when the snapshot was captured.
    pub frame: u64,
    /// Elapsed timestamp in seconds when the snapshot was captured.
    pub timestamp_secs: f64,
    /// Entities present in the scene.
    pub entities: Vec<EntityRecord>,
    /// Runtime engine metrics captured at the same frame.
    pub engine_metrics: EngineMetrics,
}

impl SceneSnapshot {
    /// Creates an empty scene snapshot with default engine metrics.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            frame: 0,
            timestamp_secs: 0.0,
            entities: Vec::new(),
            engine_metrics: EngineMetrics::default(),
        }
    }

    /// Adds an entity record to the snapshot.
    pub fn add_entity(&mut self, entity: EntityRecord) {
        self.entities.push(entity);
    }
}

/// Configurable thresholds and toggles for diagnostic checks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticConfig {
    /// Emit warnings when an entity has a near-zero scale component.
    pub check_zero_scale: bool,
    /// Emit warnings when an entity rotation quaternion is not normalized.
    pub check_unnormalized_rotation: bool,
    /// Detect cycles in the parent hierarchy graph.
    pub check_parent_cycles: bool,
    /// Emit informational findings for empty or whitespace-only entity names.
    pub check_empty_names: bool,
    /// Maximum allowed deviation of `|q|^2` from `1.0`.
    pub rotation_norm_epsilon: f32,
    /// Absolute scale threshold at or below which a scale is considered zero.
    pub zero_scale_epsilon: f32,
    /// Frame duration in milliseconds above which a `HighFrameTime` warning is emitted.
    pub max_frame_time_ms: f32,
}

impl Default for DiagnosticConfig {
    fn default() -> Self {
        Self {
            check_zero_scale: true,
            check_unnormalized_rotation: true,
            check_parent_cycles: true,
            check_empty_names: true,
            rotation_norm_epsilon: 1e-2,
            zero_scale_epsilon: 1e-6,
            max_frame_time_ms: 33.33,
        }
    }
}

/// A single issue uncovered during a diagnostic scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticIssue {
    /// Severity level of the finding.
    pub severity: Severity,
    /// Machine-readable category.
    pub kind: DiagnosticKind,
    /// Associated entity ID, if the issue belongs to a specific entity.
    pub entity_id: Option<EntityId>,
    /// Associated entity name, if available.
    pub entity_name: Option<String>,
    /// Human-readable description of the problem.
    pub message: String,
    /// Optional remediation hint.
    pub suggestion: Option<String>,
}

/// Aggregated component usage statistics for a scene snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentSummary {
    /// Total number of entity records in the snapshot.
    pub total_entities: usize,
    /// Number of entities marked active.
    pub active_entities: usize,
    /// Number of entities marked inactive.
    pub inactive_entities: usize,
    /// Number of entities without a parent.
    pub root_entities: usize,
    /// Sorted map from component type name to total occurrence count.
    pub counts: BTreeMap<String, usize>,
}

impl ComponentSummary {
    /// Returns the number of distinct component type names.
    #[must_use]
    pub fn unique_types(&self) -> usize {
        self.counts.len()
    }

    /// Returns the top `limit` components ordered by descending count, then name.
    #[must_use]
    pub fn top_components(&self, limit: usize) -> Vec<(&str, usize)> {
        let mut entries: Vec<(&str, usize)> = self
            .counts
            .iter()
            .map(|(name, count)| (name.as_str(), *count))
            .collect();
        entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        entries.truncate(limit);
        entries
    }
}

/// Complete output of a scene and engine health check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticReport {
    /// Scene name from the analyzed snapshot.
    pub scene_name: String,
    /// Frame index of the snapshot.
    pub frame: u64,
    /// Snapshot timestamp in seconds.
    pub timestamp_secs: f64,
    /// Runtime engine metrics captured in the snapshot.
    pub metrics: EngineMetrics,
    /// Component counts and entity totals.
    pub component_summary: ComponentSummary,
    /// All issues found, ordered by severity descending.
    pub issues: Vec<DiagnosticIssue>,
}

impl DiagnosticReport {
    /// Returns `true` if no [`Severity::Error`] or [`Severity::Critical`] issues were found.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        !self.has_errors()
    }

    /// Returns `true` if at least one `Error` or `Critical` issue is present.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| issue.severity >= Severity::Error)
    }

    /// Returns `true` if at least one `Warning` issue is present.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.issues
            .iter()
            .any(|issue| issue.severity == Severity::Warning)
    }

    /// Counts issues matching the given severity.
    #[must_use]
    pub fn count_by_severity(&self, severity: Severity) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.severity == severity)
            .count()
    }

    /// Counts issues matching the given [`DiagnosticKind`].
    #[must_use]
    pub fn count_by_kind(&self, kind: DiagnosticKind) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.kind == kind)
            .count()
    }

    /// Returns references to all issues associated with the given entity ID.
    #[must_use]
    pub fn issues_for_entity(&self, id: EntityId) -> Vec<&DiagnosticIssue> {
        self.issues
            .iter()
            .filter(|issue| issue.entity_id == Some(id))
            .collect()
    }

    /// Serializes the report as compact JSON.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// Serializes the report as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// Renders the report as a structured Markdown document.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let status = if self.is_healthy() {
            "HEALTHY"
        } else {
            "UNHEALTHY"
        };

        let _ = writeln!(out, "# Diagnostic Report: {}", self.scene_name);
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- **Status:** {status}\n- **Frame:** {}\n- **Timestamp:** {:.3}s\n- **Issues:** {} (Critical: {}, Error: {}, Warning: {}, Info: {})",
            self.frame,
            self.timestamp_secs,
            self.issues.len(),
            self.count_by_severity(Severity::Critical),
            self.count_by_severity(Severity::Error),
            self.count_by_severity(Severity::Warning),
            self.count_by_severity(Severity::Info),
        );
        let _ = writeln!(out);

        let _ = writeln!(out, "## Engine Metrics");
        let _ = writeln!(out);
        let _ = writeln!(out, "| Metric | Value |");
        let _ = writeln!(out, "| --- | --- |");
        let _ = writeln!(out, "| FPS | {:.2} |", self.metrics.fps);
        let _ = writeln!(out, "| Frame Time | {:.2} ms |", self.metrics.frame_time_ms);
        let _ = writeln!(out, "| Memory | {:.2} MB |", self.metrics.memory_mb);
        let _ = writeln!(out, "| Draw Calls | {} |", self.metrics.draw_calls);
        let _ = writeln!(
            out,
            "| Active Physics Bodies | {} |",
            self.metrics.active_physics_bodies
        );
        let _ = writeln!(out, "| Pending Assets | {} |", self.metrics.pending_assets);
        let _ = writeln!(out);

        let _ = writeln!(out, "## Component Summary");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- **Total Entities:** {}\n- **Active:** {} | **Inactive:** {} | **Roots:** {}\n- **Unique Component Types:** {}",
            self.component_summary.total_entities,
            self.component_summary.active_entities,
            self.component_summary.inactive_entities,
            self.component_summary.root_entities,
            self.component_summary.unique_types(),
        );
        let _ = writeln!(out);

        if self.component_summary.counts.is_empty() {
            let _ = writeln!(out, "_No components recorded._");
        } else {
            let _ = writeln!(out, "| Component | Count |");
            let _ = writeln!(out, "| --- | ---: |");
            for (name, count) in &self.component_summary.counts {
                let _ = writeln!(out, "| `{name}` | {count} |");
            }
        }
        let _ = writeln!(out);

        let _ = writeln!(out, "## Issues");
        let _ = writeln!(out);
        if self.issues.is_empty() {
            let _ = writeln!(out, "No issues detected.");
        } else {
            let _ = writeln!(out, "| Severity | Kind | Entity | Message |");
            let _ = writeln!(out, "| --- | --- | --- | --- |");
            for issue in &self.issues {
                let entity_col = match (&issue.entity_id, &issue.entity_name) {
                    (Some(id), Some(name)) => format!("{name} (#{id})"),
                    (Some(id), None) => format!("#{id}"),
                    (None, Some(name)) => name.clone(),
                    (None, None) => "-".to_owned(),
                };
                let _ = writeln!(
                    out,
                    "| {} | `{}` | {} | {} |",
                    issue.severity, issue.kind, entity_col, issue.message
                );
            }
        }

        out
    }
}

/// Runs all default health checks against a [`SceneSnapshot`].
#[must_use]
pub fn run_diagnostics(snapshot: &SceneSnapshot) -> DiagnosticReport {
    run_diagnostics_with_config(snapshot, &DiagnosticConfig::default())
}

/// Runs health checks against a [`SceneSnapshot`] using the provided [`DiagnosticConfig`].
#[must_use]
pub fn run_diagnostics_with_config(
    snapshot: &SceneSnapshot,
    config: &DiagnosticConfig,
) -> DiagnosticReport {
    let mut issues = Vec::new();

    check_duplicate_ids(&snapshot.entities, &mut issues);
    check_transforms(&snapshot.entities, config, &mut issues);
    check_hierarchy(&snapshot.entities, config, &mut issues);
    if config.check_empty_names {
        check_names(&snapshot.entities, &mut issues);
    }
    check_metrics(&snapshot.engine_metrics, config, &mut issues);

    issues.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.entity_id.cmp(&b.entity_id))
    });

    let component_summary = summarize_components(&snapshot.entities);

    DiagnosticReport {
        scene_name: snapshot.name.clone(),
        frame: snapshot.frame,
        timestamp_secs: snapshot.timestamp_secs,
        metrics: snapshot.engine_metrics,
        component_summary,
        issues,
    }
}

fn check_duplicate_ids(entities: &[EntityRecord], issues: &mut Vec<DiagnosticIssue>) {
    let mut occurrences: HashMap<EntityId, usize> = HashMap::new();
    let mut first_name: HashMap<EntityId, &str> = HashMap::new();

    for entity in entities {
        *occurrences.entry(entity.id).or_insert(0) += 1;
        first_name.entry(entity.id).or_insert(entity.name.as_str());
    }

    let mut dupes: Vec<(EntityId, usize)> = occurrences
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .collect();
    dupes.sort_by_key(|(id, _)| *id);

    for (id, count) in dupes {
        issues.push(DiagnosticIssue {
            severity: Severity::Error,
            kind: DiagnosticKind::DuplicateEntityId,
            entity_id: Some(id),
            entity_name: first_name.get(&id).map(|s| (*s).to_owned()),
            message: format!("Entity ID {id} appears {count} times in the scene"),
            suggestion: Some("Assign a unique EntityId to each entity record".to_owned()),
        });
    }
}

fn check_transforms(
    entities: &[EntityRecord],
    config: &DiagnosticConfig,
    issues: &mut Vec<DiagnosticIssue>,
) {
    for entity in entities {
        let non_finite = entity.transform.non_finite_fields();
        if !non_finite.is_empty() {
            issues.push(DiagnosticIssue {
                severity: Severity::Error,
                kind: DiagnosticKind::NonFiniteTransform,
                entity_id: Some(entity.id),
                entity_name: Some(entity.name.clone()),
                message: format!(
                    "Non-finite values (NaN/Inf) in transform fields: {}",
                    non_finite.join(", ")
                ),
                suggestion: Some("Reset or sanitize transform values before simulation".to_owned()),
            });
        }

        if config.check_zero_scale && entity.transform.has_zero_scale(config.zero_scale_epsilon) {
            issues.push(DiagnosticIssue {
                severity: Severity::Warning,
                kind: DiagnosticKind::ZeroScale,
                entity_id: Some(entity.id),
                entity_name: Some(entity.name.clone()),
                message: format!(
                    "Near-zero scale detected: ({:.4}, {:.4}, {:.4})",
                    entity.transform.scale.x, entity.transform.scale.y, entity.transform.scale.z
                ),
                suggestion: Some(
                    "Use a small positive scale or hide the entity instead of scaling to zero"
                        .to_owned(),
                ),
            });
        }

        if config.check_unnormalized_rotation
            && entity
                .transform
                .has_unnormalized_rotation(config.rotation_norm_epsilon)
        {
            issues.push(DiagnosticIssue {
                severity: Severity::Warning,
                kind: DiagnosticKind::UnnormalizedRotation,
                entity_id: Some(entity.id),
                entity_name: Some(entity.name.clone()),
                message: format!(
                    "Rotation quaternion squared length is {:.4} (expected 1.0)",
                    entity.transform.rotation.length_squared()
                ),
                suggestion: Some("Normalize the rotation quaternion".to_owned()),
            });
        }
    }
}

fn check_hierarchy(
    entities: &[EntityRecord],
    config: &DiagnosticConfig,
    issues: &mut Vec<DiagnosticIssue>,
) {
    let mut parent_map: HashMap<EntityId, Option<EntityId>> =
        HashMap::with_capacity(entities.len());
    let mut name_map: HashMap<EntityId, &str> = HashMap::with_capacity(entities.len());
    for entity in entities {
        parent_map.entry(entity.id).or_insert(entity.parent);
        name_map.entry(entity.id).or_insert(entity.name.as_str());
    }

    for entity in entities {
        let Some(parent_id) = entity.parent else {
            continue;
        };
        if parent_id == entity.id {
            issues.push(DiagnosticIssue {
                severity: Severity::Error,
                kind: DiagnosticKind::SelfParent,
                entity_id: Some(entity.id),
                entity_name: Some(entity.name.clone()),
                message: format!("Entity {} lists itself as its own parent", entity.id),
                suggestion: Some("Clear parent or assign a distinct ancestor entity".to_owned()),
            });
        } else if !parent_map.contains_key(&parent_id) {
            issues.push(DiagnosticIssue {
                severity: Severity::Error,
                kind: DiagnosticKind::OrphanParent,
                entity_id: Some(entity.id),
                entity_name: Some(entity.name.clone()),
                message: format!(
                    "Entity {} references missing parent ID {parent_id}",
                    entity.id
                ),
                suggestion: Some(
                    "Reparent to a valid entity or promote this entity to a root node".to_owned(),
                ),
            });
        }
    }

    if !config.check_parent_cycles {
        return;
    }

    let mut verified_acyclic: HashSet<EntityId> = HashSet::new();
    let mut reported_cycles: HashSet<EntityId> = HashSet::new();

    for entity in entities {
        let mut cursor = entity.id;
        let mut chain: Vec<EntityId> = Vec::new();
        let mut chain_index: HashMap<EntityId, usize> = HashMap::new();

        loop {
            if verified_acyclic.contains(&cursor) {
                break;
            }
            if let Some(&start) = chain_index.get(&cursor) {
                let cycle = &chain[start..];
                if cycle.len() > 1 {
                    let canonical = cycle.iter().copied().min().unwrap_or(cursor);
                    if reported_cycles.insert(canonical) {
                        issues.push(DiagnosticIssue {
                            severity: Severity::Error,
                            kind: DiagnosticKind::ParentCycle,
                            entity_id: Some(canonical),
                            entity_name: name_map.get(&canonical).map(|s| (*s).to_owned()),
                            message: format!(
                                "Parent hierarchy cycle detected involving entity IDs: {:?}",
                                cycle
                            ),
                            suggestion: Some(
                                "Break the cycle by clearing one parent link".to_owned(),
                            ),
                        });
                    }
                }
                break;
            }

            chain_index.insert(cursor, chain.len());
            chain.push(cursor);

            match parent_map.get(&cursor).copied().flatten() {
                Some(next) if next != cursor && parent_map.contains_key(&next) => {
                    cursor = next;
                }
                _ => break,
            }
        }

        for id in chain {
            verified_acyclic.insert(id);
        }
    }
}

fn check_names(entities: &[EntityRecord], issues: &mut Vec<DiagnosticIssue>) {
    for entity in entities {
        if entity.name.trim().is_empty() {
            issues.push(DiagnosticIssue {
                severity: Severity::Info,
                kind: DiagnosticKind::EmptyName,
                entity_id: Some(entity.id),
                entity_name: None,
                message: format!("Entity {} has an empty or whitespace-only name", entity.id),
                suggestion: Some("Give the entity a descriptive name for debugging".to_owned()),
            });
        }
    }
}

fn check_metrics(
    metrics: &EngineMetrics,
    config: &DiagnosticConfig,
    issues: &mut Vec<DiagnosticIssue>,
) {
    let checks = [
        ("fps", metrics.fps),
        ("frame_time_ms", metrics.frame_time_ms),
        ("memory_mb", metrics.memory_mb),
    ];

    for (name, value) in checks {
        if !value.is_finite() {
            issues.push(DiagnosticIssue {
                severity: Severity::Warning,
                kind: DiagnosticKind::NonFiniteMetric,
                entity_id: None,
                entity_name: None,
                message: format!("Engine metric `{name}` is non-finite ({value})"),
                suggestion: Some("Guard metric calculations against division by zero".to_owned()),
            });
        }
    }

    if metrics.frame_time_ms.is_finite() && metrics.frame_time_ms > config.max_frame_time_ms {
        issues.push(DiagnosticIssue {
            severity: Severity::Warning,
            kind: DiagnosticKind::HighFrameTime,
            entity_id: None,
            entity_name: None,
            message: format!(
                "Frame time {:.2} ms exceeds threshold {:.2} ms",
                metrics.frame_time_ms, config.max_frame_time_ms
            ),
            suggestion: Some("Profile frame subsystems for bottlenecks".to_owned()),
        });
    }
}

fn summarize_components(entities: &[EntityRecord]) -> ComponentSummary {
    let mut summary = ComponentSummary {
        total_entities: entities.len(),
        ..ComponentSummary::default()
    };

    for entity in entities {
        if entity.active {
            summary.active_entities += 1;
        } else {
            summary.inactive_entities += 1;
        }
        if entity.parent.is_none() {
            summary.root_entities += 1;
        }
        for component in &entity.components {
            *summary.counts.entry(component.clone()).or_insert(0) += 1;
        }
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy_snapshot() -> SceneSnapshot {
        let mut scene = SceneSnapshot::new("TestScene");
        scene.frame = 42;
        scene.timestamp_secs = 1.5;
        scene.add_entity(EntityRecord::new(1, "Root").with_components(["Transform", "Name"]));
        scene.add_entity(
            EntityRecord::new(2, "Camera")
                .with_parent(1)
                .with_components(["Transform", "Camera"]),
        );
        scene.add_entity(
            EntityRecord::new(3, "Prop")
                .with_parent(1)
                .with_active(false)
                .with_components(["Transform", "MeshRenderer"]),
        );
        scene
    }

    #[test]
    fn healthy_scene_reports_no_issues() {
        let report = run_diagnostics(&healthy_snapshot());
        assert!(report.is_healthy());
        assert!(!report.has_errors());
        assert!(!report.has_warnings());
        assert!(report.issues.is_empty());
        assert_eq!(report.component_summary.total_entities, 3);
        assert_eq!(report.component_summary.active_entities, 2);
        assert_eq!(report.component_summary.inactive_entities, 1);
        assert_eq!(report.component_summary.root_entities, 1);
        assert_eq!(report.component_summary.unique_types(), 4);
        assert_eq!(
            report.component_summary.top_components(2),
            vec![("Transform", 3), ("Camera", 1)]
        );
    }

    #[test]
    fn empty_scene_is_healthy() {
        let scene = SceneSnapshot::new("Empty");
        let report = run_diagnostics(&scene);
        assert!(report.is_healthy());
        assert_eq!(report.component_summary.total_entities, 0);
        assert_eq!(report.component_summary.unique_types(), 0);
    }

    #[test]
    fn detects_nan_and_inf_transforms() {
        let mut scene = SceneSnapshot::new("BadTransforms");
        scene.add_entity(
            EntityRecord::new(1, "NaNPos").with_transform(TransformSample {
                translation: Vec3::new(f32::NAN, 0.0, 0.0),
                ..TransformSample::default()
            }),
        );
        scene.add_entity(
            EntityRecord::new(2, "InfRot").with_transform(TransformSample {
                rotation: Quat::from_xyzw(0.0, f32::INFINITY, 0.0, 1.0),
                ..TransformSample::default()
            }),
        );
        scene.add_entity(
            EntityRecord::new(3, "NegInfScale").with_transform(TransformSample {
                scale: Vec3::new(1.0, 1.0, f32::NEG_INFINITY),
                ..TransformSample::default()
            }),
        );

        let report = run_diagnostics(&scene);
        assert!(!report.is_healthy());
        assert_eq!(report.count_by_kind(DiagnosticKind::NonFiniteTransform), 3);
        assert_eq!(report.issues_for_entity(1).len(), 1);
        assert!(
            report.issues_for_entity(1)[0]
                .message
                .contains("translation")
        );
        assert!(report.issues_for_entity(2)[0].message.contains("rotation"));
        assert!(report.issues_for_entity(3)[0].message.contains("scale"));
    }

    #[test]
    fn detects_zero_scale_and_unnormalized_rotation() {
        let mut scene = SceneSnapshot::new("TransformWarnings");
        scene.add_entity(
            EntityRecord::new(1, "Flat").with_transform(TransformSample {
                scale: Vec3::new(1.0, 0.0, 1.0),
                ..TransformSample::default()
            }),
        );
        scene.add_entity(
            EntityRecord::new(2, "ScaledQuat").with_transform(TransformSample {
                rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 2.0),
                ..TransformSample::default()
            }),
        );

        let report = run_diagnostics(&scene);
        assert!(report.is_healthy()); // warnings only
        assert!(report.has_warnings());
        assert_eq!(report.count_by_kind(DiagnosticKind::ZeroScale), 1);
        assert_eq!(
            report.count_by_kind(DiagnosticKind::UnnormalizedRotation),
            1
        );

        let config = DiagnosticConfig {
            check_zero_scale: false,
            check_unnormalized_rotation: false,
            ..DiagnosticConfig::default()
        };
        let quiet_report = run_diagnostics_with_config(&scene, &config);
        assert!(quiet_report.issues.is_empty());
    }

    #[test]
    fn detects_orphan_and_self_parents() {
        let mut scene = SceneSnapshot::new("Hierarchy");
        scene.add_entity(EntityRecord::new(1, "Orphan").with_parent(999));
        scene.add_entity(EntityRecord::new(2, "SelfRef").with_parent(2));

        let report = run_diagnostics(&scene);
        assert!(!report.is_healthy());
        assert_eq!(report.count_by_kind(DiagnosticKind::OrphanParent), 1);
        assert_eq!(report.count_by_kind(DiagnosticKind::SelfParent), 1);
        assert_eq!(report.count_by_kind(DiagnosticKind::ParentCycle), 0);
    }

    #[test]
    fn detects_parent_cycles_once_per_cycle() {
        let mut scene = SceneSnapshot::new("Cycles");
        scene.add_entity(EntityRecord::new(10, "A").with_parent(11));
        scene.add_entity(EntityRecord::new(11, "B").with_parent(12));
        scene.add_entity(EntityRecord::new(12, "C").with_parent(10));
        // Valid branch attached to same scene
        scene.add_entity(EntityRecord::new(20, "Root"));
        scene.add_entity(EntityRecord::new(21, "Child").with_parent(20));

        let report = run_diagnostics(&scene);
        assert!(!report.is_healthy());
        assert_eq!(report.count_by_kind(DiagnosticKind::ParentCycle), 1);
    }

    #[test]
    fn detects_duplicate_ids() {
        let mut scene = SceneSnapshot::new("Dupes");
        scene.add_entity(EntityRecord::new(7, "First"));
        scene.add_entity(EntityRecord::new(7, "Second"));
        scene.add_entity(EntityRecord::new(7, "Third"));
        scene.add_entity(EntityRecord::new(8, "Unique"));

        let report = run_diagnostics(&scene);
        assert!(!report.is_healthy());
        assert_eq!(report.count_by_kind(DiagnosticKind::DuplicateEntityId), 1);
        let issue = &report.issues[0];
        assert_eq!(issue.entity_id, Some(7));
        assert!(issue.message.contains("3 times"));
    }

    #[test]
    fn detects_empty_names_and_metric_issues() {
        let mut scene = SceneSnapshot::new("MetricsAndNames");
        scene.add_entity(EntityRecord::new(1, "   "));
        scene.engine_metrics = EngineMetrics {
            fps: f32::NAN,
            frame_time_ms: 50.0,
            memory_mb: f32::INFINITY,
            draw_calls: 1200,
            active_physics_bodies: 40,
            pending_assets: 2,
        };

        let report = run_diagnostics(&scene);
        assert!(report.is_healthy());
        assert_eq!(report.count_by_kind(DiagnosticKind::EmptyName), 1);
        assert_eq!(report.count_by_kind(DiagnosticKind::NonFiniteMetric), 2);
        assert_eq!(report.count_by_kind(DiagnosticKind::HighFrameTime), 1);
    }

    #[test]
    fn markdown_and_json_reports_contain_expected_sections() {
        let mut scene = healthy_snapshot();
        scene.add_entity(EntityRecord::new(99, "Lost").with_parent(404));

        let report = run_diagnostics(&scene);
        let md = report.to_markdown();
        assert!(md.contains("# Diagnostic Report: TestScene"));
        assert!(md.contains("UNHEALTHY"));
        assert!(md.contains("## Engine Metrics"));
        assert!(md.contains("## Component Summary"));
        assert!(md.contains("| `Transform` | 3 |"));
        assert!(md.contains("## Issues"));
        assert!(md.contains("OrphanParent"));
        assert!(md.contains("Lost (#99)"));

        let json = report.to_json().expect("json serialization failed");
        let parsed: DiagnosticReport = serde_json::from_str(&json).expect("json round-trip failed");
        assert_eq!(parsed, report);

        let pretty = report
            .to_json_pretty()
            .expect("pretty json serialization failed");
        assert!(pretty.contains('\n'));
    }
}
