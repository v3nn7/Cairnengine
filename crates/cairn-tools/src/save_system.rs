//! Versioned save slot metadata manager with sequential schema migrations and
//! FNV-1a 64-bit checksum verification.
//!
//! This module is intentionally pure in-memory and storage-backend agnostic:
//! callers serialize/deserialize [`SaveEnvelope`] instances via JSON (or persist
//! them however they prefer) while this module enforces slot ID validation,
//! deterministic integrity checks, and ordered `v -> v + 1` migrations.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Standard FNV-1a 64-bit offset basis.
pub const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// Standard FNV-1a 64-bit prime.
pub const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Computes the 64-bit FNV-1a hash of the provided byte slice.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_64_OFFSET_BASIS;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV1A_64_PRIME);
    }
    hash
}

/// Computes the 64-bit FNV-1a hash formatted as 16 lowercase hexadecimal digits.
#[must_use]
pub fn fnv1a_64_hex(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a_64(bytes))
}

/// Validates a save slot identifier.
///
/// Valid identifiers are non-empty and contain only ASCII alphanumeric
/// characters, hyphens (`-`), or underscores (`_`).
pub fn validate_slot_id(slot_id: &str) -> Result<(), SaveError> {
    if slot_id.is_empty()
        || !slot_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(SaveError::InvalidSlotId(slot_id.to_owned()));
    }
    Ok(())
}

/// Errors returned by the save slot manager, envelope verification, and
/// migration pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Requested save slot does not exist.
    SlotNotFound(String),
    /// Save slot identifier failed validation.
    InvalidSlotId(String),
    /// FNV-1a checksum did not match the envelope's canonical content.
    ChecksumMismatch {
        /// Identifier of the affected save slot.
        slot_id: String,
        /// Checksum recorded in the envelope.
        expected: u64,
        /// Checksum computed from the envelope's metadata and payload.
        actual: u64,
    },
    /// Save data schema version is newer than the pipeline supports.
    FutureSchemaVersion {
        /// Schema version found in the save envelope.
        found: u32,
        /// Latest schema version supported by the pipeline.
        current: u32,
    },
    /// A required sequential migration step is not registered.
    MissingMigration {
        /// Source schema version.
        from: u32,
        /// Expected destination schema version (`from + 1`).
        to: u32,
    },
    /// A registered migration step returned an error.
    MigrationFailed {
        /// Source schema version.
        from: u32,
        /// Destination schema version (`from + 1`).
        to: u32,
        /// Error description returned by the migration step.
        reason: String,
    },
    /// JSON serialization or deserialization failed.
    Serialization(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SlotNotFound(id) => write!(f, "save slot not found: '{id}'"),
            Self::InvalidSlotId(id) => write!(
                f,
                "invalid save slot id '{id}': must be non-empty ASCII alphanumeric, '-' or '_'"
            ),
            Self::ChecksumMismatch {
                slot_id,
                expected,
                actual,
            } => write!(
                f,
                "checksum mismatch for slot '{slot_id}': expected {expected:016x}, got {actual:016x}"
            ),
            Self::FutureSchemaVersion { found, current } => write!(
                f,
                "save schema version {found} is newer than supported version {current}"
            ),
            Self::MissingMigration { from, to } => {
                write!(f, "missing save migration step from v{from} to v{to}")
            }
            Self::MigrationFailed { from, to, reason } => {
                write!(f, "save migration v{from} -> v{to} failed: {reason}")
            }
            Self::Serialization(msg) => write!(f, "save serialization error: {msg}"),
        }
    }
}

impl std::error::Error for SaveError {}

/// Metadata describing a single save slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSlotMetadata {
    /// Stable, unique slot identifier (ASCII alphanumeric, `-`, `_`).
    pub slot_id: String,
    /// Human-readable display label shown in slot selection UIs.
    pub display_name: String,
    /// Schema version of the accompanying payload.
    pub schema_version: u32,
    /// Unix timestamp (seconds) when the slot was initially created.
    pub created_at_unix_secs: u64,
    /// Unix timestamp (seconds) when the slot was last updated.
    pub updated_at_unix_secs: u64,
    /// Accumulated playtime in seconds.
    pub playtime_secs: u64,
    /// Identifier of the active scene/level.
    pub level_id: String,
    /// Arbitrary sorted key/value tags (e.g., difficulty, chapter, build id).
    #[serde(default)]
    pub tags: BTreeMap<String, String>,
}

impl SaveSlotMetadata {
    /// Creates new metadata with sensible defaults for timestamps, playtime,
    /// and tags.
    #[must_use]
    pub fn new(
        slot_id: impl Into<String>,
        display_name: impl Into<String>,
        schema_version: u32,
        level_id: impl Into<String>,
    ) -> Self {
        Self {
            slot_id: slot_id.into(),
            display_name: display_name.into(),
            schema_version,
            created_at_unix_secs: 0,
            updated_at_unix_secs: 0,
            playtime_secs: 0,
            level_id: level_id.into(),
            tags: BTreeMap::new(),
        }
    }
}

/// Integrity-protected container combining [`SaveSlotMetadata`], a JSON
/// payload, and an FNV-1a 64-bit checksum.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveEnvelope {
    /// Slot metadata covered by `checksum`.
    pub metadata: SaveSlotMetadata,
    /// Versioned save data payload covered by `checksum`.
    pub payload: Value,
    /// FNV-1a 64-bit checksum of the canonicalized metadata and payload.
    pub checksum: u64,
}

impl SaveEnvelope {
    /// Builds a new envelope and computes its initial FNV-1a checksum.
    pub fn new(metadata: SaveSlotMetadata, payload: Value) -> Result<Self, SaveError> {
        validate_slot_id(&metadata.slot_id)?;
        let mut envelope = Self {
            metadata,
            payload,
            checksum: 0,
        };
        envelope.refresh_checksum()?;
        Ok(envelope)
    }

    /// Computes the canonical FNV-1a 64-bit checksum over `metadata` and
    /// `payload`.
    pub fn compute_checksum(&self) -> Result<u64, SaveError> {
        let metadata_value = serde_json::to_value(&self.metadata)
            .map_err(|e| SaveError::Serialization(e.to_string()))?;
        let mut bytes = Vec::with_capacity(256);
        write_canonical_json(&metadata_value, &mut bytes)?;
        bytes.push(0x1f); // ASCII unit separator between metadata and payload
        write_canonical_json(&self.payload, &mut bytes)?;
        Ok(fnv1a_64(&bytes))
    }

    /// Verifies that the stored checksum matches the computed canonical
    /// checksum.
    pub fn verify_checksum(&self) -> Result<(), SaveError> {
        let actual = self.compute_checksum()?;
        if actual != self.checksum {
            return Err(SaveError::ChecksumMismatch {
                slot_id: self.metadata.slot_id.clone(),
                expected: self.checksum,
                actual,
            });
        }
        Ok(())
    }

    /// Recomputes and updates `self.checksum` in place.
    pub fn refresh_checksum(&mut self) -> Result<u64, SaveError> {
        let sum = self.compute_checksum()?;
        self.checksum = sum;
        Ok(sum)
    }

    /// Serializes the envelope to pretty-printed JSON.
    pub fn to_json(&self) -> Result<String, SaveError> {
        serde_json::to_string_pretty(self).map_err(|e| SaveError::Serialization(e.to_string()))
    }

    /// Deserializes an envelope from JSON without verifying its checksum.
    pub fn from_json_unchecked(json: &str) -> Result<Self, SaveError> {
        serde_json::from_str(json).map_err(|e| SaveError::Serialization(e.to_string()))
    }

    /// Deserializes an envelope from JSON, validates its slot ID, and verifies
    /// its FNV-1a checksum.
    pub fn from_json_verified(json: &str) -> Result<Self, SaveError> {
        let envelope = Self::from_json_unchecked(json)?;
        validate_slot_id(&envelope.metadata.slot_id)?;
        envelope.verify_checksum()?;
        Ok(envelope)
    }
}

/// Writes canonical JSON with lexicographically sorted object keys so that
/// checksums are deterministic regardless of `serde_json` feature flags.
fn write_canonical_json(value: &Value, out: &mut Vec<u8>) -> Result<(), SaveError> {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
            out.push(b'{');
            for (idx, (key, val)) in entries.into_iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                let encoded_key =
                    serde_json::to_vec(key).map_err(|e| SaveError::Serialization(e.to_string()))?;
                out.extend_from_slice(&encoded_key);
                out.push(b':');
                write_canonical_json(val, out)?;
            }
            out.push(b'}');
            Ok(())
        }
        Value::Array(items) => {
            out.push(b'[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                write_canonical_json(item, out)?;
            }
            out.push(b']');
            Ok(())
        }
        _ => {
            let encoded =
                serde_json::to_vec(value).map_err(|e| SaveError::Serialization(e.to_string()))?;
            out.extend_from_slice(&encoded);
            Ok(())
        }
    }
}

/// Boxed migration callback transforming metadata and payload from `v` to `v + 1`.
type MigrationFn =
    Box<dyn Fn(&mut SaveSlotMetadata, &mut Value) -> Result<(), String> + Send + Sync>;

struct MigrationStep {
    from_version: u32,
    description: String,
    transform: MigrationFn,
}

/// Sequential schema migration pipeline executing registered `v -> v + 1` steps
/// in order until a save envelope reaches `current_version`.
pub struct MigrationPipeline {
    current_version: u32,
    steps: BTreeMap<u32, MigrationStep>,
}

impl fmt::Debug for MigrationPipeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MigrationPipeline")
            .field("current_version", &self.current_version)
            .field(
                "registered_from_versions",
                &self.steps.keys().collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl MigrationPipeline {
    /// Creates a new pipeline targeting `current_version`.
    #[must_use]
    pub fn new(current_version: u32) -> Self {
        Self {
            current_version,
            steps: BTreeMap::new(),
        }
    }

    /// Returns the target schema version for this pipeline.
    #[must_use]
    pub fn current_version(&self) -> u32 {
        self.current_version
    }

    /// Registers (or replaces) the migration step from `from_version` to
    /// `from_version + 1`.
    pub fn register<F>(
        &mut self,
        from_version: u32,
        description: impl Into<String>,
        transform: F,
    ) -> &mut Self
    where
        F: Fn(&mut SaveSlotMetadata, &mut Value) -> Result<(), String> + Send + Sync + 'static,
    {
        self.steps.insert(
            from_version,
            MigrationStep {
                from_version,
                description: description.into(),
                transform: Box::new(transform),
            },
        );
        self
    }

    /// Returns `true` if a step starting at `from_version` is registered.
    #[must_use]
    pub fn has_step(&self, from_version: u32) -> bool {
        self.steps.contains_key(&from_version)
    }

    /// Lists all registered migration steps in ascending version order as
    /// `(from_version, to_version, description)`.
    #[must_use]
    pub fn registered_steps(&self) -> Vec<(u32, u32, &str)> {
        self.steps
            .values()
            .map(|step| {
                (
                    step.from_version,
                    step.from_version.saturating_add(1),
                    step.description.as_str(),
                )
            })
            .collect()
    }

    /// Returns `true` if a save at `from_version` can be sequentially migrated
    /// to `current_version`.
    #[must_use]
    pub fn can_migrate(&self, from_version: u32) -> bool {
        if from_version > self.current_version {
            return false;
        }
        (from_version..self.current_version).all(|v| self.steps.contains_key(&v))
    }

    /// Verifies the envelope's checksum, validates that the full sequential
    /// migration path exists, runs each step in order, updates
    /// `schema_version`, and refreshes the envelope checksum.
    ///
    /// Returns the number of migration steps applied (`0` when already at
    /// `current_version`).
    pub fn migrate(&self, envelope: &mut SaveEnvelope) -> Result<usize, SaveError> {
        envelope.verify_checksum()?;

        let start = envelope.metadata.schema_version;
        if start > self.current_version {
            return Err(SaveError::FutureSchemaVersion {
                found: start,
                current: self.current_version,
            });
        }
        if start == self.current_version {
            return Ok(0);
        }

        // Verify the entire chain exists before mutating the envelope.
        for version in start..self.current_version {
            if !self.steps.contains_key(&version) {
                return Err(SaveError::MissingMigration {
                    from: version,
                    to: version.saturating_add(1),
                });
            }
        }

        let mut applied = 0usize;
        for version in start..self.current_version {
            let next = version.saturating_add(1);
            let step = &self.steps[&version];
            (step.transform)(&mut envelope.metadata, &mut envelope.payload).map_err(|reason| {
                SaveError::MigrationFailed {
                    from: version,
                    to: next,
                    reason,
                }
            })?;
            envelope.metadata.schema_version = next;
            applied += 1;
        }

        envelope.refresh_checksum()?;
        Ok(applied)
    }
}

/// Summary of a [`SaveSlotManager::migrate_all`] operation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MigrationReport {
    /// Total number of individual `v -> v + 1` steps executed across all slots.
    pub total_steps_applied: usize,
    /// Slot IDs that were upgraded to the current schema version.
    pub upgraded_slots: Vec<String>,
    /// Slot IDs that were already at the current schema version.
    pub skipped_slots: Vec<String>,
}

/// In-memory manager for versioned save slots backed by a [`MigrationPipeline`].
#[derive(Debug)]
pub struct SaveSlotManager {
    slots: BTreeMap<String, SaveEnvelope>,
    pipeline: MigrationPipeline,
}

impl SaveSlotManager {
    /// Creates an empty save slot manager using the provided migration pipeline.
    #[must_use]
    pub fn new(pipeline: MigrationPipeline) -> Self {
        Self {
            slots: BTreeMap::new(),
            pipeline,
        }
    }

    /// Returns the manager's current target schema version.
    #[must_use]
    pub fn current_version(&self) -> u32 {
        self.pipeline.current_version()
    }

    /// Returns the number of stored save slots.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` if no save slots are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Returns `true` if a slot with `slot_id` exists.
    #[must_use]
    pub fn exists(&self, slot_id: &str) -> bool {
        self.slots.contains_key(slot_id)
    }

    /// Creates or replaces a slot from metadata and payload, computing its
    /// FNV-1a checksum and returning the computed checksum.
    pub fn save(&mut self, metadata: SaveSlotMetadata, payload: Value) -> Result<u64, SaveError> {
        let envelope = SaveEnvelope::new(metadata, payload)?;
        self.save_envelope(envelope)
    }

    /// Stores a pre-built envelope after validating its slot ID and verifying
    /// its checksum.
    pub fn save_envelope(&mut self, envelope: SaveEnvelope) -> Result<u64, SaveError> {
        validate_slot_id(&envelope.metadata.slot_id)?;
        envelope.verify_checksum()?;
        let checksum = envelope.checksum;
        self.slots
            .insert(envelope.metadata.slot_id.clone(), envelope);
        Ok(checksum)
    }

    /// Returns a verified reference to the stored envelope without running
    /// migrations.
    pub fn load_raw(&self, slot_id: &str) -> Result<&SaveEnvelope, SaveError> {
        let envelope = self
            .slots
            .get(slot_id)
            .ok_or_else(|| SaveError::SlotNotFound(slot_id.to_owned()))?;
        envelope.verify_checksum()?;
        Ok(envelope)
    }

    /// Verifies the slot's checksum, runs any needed sequential migrations to
    /// bring it to [`Self::current_version`], and returns a reference to the
    /// up-to-date envelope.
    pub fn load(&mut self, slot_id: &str) -> Result<&SaveEnvelope, SaveError> {
        let envelope = self
            .slots
            .get_mut(slot_id)
            .ok_or_else(|| SaveError::SlotNotFound(slot_id.to_owned()))?;
        self.pipeline.migrate(envelope)?;
        Ok(envelope)
    }

    /// Removes and returns the envelope for `slot_id`.
    pub fn delete(&mut self, slot_id: &str) -> Result<SaveEnvelope, SaveError> {
        self.slots
            .remove(slot_id)
            .ok_or_else(|| SaveError::SlotNotFound(slot_id.to_owned()))
    }

    /// Returns references to all slot metadata ordered by most recently updated
    /// first, breaking ties by `slot_id` ascending.
    #[must_use]
    pub fn list_metadata(&self) -> Vec<&SaveSlotMetadata> {
        let mut items: Vec<&SaveSlotMetadata> =
            self.slots.values().map(|env| &env.metadata).collect();
        items.sort_by(|a, b| {
            b.updated_at_unix_secs
                .cmp(&a.updated_at_unix_secs)
                .then_with(|| a.slot_id.cmp(&b.slot_id))
        });
        items
    }

    /// Verifies checksums for every stored slot and returns any errors found.
    #[must_use]
    pub fn verify_all(&self) -> Vec<(String, SaveError)> {
        let mut failures = Vec::new();
        for (slot_id, envelope) in &self.slots {
            if let Err(err) = envelope.verify_checksum() {
                failures.push((slot_id.clone(), err));
            }
        }
        failures
    }

    /// Migrates every stored slot to [`Self::current_version`], returning a
    /// summary report.
    pub fn migrate_all(&mut self) -> Result<MigrationReport, SaveError> {
        let mut report = MigrationReport::default();
        for (slot_id, envelope) in &mut self.slots {
            let steps = self.pipeline.migrate(envelope)?;
            if steps > 0 {
                report.total_steps_applied += steps;
                report.upgraded_slots.push(slot_id.clone());
            } else {
                report.skipped_slots.push(slot_id.clone());
            }
        }
        Ok(report)
    }

    /// Exports a verified slot envelope as pretty-printed JSON.
    pub fn export_slot_json(&self, slot_id: &str) -> Result<String, SaveError> {
        self.load_raw(slot_id)?.to_json()
    }

    /// Imports an envelope from JSON, verifying its slot ID and checksum, and
    /// optionally migrating it to [`Self::current_version`].
    ///
    /// Returns the imported slot ID.
    pub fn import_slot_json(
        &mut self,
        json: &str,
        auto_migrate: bool,
    ) -> Result<String, SaveError> {
        let mut envelope = SaveEnvelope::from_json_verified(json)?;
        if auto_migrate {
            self.pipeline.migrate(&mut envelope)?;
        }
        let slot_id = envelope.metadata.slot_id.clone();
        self.slots.insert(slot_id.clone(), envelope);
        Ok(slot_id)
    }

    /// Provides mutable access to a stored envelope for testing or low-level
    /// tooling (e.g., simulating corruption before calling `verify_all`).
    #[cfg(test)]
    fn get_mut_unchecked(&mut self, slot_id: &str) -> Option<&mut SaveEnvelope> {
        self.slots.get_mut(slot_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_pipeline_v3() -> MigrationPipeline {
        let mut pipeline = MigrationPipeline::new(3);
        pipeline.register(1, "Add player stamina field", |_meta, payload| {
            let obj = payload
                .as_object_mut()
                .ok_or_else(|| "payload must be a JSON object".to_owned())?;
            obj.entry("stamina").or_insert_with(|| json!(100));
            Ok(())
        });
        pipeline.register(
            2,
            "Rename hp to health and tag migrated",
            |meta, payload| {
                let obj = payload
                    .as_object_mut()
                    .ok_or_else(|| "payload must be a JSON object".to_owned())?;
                if let Some(hp) = obj.remove("hp") {
                    obj.insert("health".to_owned(), hp);
                }
                meta.tags
                    .insert("migrated_from".to_owned(), "v2".to_owned());
                Ok(())
            },
        );
        pipeline
    }

    #[test]
    fn fnv1a_known_vectors_and_hex() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_64_hex(b"foobar"), "85944171f73967e8");
    }

    #[test]
    fn slot_id_validation() {
        assert!(validate_slot_id("slot-01_auto").is_ok());
        assert!(validate_slot_id("A").is_ok());
        assert!(matches!(
            validate_slot_id(""),
            Err(SaveError::InvalidSlotId(_))
        ));
        assert!(matches!(
            validate_slot_id("slot 1"),
            Err(SaveError::InvalidSlotId(_))
        ));
        assert!(matches!(
            validate_slot_id("../escape"),
            Err(SaveError::InvalidSlotId(_))
        ));
        assert!(matches!(
            validate_slot_id("dir/slot"),
            Err(SaveError::InvalidSlotId(_))
        ));
        assert!(matches!(
            validate_slot_id("dir\\slot"),
            Err(SaveError::InvalidSlotId(_))
        ));
    }

    #[test]
    fn canonical_json_checksum_is_key_order_independent() {
        let meta = SaveSlotMetadata::new("slot_1", "Slot 1", 1, "level_alpha");
        let payload_a = json!({"z": 1, "a": {"d": true, "b": [1, 2, 3]}});
        let payload_b = json!({"a": {"b": [1, 2, 3], "d": true}, "z": 1});

        let env_a = SaveEnvelope::new(meta.clone(), payload_a).expect("env_a");
        let env_b = SaveEnvelope::new(meta, payload_b).expect("env_b");
        assert_eq!(env_a.checksum, env_b.checksum);
    }

    #[test]
    fn envelope_round_trip_and_tamper_detection() {
        let mut meta = SaveSlotMetadata::new("slot_main", "Main Save", 3, "ruins_01");
        meta.playtime_secs = 420;
        let envelope =
            SaveEnvelope::new(meta, json!({"health": 80, "stamina": 95})).expect("envelope");
        let json_str = envelope.to_json().expect("serialize");
        let decoded = SaveEnvelope::from_json_verified(&json_str).expect("verify round-trip");
        assert_eq!(decoded, envelope);

        // Mutate payload without refreshing checksum.
        let mut tampered_payload = decoded.clone();
        tampered_payload.payload["health"] = json!(999);
        assert!(matches!(
            tampered_payload.verify_checksum(),
            Err(SaveError::ChecksumMismatch { .. })
        ));

        // Mutate metadata without refreshing checksum.
        let mut tampered_meta = decoded.clone();
        tampered_meta.metadata.display_name = "Hacked".to_owned();
        assert!(matches!(
            tampered_meta.verify_checksum(),
            Err(SaveError::ChecksumMismatch { .. })
        ));

        // Mutate checksum directly.
        let mut tampered_sum = decoded;
        tampered_sum.checksum ^= 1;
        let bad_json = tampered_sum.to_json().expect("serialize tampered");
        assert!(matches!(
            SaveEnvelope::from_json_verified(&bad_json),
            Err(SaveError::ChecksumMismatch { .. })
        ));
    }

    #[test]
    fn sequential_migration_v1_to_v3_and_noop() {
        let pipeline = sample_pipeline_v3();
        assert!(pipeline.can_migrate(1));
        assert!(pipeline.can_migrate(2));
        assert!(pipeline.can_migrate(3));
        assert!(!pipeline.can_migrate(4));
        assert_eq!(pipeline.registered_steps().len(), 2);

        let meta = SaveSlotMetadata::new("hero", "Hero", 1, "village");
        let mut envelope = SaveEnvelope::new(meta, json!({"hp": 75})).expect("envelope");

        let applied = pipeline.migrate(&mut envelope).expect("migrate");
        assert_eq!(applied, 2);
        assert_eq!(envelope.metadata.schema_version, 3);
        assert_eq!(envelope.payload["health"], json!(75));
        assert_eq!(envelope.payload["stamina"], json!(100));
        assert!(envelope.payload.get("hp").is_none());
        assert_eq!(
            envelope
                .metadata
                .tags
                .get("migrated_from")
                .map(String::as_str),
            Some("v2")
        );
        assert!(envelope.verify_checksum().is_ok());

        // Second migration is a no-op.
        let applied_again = pipeline.migrate(&mut envelope).expect("noop migrate");
        assert_eq!(applied_again, 0);
    }

    #[test]
    fn migration_rejects_future_version_missing_step_and_step_error() {
        // Future version.
        let pipeline = sample_pipeline_v3();
        let future_meta = SaveSlotMetadata::new("future", "Future", 5, "orbit");
        let mut future_env = SaveEnvelope::new(future_meta, json!({})).expect("future env");
        assert_eq!(
            pipeline.migrate(&mut future_env),
            Err(SaveError::FutureSchemaVersion {
                found: 5,
                current: 3
            })
        );

        // Missing intermediate step leaves envelope unmutated.
        let mut incomplete = MigrationPipeline::new(3);
        incomplete.register(1, "Step 1->2 only", |_meta, payload| {
            payload["touched"] = json!(true);
            Ok(())
        });
        assert!(!incomplete.can_migrate(1));
        let v1_meta = SaveSlotMetadata::new("gap", "Gap", 1, "cave");
        let mut v1_env = SaveEnvelope::new(v1_meta, json!({})).expect("v1 env");
        assert_eq!(
            incomplete.migrate(&mut v1_env),
            Err(SaveError::MissingMigration { from: 2, to: 3 })
        );
        assert_eq!(v1_env.metadata.schema_version, 1);
        assert!(v1_env.payload.get("touched").is_none());

        // Failing step reports MigrationFailed.
        let mut failing = MigrationPipeline::new(2);
        failing.register(1, "Always fails", |_meta, _payload| Err("boom".to_owned()));
        let fail_meta = SaveSlotMetadata::new("fail", "Fail", 1, "pit");
        let mut fail_env = SaveEnvelope::new(fail_meta, json!({})).expect("fail env");
        assert_eq!(
            failing.migrate(&mut fail_env),
            Err(SaveError::MigrationFailed {
                from: 1,
                to: 2,
                reason: "boom".to_owned()
            })
        );
    }

    #[test]
    fn manager_crud_ordering_verify_migrate_and_json_io() {
        let mut manager = SaveSlotManager::new(sample_pipeline_v3());
        assert!(manager.is_empty());
        assert_eq!(manager.current_version(), 3);

        let mut old_meta = SaveSlotMetadata::new("slot_b", "Old Slot", 1, "crypt");
        old_meta.updated_at_unix_secs = 100;
        manager.save(old_meta, json!({"hp": 40})).expect("save old");

        let mut new_meta = SaveSlotMetadata::new("slot_a", "New Slot", 3, "citadel");
        new_meta.updated_at_unix_secs = 200;
        manager
            .save(new_meta, json!({"health": 100, "stamina": 100}))
            .expect("save new");

        assert_eq!(manager.len(), 2);
        assert!(manager.exists("slot_a"));
        assert!(!manager.exists("missing"));

        let listed = manager.list_metadata();
        assert_eq!(listed[0].slot_id, "slot_a");
        assert_eq!(listed[1].slot_id, "slot_b");

        // Export before migration, then migrate all.
        let exported_v1 = manager.export_slot_json("slot_b").expect("export v1");
        let report = manager.migrate_all().expect("migrate all");
        assert_eq!(report.total_steps_applied, 2);
        assert_eq!(report.upgraded_slots, vec!["slot_b"]);
        assert_eq!(report.skipped_slots, vec!["slot_a"]);

        let loaded = manager.load("slot_b").expect("load migrated");
        assert_eq!(loaded.metadata.schema_version, 3);
        assert_eq!(loaded.payload["health"], json!(40));

        // Import the old v1 JSON under auto-migrate.
        let imported_id = manager
            .import_slot_json(&exported_v1, true)
            .expect("import auto migrate");
        assert_eq!(imported_id, "slot_b");
        assert_eq!(
            manager
                .load_raw("slot_b")
                .expect("load_raw")
                .metadata
                .schema_version,
            3
        );

        // Simulate corruption and confirm verify_all flags it.
        manager
            .get_mut_unchecked("slot_a")
            .expect("slot_a mut")
            .payload["health"] = json!(1);
        let failures = manager.verify_all();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].0, "slot_a");
        assert!(matches!(failures[0].1, SaveError::ChecksumMismatch { .. }));

        // Delete removes the slot.
        let removed = manager.delete("slot_a").expect("delete");
        assert_eq!(removed.metadata.slot_id, "slot_a");
        assert_eq!(manager.len(), 1);
        assert!(matches!(
            manager.delete("slot_a"),
            Err(SaveError::SlotNotFound(_))
        ));
    }
}
