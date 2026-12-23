# Editor integration

Expose `pub mod next_48_async_asset_import;` in `cairn-tools/src/lib.rs`. No new dependencies are needed. In `cairn-editor/src/main.rs`, keep one queue per open project and use the existing `EditorState::job_system`.

```rust
use cairn_tools::next_48_async_asset_import::{ImportQueue, ImportOutcome};

let imports = ImportQueue::new(&project.root_dir, |bytes| {
    cairn_render::gltf_import::import_gltf_bytes(bytes, None).map(|mesh| mesh.warnings)
})?;
```

1. In `WindowEvent::DroppedFile`, accept `.glb` and `.gltf` case-insensitively. Replace the synchronous `import_glb_asset` call with `imports.enqueue(&state.job_system, source)`. Keep each returned ID or log the immediate error. Capacity is 32 including unread results. One worker processes models in FIFO order per queue.
2. Read `imports.progress(id)` each frame. Show stages and the actual byte count during `Writing`. Bind Cancel to `imports.cancel(id)`. A true return rules out publication. Packing, CPU decoding and synchronization run to their next checkpoint. Cancellation closes at `Publishing`.
3. Drain `while let Some(done) = imports.try_recv()` on the UI thread. Remove `done.id` from the UI. Only `ImportOutcome::Imported { relative_path, report }` should refresh the browser, clear the filter/selection and log `report.warnings`. Use `report.bytes` and `report.sha256` for asset metadata. Log `Failed(error)` with `done.source` and the error chain. `Cancelled` needs no project changes.
4. Drop the old queue before switching projects or dropping the pool. Waiting requests are discarded. An import already in `Publishing` can finish in the old project. Adapt the editor's import/reopen test to await the completion before listing assets.

The worker validates and stages exactly the packed GLB bytes. It preserves a GLB filename and maps `stem.gltf` to `assets/stem.glb`. Use a stable project directory with a real `assets` folder and hard-link support. A synced hidden sibling is linked under the final name in one operation. Existing names and unsupported filesystems fail without replacement. Ignore dot-prefixed staging files in watchers. Atomic visibility does not guarantee directory durability after a power loss.
