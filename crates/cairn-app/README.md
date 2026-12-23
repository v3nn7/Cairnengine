# Standalone scene simulation

`cairn-app --scene path/to/level.cairn --simulate 120` runs two seconds at a fixed 60 Hz
without opening a window. The same rigid-body world persists across frames. Gameplay
and authored timelines advance before physics; the character controller owns the main
camera entity. The input scene is not saved or changed on disk.

Use `--report-bodies` to append world-space positions and solver velocities of authored
rigid bodies to the normal JSON report. Controller-driven and kinematic bodies have no
integrated rigid-body velocity.

Use `--audio-out take.wav` alongside `--simulate` to write the actual environmental mix as
48 kHz stereo, signed 16-bit PCM, 800 stereo samples per simulation step. The output must
not exist. Play-on-awake WAV sources present at startup use their authored volume, looping
and current world transforms. The listener follows the scene's main camera, otherwise
uses the world origin facing -Z. Obstruction and room reflections use the real solid
boxes sampled every eight steps; panning and source transforms update each step.
Silence is valid if the scene has no playable sources. Asset references must resolve
inside the project directory (or next to the scene when using `--scene` without `--project`).
Supply the project root for clips stored outside the scene directory. Packed audio or
runtime-spawned audio sources are not loaded by the offline mixer.

Example:
```text
cairn-app --project MyProject --scene MyProject/scenes/main.cairn --simulate 180 --report-bodies --audio-out take-01.wav
```

## Authored acoustic zones

An optional `audio-zones.json` in the same project/scene asset root selects authored
acoustic profiles while retaining geometry-based obstruction. Without it, automatic
room inference is unchanged. Set `zones` to `ReverbZone` records (`id`, `name`, `center`,
`inner_radius`, `outer_radius`, `room_size`, `decay_sec`, `wet_mix`, `dry_mix`, `enabled`).
Optional `rooms`: `{ "zone": 1, "min": [-6,-2,-3], "max": [0,2,3], "fade": 0 }` replaces
that zone's sphere with its bounds. Optional `portals`: `{ "id": 7, "zones": [1,2],
"center": [0,0,0], "normal": [1,0,0], "up": [0,1,0], "half_extents": [1,1.5,2],
"openness": 1 }` specifies door geometry and openness. `default_reverb` is optional.
The offline mixer smooths room changes on its existing 8-frame probe cadence. Room
selection does not bypass obstruction; no change to scene serialization is required.

## Editable world simulation

`cairn-app --world-sim crates/cairn-app/tests/fixtures/world_sim.json --simulate 180 --report-bodies` (from the workspace root)
uses the actual procedural world, voxel collision publication, navigation, distant terrain,
and optional shallow-water region. Coordinates are signed unit cells; `focus` and the
water `origin` and `size` are in chunks. Scene bodies, prefabs, collisions and rendering use the same focus-relative integer origin; report positions are absolute doubles.
`bodies` spawn above the procedural surface; `character` selects the optional capsule
motor with a desired world-space velocity and no implicit flat floor. Body integration
waits until initial chunk cooking and collision publication finish.

Optional `edits` entries contain `position`, `value` and optional zero-based `frame`
(default 0). Routes are re-requested when their underlying cooked navigation revision
changes. `journal` is an existing journal path relative to the config; provided edits
are committed to that journal, while the default in-memory world is not persisted.
`poi_rules` require an actual `prefab_path` relative to the config plus `prefab_id`,
`weight`, `ground`, `min_y`, `max_y`, `radius`, `max_drop`, `clearance`, and `spacing`.
The path must contain a serialized `cairn_scene::Prefab` subtree. Instances follow the
published owner chunk, preserving prefab components and transforms. Add
`--screenshot new.png` to capture the final cooked terrain, spawned scene entities
and real wet cells with the engine renderer. The diagnostic water is opaque; this option
does not open the editor, overwrite an existing screenshot, or change the config asset.

## Authored articulation

For `--scene ... --simulate N`, optional `articulation.json` in the asset root
selects centered solid box root entities for a dedicated fixed-step angular and
XPBD runtime (`bodies`: records of `entity` ID and optional `angular_velocity`
XYZ radians/sec; `joints`: serialized `cairn_dynamics::joint::Joint` records whose
body indices refer to this array). Static endpoints use authored static entities.
Dynamic selected entities are kinematic only during legacy scene physics so they
are never integrated twice; the dedicated runtime writes their actual position and
rotation. It uses AABB contacts among the selected members, without two-way
collision impulses with non-selected scene bodies, and no OBB solver.
Optional `rigs` records specify `bones` entity IDs, `bindings` (`bone` and `joint`
indices, XYZ `axis`), serialized `RagdollJoint` `motors`, and `animated_euler_deg`
local XYZ target rotations. This drives actual scene bone entity transforms through
active motors, not a synthetic report. Absent sidecar, the original scene path
remains unchanged. JSON output includes articulation contacts and rotations.

## Authored voxel construction

In a world config, `structures` is an optional timeline of `{frame, id, action}` records. IDs are nonzero and owned by this session. `action.op` is `place`, `replace` or `remove`. A place/replace carries a `piece` with its integer `pose: {anchor, yaw}` (Y0/Y90/Y180/Y270) and a sparse `cells` array of local `{position, value}` entries. Optional `footing` is `base` (default), `every_column` or explicit `free`. Surface checks, rotations, air/overlap and support are the actual voxel runtime rules.

`cairn-app --world-sim crates/cairn-app/tests/fixtures/world_construction.json --simulate 30` places a support with a top piece, turns the top, and then removes each by ID. The report records how many cells changed, which transaction caused loss of support and which piece IDs survived. Losing support reports a cluster; it does not silently erase it. On each frame the batched raw edits run first, followed by structure operations in file order. Owned cells reject raw edits until their piece is removed. Each operation commits before its ownership state changes; earlier successful operations remain committed if a later one fails. A voxel journal stores resulting voxels and revisions, not session ownership. A fresh session cannot delete prior pieces just by presenting a matching material or an unknown ID.
