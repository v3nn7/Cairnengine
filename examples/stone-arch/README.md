# Stone Arch

From the repository root in PowerShell, build once and run each program separately.

```powershell
cargo build --workspace
.\target\debug\cairn-editor.exe --project examples/stone-arch
.\target\debug\cairn-app.exe --project examples/stone-arch
```

For a reproducible runtime view, append `--screenshot target/arch.png` to the last command.
The arch faces slightly right. Light from the left casts a long shadow to the right.
Two bronze bands should sit below the springing stones and a bronze diamond should
sit on the raised central keystone. The original model uses indexed stone blocks,
a second, non-indexed primitive for the bands and a nested matrix node for the
diamond under a translated parent and a rotated root.

The GLB contains six embedded PNGs. Look for grain and darker veins in the
sandstone, green patina on the bronze and two engraved rings on the diamond.
The bands and diamond share one set of maps. Unlit mode shows base color,
while Normals shows the relief without lighting. The floor has no textures.

On a machine with a wgpu adapter, run
`cargo test -p cairn-render each_map_changes_the_headless_render -- --ignored`
to compare each map with a render that omits it.

## Viewport and model previews

The Scene toolbar has Move, Rotate and Scale tools with W, E and R shortcuts
and a Grid toggle. The Project panel renders thumbnails for visible GLB files
from their imported meshes and materials. **Reload models** refreshes both
the scene models and the preview cache after a Blender export.

## Organize the scene

In Hierarchy, drag **Gate** onto another object to make it a child. Drag it
onto the scene name to move it back to the root. The editor keeps the world
transform when it can represent the new local transform with position,
rotation and scale. Use the foldouts to show children and Ctrl+Z to undo.

## Bring in a model

1. In Blender export glTF 2.0 as binary GLB with +Y up, normals, UVs and materials.
   Use the first UV set. Connect sRGB base color to Principled BSDF. Use Non-Color
   for the packed metallic-roughness image (green for roughness, blue for metallic)
   and the tangent-space normal image (+Y through a Normal Map node).
   Export tangents if available. Otherwise the shader derives a frame from UVs.
2. Open a Cairn project with `--project`. Drop the GLB onto the editor window.
   The editor validates it and copies it into `assets/`. Existing files are never
   overwritten. You can also put the file directly in the project root or in `assets/`.
   Project opens in the assets folder when it exists. Use the folder list to
   switch between top-level folders, double-click a folder tile to open it and
   use **Up** to go back. After exporting over an existing GLB in Blender, use
   **Reload models**.
3. Select the model card in Project and choose **Add to scene** to place it at
   the scene origin. Drag the card into the viewport to place it under the cursor.
   Press **F** to frame the selected model. Save the scene and reopen the same
   project in either program. Keep the GLB with the project when moving it.

Each model is one entity. The importer bakes active scene node transforms into
model space and retains UV0. The shader uses opaque PBR factors per primitive.
Embedded PNG and JPEG images are supported up to 8192 pixels per side and
256 MiB of decoded RGBA8 per model. The shader multiplies sampled values by
material factors and applies normal scale. Mip filters use generated levels.
Base color mips average linear light, and data maps average channel values.
External images and data URIs use the material factors and report a warning.
Embedded maps require the first UV set. Animation, skinning, morph targets and
additional attributes are reported and skipped. Check Console on import. Required extensions, sparse
accessors and external GLB buffers are unsupported. The static import limit
is four million vertices and twelve million indices after expansion.
