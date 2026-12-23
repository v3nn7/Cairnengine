# Scene file integration

1. In `cairn-scene/src/lib.rs` export `pub mod next_38_save_migrations;`. No manifest change is needed.
2. In `scene.rs`, alias that module as `files`. Delegate the body of `Scene::load(path)` to `Ok(files::load(path, files::ReadPolicy::AllowLegacy)?.scene)` and `Scene::save(&self, path)` to `files::save(path, self)`. Keep the editor’s path and Play Mode guards. Leave project manifests and the separate `cairn_tools::save_system` slot format unchanged.
3. In `cairn-app/src/main.rs`, route the raw scene string from a .carin bundle through `files::decode(scene_json.as_bytes(), policy)`. For live reload use `files::load_into(path, &mut scene, policy)` and update dependent runtime state only on success. Propagate failures, including checksum failures, without retrying with plain serde.

For game slots, keep the existing `SaveSlotManager` and its registered migrations. In a caller that depends on both crates, use `files::read_save_with(path, |b| Ok(slots.import_slot_json(std::str::from_utf8(b)?, true)?))?`. This verifies the envelope and migrates a private candidate before insertion. Publish `slots.export_slot_json(id)?` via `cairn_base::atomic_write` within `files::MAX_SAVE_BYTES`.

Use `AllowLegacy` for imports. Unversioned JSON receives existing serde defaults and a missing `next_id` becomes one greater than the largest entity ID (1 for an empty scene). A stored counter must be valid. `Source::Legacy` reports whether it was rebuilt. Reading never edits the file. An explicit save upgrades it. Use `RequireChecksum` when a protected generation is expected, since removing both metadata fields makes the file indistinguishable from a legacy scene.

V1 keeps the scene flat and adds `schema_version: 1` and a 16-digit lowercase hex `checksum`. Compute `state_snapshot::snapshot_checksum(1, bytes)` over compact serde_json payload bytes after removing those two fields and recursively sorting object keys. Arrays retain order. The checksum detects accidental changes and provides no authentication. Older readers ignore both fields and older writers discard them. Only fields modeled by `Scene` survive a save.

Files are limited to 64 MiB. Readers open a single handle and writers must replace the complete file using `cairn_base::atomic_write` on a filesystem with atomic rename. In-place overwrites, power-loss durability and writer conflict resolution are outside this contract.

After registration, run `cargo test -p cairn-scene next_38_save_migrations` as part of central verification.
