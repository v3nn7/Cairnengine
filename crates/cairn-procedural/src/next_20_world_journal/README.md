# Voxel change journal

Expose `pub mod next_20_world_journal;` in `cairn-procedural/src/lib.rs` during central integration. The module uses the crate's current Serde dependencies and Rust file locks (Rust 1.89+). It owns one `TerrainRuntime`.

```rust
use cairn_procedural::{
    next_20_world_journal::WorldJournal,
    voxel_chunk::AIR_ID,
    voxel_world::{VoxelEdit, VoxelWorld},
};

fn start() -> Result<WorldJournal, Box<dyn std::error::Error>> {
    let mut journal = WorldJournal::create("terrain.cwj", VoxelWorld::new(42).snapshot())?;
    let expected = journal.revision();
    journal.commit(expected, &[VoxelEdit { position: [-1, -100, 16], value: AIR_ID }])?;
    Ok(journal)
}
```

- **Startup.** Import any valid `VoxelWorldSave` with `create` at revision 0. Resume with `WorldJournal::open(path)?`. Swap the running instance only on success. Drop old GPU and physics handles on swap, then use `journal.tick(...)` with the existing budgets and consume its normal `TerrainFrame`. Use `journal.runtime()` for queries. Persist custom palettes separately.
- **Editing.** Send up to 65,536 distinct cells per `commit(expected_revision, edits)`. A changed batch advances the durable revision by one after synchronous file sync. Unchanged edits are skipped. Batch brush gestures to limit stalls. On `StaleWriter` or `UncertainCommit`, reopen and reconcile before retrying. Keep the active file in place.
- **Recovery.** `WorldJournal::replay(path, None)?` validates through EOF under a shared lock. `Some(v)` validates through exactly revision v. Both return a `Checkpoint` whose `world` works with `VoxelWorld::from_snapshot`. For a torn tail use the reported `last_good` when present and create a new file from the recovered checkpoint. To compact, pause writers and call `WorldJournal::create(new_path, journal.checkpoint())?`. This preserves the revision and leaves earlier history in the original file.
- **Storage.** Use an existing directory on a filesystem supporting hard links and file locks. Creation publishes a synced sibling by a non-overwriting hard link. Format 1 starts with `CVOXJRNL` and a little-endian u16 version. Frames hold a little-endian u64 revision, u32 JSON byte count, payload and u32 chained CRC-32. The first payload is a sparse save (64 MiB limit). Later payloads are sorted `VoxelEdit` arrays (6 MiB limit). CRC detects accidental damage. Keep an external expected revision if loss of a complete suffix must be detected.
