# Punctual-light regression scene

Run the actual Cairn Player from the repository root:

```powershell
cargo run --locked -p cairn-app -- --project examples/stone-arch --scene crates/cairn-render/tests/fixtures/stone_arch_punctual.cairn --screenshot target/stone-arch-punctual.png
```

This fixture resolves the existing sandstone and bronze GLB from the Stone Arch project. It uses two
finite-range point lights (one amber, one cool) and a dim sun, with fixed camera, exposure and asset
materials. The bright parts should concentrate near the lamps without bleaching the entire arch.
This tests direct lighting, not point-light shadow maps or indirect GI.

To check the precise falloff, reciprocity, metal diffuse suppression and polished-highlight/backface stability on
a GPU, run `cargo test --locked -p cairn-render --test punctual_photometry -- --ignored`.

## Contact visibility: stone arcade

The arcade repeats the actual GLB so the bases, staggered jambs and mouldings have real
geometric contacts. Render this fixture through the Player:

```powershell
cargo run --locked -p cairn-app -- --project examples/stone-arch --scene crates/cairn-render/tests/fixtures/stone_arcade_contact.cairn --screenshot target/stone-arcade.png
cargo test --locked -p cairn-render --test contact_visibility -- --ignored --nocapture
```

The main forward pass uses half-resolution opaque geometry, normals, and a short-range
screen-space horizon estimate; a depth-aware lookup prevents distant geometry from borrowing
foreground occlusion. The signal reduces indirect lighting, not lamps or the sun. It does not
simulate offscreen occluders, secondary light transport, or point-light shadows. Applications
may use `SceneRenderer::set_contact_occlusion(false)` to disable both passes on slower hardware.
