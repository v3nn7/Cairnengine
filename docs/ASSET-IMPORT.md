# Incremental model import

From the workspace root, point the existing asset tool at a directory of source models and a **separate, dedicated** cache:

```sh
cargo run -p cairn-tools --bin cairn-assets -- sync path/to/assets path/to/model-cache --json
```

The source directory and cache cannot overlap. The cache's parent must already exist. The command recursively finds glTF/GLB models, packs local buffers and PNG/JPEG textures into normal, self-contained GLBs, and runs Cairn's existing static mesh and metallic-roughness material checks. It does not modify the source directory, scene or editor settings. Non-model files matter only when a model references them. This is a headless import command, not an editor watcher or a native GPU texture compressor.

- `index.json` maps each source pathname (relative, with forward slashes) to its source/resource SHA-256 fingerprints, warnings and output SHA-256. Open `objects/<sha256>.glb` using the regular model importer. Identical output across models shares an object. Absolute paths and timestamps do not enter the index.
- A warm sync checks content, including referenced external files and the cached artifact, before skipping validation/packing. A cache miss or corrupt artifact is recooked. Pass `--force` to revalidate and reimport every source even on a cache hit. Removing or renaming a source removes its former entry on a successful run. Objects not in the index are retained, so old readers continue working; automatic garbage collection is not enabled.
- A bad source produces diagnostics keyed by relative model path. The whole previous index remains live if any asset fails. `--strict` also rejects warnings (including cached warnings). Unreferenced cooked objects can remain from interrupted/rejected runs. A broken or unknown index is not silently discarded: use a new cache directory to rebuild. A per-cache exclusive file lock serializes writers.
- Source and output files are limited to 512 MiB each. Geometry and image container validation is not full pixel decoding or GPU/runtime verification. Existing commands (`check`, `pack`, `maps`), registry GUIDs, project files and runtime formats remain unchanged.
