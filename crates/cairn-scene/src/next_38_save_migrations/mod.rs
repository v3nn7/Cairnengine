//! Versioned, single-file scene persistence. The extra fields are ignored by older Scene readers.
//! See INTEGRATION.md for the reader/writer contract and the limits of integrity checks.

use crate::{
    scene::Scene,
    scene_patch::{EntitySnapshot, SceneSnapshot},
    state_snapshot::snapshot_checksum,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::{fs::File, io::Read, path::Path};

pub const SCHEMA_VERSION: u64 = 1;
/// Upper bound for the on-disk representation, including metadata and whitespace.
pub const MAX_SAVE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadPolicy {
    /// Accept pre-versioning .cairn files. They have no integrity evidence.
    AllowLegacy,
    /// Use when a file is known to have already been saved in the protected format.
    RequireChecksum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Legacy { rebuilt_next_id: bool },
    VerifiedV1,
}

#[derive(Debug)]
pub struct LoadedScene {
    pub scene: Scene,
    pub source: Source,
}

// A projection keeps next_id private in Scene. Serde rejects duplicate reserved fields.
// Missing means legacy. Explicit null or the wrong type must never select that path.
#[derive(Deserialize)]
struct Header {
    #[serde(default, deserialize_with = "present")]
    schema_version: Option<u64>,
    #[serde(default, deserialize_with = "present")]
    checksum: Option<String>,
    #[serde(default, deserialize_with = "present")]
    next_id: Option<u64>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Serialize)]
struct Versioned<'a> {
    schema_version: u64,
    checksum: String,
    #[serde(flatten)]
    scene: &'a Scene,
}

// Hash the actual JSON numbers produced by the Scene serializer. Converting an f32
// directly to Value would first widen it to f64 and could change its decimal spelling.
fn checksum(payload: &mut Value) -> Result<String> {
    payload.sort_all_objects();
    let canonical = serde_json::to_vec(payload)?;
    Ok(format!(
        "{:016x}",
        snapshot_checksum(SCHEMA_VERSION, &canonical)
    ))
}

fn check_size(size: usize) -> Result<()> {
    ensure!(
        size <= MAX_SAVE_BYTES,
        "save file exceeds {MAX_SAVE_BYTES} bytes"
    );
    Ok(())
}

fn validate(scene: &Scene, next_id: u64) -> Result<()> {
    ensure!(
        next_id > 0 && next_id < u64::MAX,
        "invalid or exhausted scene next_id {next_id}"
    );
    let mut graph = SceneSnapshot::new();
    for e in &scene.entities {
        ensure!(
            e.id < next_id,
            "next_id {next_id} collides with or precedes entity {}",
            e.id
        );
        // The patch validator needs only IDs and edges, not copied names or components.
        let node = EntitySnapshot::new(e.id, "").with_parent(e.parent_id);
        ensure!(
            graph.insert_entity(node).is_none(),
            "duplicate entity ID {}",
            e.id
        );
    }
    graph
        .validate_hierarchy()
        .context("invalid scene hierarchy")?;
    scene
        .validate_animators()
        .context("invalid play_animators")?;
    if let Some(timeline) = &scene.play_timeline {
        timeline
            .validate()
            .map_err(anyhow::Error::msg)
            .context("invalid play_timeline")?;
    }
    Ok(())
}

// JSON may contain finite f64 values that overflow the engine's f32 components.
fn check_numbers(value: &Value) -> Result<()> {
    match value {
        Value::Number(n) if n.is_f64() => {
            ensure!(
                n.as_f64().is_some_and(|v| (v as f32).is_finite()),
                "scene number out of f32 range"
            );
        }
        Value::Array(items) => items.iter().try_for_each(check_numbers)?,
        Value::Object(map) => map.values().try_for_each(check_numbers)?,
        _ => {}
    }
    Ok(())
}

/// Upgrade a missing allocator only. Preserve a valid high-water mark, including
/// IDs of deleted entities. Malformed or colliding explicit IDs fail validation.
fn migrate_v0(payload: &Value, bytes: &[u8]) -> Result<(Scene, u64)> {
    let entities = payload
        .get("entities")
        .and_then(Value::as_array)
        .context("missing legacy entities")?;
    let mut max_id = 0;
    for entity in entities {
        let id = entity
            .get("id")
            .and_then(Value::as_u64)
            .context("invalid legacy entity ID")?;
        max_id = max_id.max(id);
    }
    let next = max_id.checked_add(1).context("legacy entity ID overflow")?;
    // Add only the missing member to the original object stream. A Value round trip
    // would silently merge duplicate ID, name, or component fields before validation.
    let fields = bytes
        .trim_ascii_start()
        .strip_prefix(b"{")
        .context("expected a scene object")?;
    let prefix = format!("{{\"next_id\":{next},");
    let scene =
        serde_json::from_reader(prefix.as_bytes().chain(fields)).context("invalid legacy scene")?;
    Ok((scene, next))
}

/// Read JSON from one immutable byte slice, including a scene embedded in a bundle.
/// Never retry a failed versioned file as legacy and never write during migration.
pub fn decode(bytes: &[u8], policy: ReadPolicy) -> Result<LoadedScene> {
    check_size(bytes.len())?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    ensure!(
        bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'),
        "expected a scene object"
    );
    let header: Header = serde_json::from_slice(bytes).context("invalid scene header or JSON")?;
    let source = match (header.schema_version, &header.checksum) {
        (None, None) => {
            ensure!(
                policy == ReadPolicy::AllowLegacy,
                "unverified legacy scene rejected"
            );
            Source::Legacy {
                rebuilt_next_id: header.next_id.is_none(),
            }
        }
        (Some(SCHEMA_VERSION), Some(_)) => Source::VerifiedV1,
        (Some(version), _) if version != SCHEMA_VERSION => {
            bail!("unsupported scene schema version {version}")
        }
        _ => bail!("incomplete scene integrity metadata"),
    };

    let mut payload: Value = serde_json::from_slice(bytes)?;
    if let Some(expected) = header.checksum {
        let fields = payload.as_object_mut().context("expected a scene object")?;
        fields.remove("schema_version");
        fields.remove("checksum");
        let actual = checksum(&mut payload)?;
        ensure!(actual == expected, "scene checksum mismatch");
    }
    check_numbers(&payload)?;
    let (scene, next_id) = match (source, header.next_id) {
        (Source::Legacy { .. }, None) => migrate_v0(&payload, bytes)?,
        (_, Some(next)) => {
            // Deserialize the original text so duplicate Scene/Entity fields are rejected.
            drop(payload);
            (
                serde_json::from_slice(bytes).context("invalid scene data")?,
                next,
            )
        }
        (Source::VerifiedV1, None) => bail!("missing next_id in versioned scene"),
    };
    validate(&scene, next_id)?;
    Ok(LoadedScene { scene, source })
}

/// Serialize a checked scene while retaining the original flat .cairn JSON schema.
pub fn encode(scene: &Scene) -> Result<Vec<u8>> {
    let payload = serde_json::to_vec(scene)?;
    check_size(payload.len())?;
    // JSON serialization maps NaN and infinities to null. Do not publish unreadable data.
    serde_json::from_slice::<Scene>(&payload).context("scene cannot round-trip through JSON")?;
    let mut document: Value = serde_json::from_slice(&payload)?;
    drop(payload);
    let next_id = document
        .get("next_id")
        .and_then(Value::as_u64)
        .context("missing scene next_id")?;
    validate(scene, next_id)?;
    let checksum = checksum(&mut document)?;
    drop(document);
    let bytes = serde_json::to_vec_pretty(&Versioned {
        schema_version: SCHEMA_VERSION,
        checksum,
        scene,
    })?;
    check_size(bytes.len())?;
    Ok(bytes)
}

/// Re-seal a verified scene document after a deliberate normalization of its
/// JSON paths/metadata. The caller must decode and verify the original bytes
/// first. Unknown fields survive; the exact edited document is checked again.
pub fn reencode_verified_document(mut document: Value) -> Result<Vec<u8>> {
    let fields = document.as_object_mut().context("expected scene object")?;
    ensure!(
        fields.get("schema_version").and_then(Value::as_u64) == Some(SCHEMA_VERSION),
        "not a versioned scene document"
    );
    fields.remove("schema_version");
    fields.remove("checksum");
    let digest = checksum(&mut document)?;
    let fields = document.as_object_mut().unwrap();
    fields.insert("schema_version".into(), SCHEMA_VERSION.into());
    fields.insert("checksum".into(), digest.into());
    let bytes = serde_json::to_vec_pretty(&document)?;
    decode(&bytes, ReadPolicy::RequireChecksum)?;
    Ok(bytes)
}

fn read_generation(file: File) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_SAVE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    check_size(bytes.len())?;
    Ok(bytes)
}

/// Read one generation, then run the caller's verifier and migration on the complete bytes.
/// The callback owns format validation and must keep changes private until success. This
/// lets cairn-tools use its existing SaveSlotManager without a reverse crate dependency.
pub fn read_save_with<T>(
    path: &Path,
    verify_and_migrate: impl FnOnce(&[u8]) -> Result<T>,
) -> Result<T> {
    let file =
        File::open(path).with_context(|| format!("failed to open save {}", path.display()))?;
    let bytes =
        read_generation(file).with_context(|| format!("failed to read save {}", path.display()))?;
    verify_and_migrate(&bytes).with_context(|| format!("failed to load save {}", path.display()))
}

/// A single open handle pins one generation across sibling-temp-file replacements.
pub fn load(path: &Path, policy: ReadPolicy) -> Result<LoadedScene> {
    read_save_with(path, |bytes| decode(bytes, policy))
}

/// Successful validation is the only commit point. Errors preserve the entire live scene.
pub fn load_into(path: &Path, live: &mut Scene, policy: ReadPolicy) -> Result<Source> {
    let loaded = load(path, policy)?;
    *live = loaded.scene;
    Ok(loaded.source)
}

/// Publish the data and checksum in one atomic replacement, with no separate sidecar.
pub fn save(path: &Path, scene: &Scene) -> Result<()> {
    let bytes =
        encode(scene).with_context(|| format!("failed to encode scene {}", path.display()))?;
    cairn_base::atomic_write(path, &bytes)
        .with_context(|| format!("failed to save scene {}", path.display()))
}

#[cfg(test)]
mod tests;
