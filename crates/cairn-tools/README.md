# Cairn asset tools

Use `cairn-assets` before dropping a model into the editor or sharing a project.
From the repository root, check the Stone Arch example, then scan a whole
project with machine-readable output.

```powershell
cargo run --locked -j 1 -p cairn-tools --bin cairn-assets -- check examples/stone-arch/assets/arch.glb
.\target\debug\cairn-assets.exe check examples/stone-arch --strict --json
.\target\debug\cairn-assets.exe maps examples/stone-arch/assets/arch.glb target/arch-maps
```

## Build a portable model

Keep the source glTF, its single binary buffer, and textures together. Save to
a **new** path in an existing directory on a filesystem supporting hard links
(such as NTFS). The command validates the result before publishing it. It
refuses existing destinations, including the input. For example, use these
commands with your own paths.

```powershell
.\target\debug\cairn-assets.exe pack art/gate.gltf project/assets/gate.glb
.\target\debug\cairn-assets.exe check project/assets --json
```

- `pack` accepts `.gltf` and `.glb` with one buffer. It embeds relative local
  resources within the input directory, including percent-encoded paths, and
  base64 data URIs. Network paths, absolute paths, parent traversal and links
  resolving outside the directory are rejected. The source file and assembled
  binary buffer each have a 512 MiB limit.
- Existing self-contained GLBs are copied byte for byte. When adding resources,
  the tool appends aligned image views in image index order. Geometry and
  compressed image data are copied unchanged. It retains extras, extension
  payloads, names, samplers and unknown trailing GLB chunks. JSON whitespace and
  property order can change. Repacking does not bake transforms, resize maps
  or convert unsupported material features.
- `check` reads one GLB or recursively scans only GLBs in a directory. It
  never follows URIs in a model. Paths are relative to the scan root, use
  forward slashes and are sorted. A broken model does not hide later results.
- `maps` copies each embedded PNG/JPEG byte for byte to a **new** directory.
  File names start with the image index, followed by a sanitized label. The
  JSON report includes an `exported` list in the same order as `images`.
- `--strict` makes warnings fatal, including before saving. `--json` writes a
  stable report to standard output, with `passed`, error and warning counts,
  and `assets`. Each entry has its SHA-256, material factors and map bindings,
  image dimensions and hashes, and indexed diagnostics. Pack reports describe
  the candidate output. Exit code 0 means pass, 1 means a failed check, and 2
  means invalid usage, an empty scan, a conversion or file operation failure.
  Execution failures go to standard error.

## Reading a report

An error at `materials[1].pbrMetallicRoughness.baseColorTexture.index` means
the second material has a broken reference into `textures`. Follow each
texture's `source` to its `images` entry. Use sRGB for base color and linear
data for the packed green roughness, blue metallic and tangent-space normal
channels. Export UVs as `TEXCOORD_0` on every textured primitive. Tangents
are optional. The static shader uses opaque metallic-roughness materials.
Unsupported settings such as emissive and occlusion maps produce warnings.

The preflight checks the GLB container, buffer and accessor ranges, triangle
indices, material factors, samplers, UVs and embedded image structure. PNG
checks include chunk CRCs. JPEG checks cover frame and scan boundaries.
The 8,192-pixel side limit and 256 MiB RGBA8 budget apply to the static
pipeline. The report counts each image index referenced by supported
material slots once. Mesh totals count definitions before scene instancing.

This is a structural preflight. It does not decode pixels, judge channel
contents, evaluate the node graph or render the scene. Inspect the result
in the editor for final visual verification.

Run the self-contained regression tests with the following commands.

```powershell
cargo test --locked -j 1 -p cairn-tools --lib glb::
cargo test --locked -j 1 -p cairn-tools --test cairn_assets
```
