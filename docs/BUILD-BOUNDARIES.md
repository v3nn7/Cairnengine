# Build boundaries: gameplay and renderer

cairn-render depends on cairn-scene (stable scene data and host behavior).
cairn-app and cairn-editor also depend on cairn-gameplay, but **the renderer
does not depend on gameplay**. Changes exclusively in cairn-gameplay should
therefore compile that leaf and relink consumers, leaving the renderer fresh.

The active horizontal walking response lives in
crates/cairn-gameplay/src/walk_policy.rs. Player and Editor opt into the leaf
through PlaySession::begin_with_walk_driver (only CinematicWalk/SmoothWalk
cameras). The stable scene host owns collision, gravity, transforms, validation
and a frozen compatibility implementation for old API callers. This is a Rust
function-pointer interface statically linked at build time, **not** a stable
binary plugin ABI. Do not copy arbitrary DLLs over an active installation.

## Normal iteration

* Content/scene/project settings changes: load the existing Player with cairn run <project>;
  they are data, not Rust engine source. Re-export using the same tested SDK.
* Trusted project C# behavior: cairn script build <project> scripts/Name.cs;
  compile a single managed DLL and reload in the Player/Editor, no Rust or renderer
  build. This existing ABI supports transforms, and not arbitrary engine internals.
* Engine gameplay leaf (cairn-gameplay): use one build lane, the **same target
  directory**, same toolchain/profile/features, cargo check --offline --locked -p
  cairn-gameplay for quick diagnostics, then cargo build --offline --locked -p
  cairn-app for a new Player. Avoid cleaning target, switching RUSTFLAGS or
  rebuilding the entire workspace mid-iteration.
* Scene ABI/collision host or rendering changes still rebuild downstream crates
  by design; do not claim a cached renderer when dependency or configuration changed.

## Verify the boundary

The read-only scripts/build-boundaries.py reports local reverse path dependency
closure (including target-specific and build edges; optionally dev edges). It
never invokes Cargo or changes files. From the engine root:

    python scripts/build-boundaries.py --changed cairn-gameplay --must-not-affect cairn-render
    python scripts/build-boundaries.py --changed cairn-scene

For actual compiler evidence, first warm an unchanged debug target with
cargo build --offline --locked -p cairn-app -j1. Change only a safe leaf
gameplay implementation, rebuild serially with same configuration, and
capture JSON (PowerShell example):

    cargo build --offline --locked -p cairn-app -j1 --message-format=json > gameplay-build.json
    python scripts/build-boundaries.py --changed cairn-gameplay --must-not-affect cairn-render --cargo-json gameplay-build.json

This tests real compiler-artifact.fresh requiring a renderer artifact event.
A matching hash alone does not prove a crate was not recompiled. The graph is
conservative about platform/optional paths; Cargo decides actual freshness.

## Shared Play runtime

cairn-play runs one Play session for the Player, headless simulation and the
editor: C# and block scripts, articulation, physics, the player view and the
cursor policy. It is rlib-only because it depends on both cairn-dynamics and
cairn-script-core; a crate that also emits a DLL may depend on only one engine
crate that does (see .cargo/config.toml). Do not add those dependencies back to
cairn-dynamics: `cargo build -p cairn-app` then fails to link.

## Next architectural milestone

Move PlaySession itself from cairn-scene into cairn-play, which already
depends on scene data, never the reverse. Preserve scene serialization, shared
actor-animation schema and stable collision interfaces. Migrate PlayReplay,
application/editor session creation, tools and dynamics callsites together and
verify editor/player parity, replay determinism, old save migration, and package
export. This larger refactor is not part of the leaf policy change.

For true native hot-reload across process boundaries, extend existing trusted
project C ABI scripting (repr(C), versioned POD messages, opaque handles,
explicit lifetime ownership, validate then commit, keep last-good generation).
Never cross DLL boundaries with Rust String, Vec, trait objects, wgpu handles
or Rust ABI function pointers. The companion engine DLLs today are distribution
artifacts; normal engine consumers link rlibs. Do not set global prefer-dynamic
or force renderer DLL swapping. Optional sccache may accelerate repeat clean
compilation in a separate measured environment; it does not fix a wrong dependency
direction and is not required for this leaf boundary.
