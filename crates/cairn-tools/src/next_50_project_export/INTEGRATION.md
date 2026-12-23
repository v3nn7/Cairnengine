# Saved project export

Expose `pub mod next_50_project_export;` in `cairn-tools/src/lib.rs` during central integration. No new dependencies. Keep the encrypted editor workflow separate.

```rust
use cairn_tools::next_50_project_export::{ExportOptions, ProjectPackage, export_project};

// source is the saved project directory or project.cairn.
// output and staging are distinct new directories under existing, trusted parents.
let package = export_project(source, output, ExportOptions::default())?;
let manifest = package.manifest();

// On a later launch, verify both files before staging for filesystem loaders.
let checked = ProjectPackage::open(output)?;
let descriptor = checked.materialize_new(staging)?;
```

Pass `descriptor` to `cairn-app --project <descriptor>`. In-process callers can use `checked.entry_scene()?` and `checked.archive().read_entry_verified(path)?`. The current renderer and audio loader need the staged project root. Use `pak_builder::PakReader` for this indexed format. The legacy `pak::PakArchive` has a different layout.

- Hub outputs are `assets.pak` and `pak_manifest.json` (schema 1). The manifest records project and engine versions, entry scene, archive SHA-256 and sorted TOC rows with direct dependencies and FNV-1a checksums. The Hub owns its separate platform plan and binaries.
- `project.cairn` links to the entry scene and `extra_roots`. Scene meshes, audio clips, local glTF buffer/image URIs and optional `database` GUID edges are followed transitively. GLBs must pass Cairn's existing portable GLB checks. Supply paths for dynamic assets and scripts explicitly. Reference paths must stay inside the project.
- Use a saved, stable source tree. Output is reproducible for identical file bytes, normalized roots and dependency edges. Packaging is in memory. Export writes the manifest last. On an I/O error a partial directory may remain. Neither export nor staging replaces an existing directory. Checksums detect corruption and do not authenticate publishers.
