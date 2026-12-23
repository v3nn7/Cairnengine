# Room reverb and doorways · task 59

This module is staged for `cairn-sound`. That crate owns `acoustics.rs`, the current
`environment.rs` probe and the `AudioMixer` used by the editor. The separate
`cairn-audio` DSP crate has no `AcousticsWorld`. No module registration, manifest
change, scene serialization or editor wiring has been performed.

## Author a pair of rooms

At integration time expose `pub mod next_59_audio_zones;` from the sound crate.
Keep an `AcousticsWorld` and `ZoneLayout` for the scene and a persistent
`ListenerBlend` for each listener. All coordinates below are world-space meters.
This example reproduces the studio and hall used by the tests.

```rust
use cairn_sound::acoustics::{AcousticsWorld, ReverbZone};
use cairn_sound::next_59_audio_zones::{ListenerBlend, Portal, RoomBox, ZoneLayout};
use glam::Vec3;

fn studio_and_hall() -> Option<(AcousticsWorld, ZoneLayout)> {
    let mut world = AcousticsWorld::new();
    world.add_zone(ReverbZone::new(
        1, "Studio", -3.0 * Vec3::X, 6.0, 8.0, 0.20, 0.4, 0.12, 0.96,
    ));
    world.add_zone(ReverbZone::new(
        2, "Hall", 3.0 * Vec3::X, 6.0, 8.0, 0.88, 2.8, 0.72, 0.54,
    ));
    let mut layout = ZoneLayout::default();
    for (id, left, right) in [(1, -6.0, 0.0), (2, 0.0, 6.0)] {
        let room = RoomBox::new(
            Vec3::new(left, -2.0, -3.0), Vec3::new(right, 2.0, 3.0), 0.0,
        )?;
        layout.rooms.insert(id, room);
    }
    let door = Portal::new(
        [1, 2], Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::new(1.0, 1.5, 2.0),
    )?;
    layout.portals.insert(7, door);
    Some((world, layout))
}
```

- Change `room_size`, `decay_sec`, `wet_mix`, `dry_mix` or `enabled` through
  `world.zone_mut(id)`. Keep IDs stable. Remove layout entries before recycling
  IDs. Missing or disabled endpoints suspend their portals.
- Without boxes, the base value comes from `world.blend_at`. Each optional
  axis-aligned box replaces only the shape for its ID. The fade runs inwards,
  capped at half the shortest side. A zero fade uses half-open bounds.
  Unboxed zones retain `ReverbZone::weight_at`. Overlaps normalize by weight.
  Uncovered weight uses `world.default_reverb`.
- The door normal points from the first ID to the second. Local half-extents
  specify half-width, half-height and reach on each side. Invalid dimensions,
  self-links or degenerate axes return `None`. Place the center on the threshold.
  Keep any gap between rooms inside the central half of the portal's depth.
  At full openness, the center mixes both profiles equally. The outer fifth
  of the opening and outer half of its depth feather back to the local room.
  Simultaneous portal weights normalize once.
- Set `layout.portals.get_mut(&7).unwrap().openness` from the door animation
  in `0.0..=1.0`. Zero removes its reverb contribution. A partial opening
  blends the local room with the doorway. At hard walls the local value can
  step, so keep temporal smoothing enabled for gameplay. Closing a portal
  leaves any overlap of native spheres intact. Use boxes to separate floors
  or partition rooms at a wall.

## Use the existing probe once

The play loop in `crates/cairn-editor/src/main.rs` currently calls
`environment_probe.sample(..., None)` on a cooldown of 0.12 s. Initialize
`let mut blend = ListenerBlend::new(0.12);` once when play starts. On a probe
tick, pass the elapsed seconds since the last **probe** update. Use mixer
voice IDs paired with source positions. Compute the frame before taking the
mixer lock.

```rust
let resolved = blend.update(&world, &layout, listener.position, elapsed_sec);
let frame = probe.sample(&scene, listener.position, &voices, Some(resolved));
if let Ok(mut mix) = audio.mixer.lock() {
    mix.set_listener(listener);
    mix.apply_environment(frame);
    // Keep the existing voice position updates.
}
```

Retain the editor's per-frame listener and voice updates on ticks without
a new probe. Continue passing `None` for scenes using the probe's automatic
roof and wall inference. Passing `Some` selects authored rooms, including
their outside default. Reuse the probe's borrowed frame until the next sample.

`update` returns a zone-free view with the smoothed room as its default and
the source world's cutoff bounds. The probe therefore reads the final room
without another spatial blend. It still owns collider queries, obstruction
and per-voice cutoff. The mixer keeps its own sample ramps, environmental
tail, spatial SFX routing and manual sends. No propagation through portal
chains or per-source filtering is added. Leave physical door colliders under
the existing scene logic.

Half-life in seconds controls the approach to a fixed target. Zero snaps.
The first valid sample initializes the listener. Call `blend.reset()` on
teleport or scene replacement to snap the next sample. Avoid clearing the
mixer environment on normal doorway crossings so its tail can decay.

## Isolated checks

Run from this directory with PowerShell 7.3 or newer, a working Rust 2024
toolchain and the cached `glam-0.29.3` source from the workspace lockfile.

```powershell
rustfmt --edition 2024 --check mod.rs
./check.ps1
```

The script runs `rustc --test` on one thread in a fresh subdirectory. It
reads the current acoustics and mixer sources, omits serde derives and
upstream test modules in temporary copies, and uses `environment.rs` directly.
The scene fixture supports translated root boxes only. The actual probe
tests box intersections and the actual mixer renders stereo PCM offline.
This check omits the full scene hierarchy, serde, device playback and editor
integration. It does not invoke Cargo.

For the measured route, sample x from −3 to +3 m in 0.04 m steps every
20 ms with a 120 ms half-life. At the threshold the target is 42% wet with
1.6 s decay. The moving listener reaches 35.05% wet there. The separate
impulse test sets the studio wet mix to zero and positions the listener
0.1 m before the door. At 48 kHz, across stereo frames 1500 through 11999,
the measured tail is silent when closed, −60.5 dBFS RMS at half openness
and −54.3 dBFS RMS fully open.
