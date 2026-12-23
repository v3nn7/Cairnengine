# Local transform tracks in Play

Open `transform_tracks.cairn` as a scene and enter **Play**. The blue arm and amber tip should swing around their common joint. The joint also translates and the tip changes scale. Stop restores the editor's pre-Play scene; Play starts the clip again.

A scene may contain `play_timeline` with `duration` (seconds), `playing: true`, `looping`, and any combination of `position_tracks`, `rotation_tracks`, and `scale_tracks`. Tracks target a stable entity ID and modify local transforms, so unanimated children inherit the movement. XYZW quaternions use normalized shortest-arc spherical interpolation. Use strictly increasing nonnegative key times. Step holds a key until the next exact timestamp; Linear interpolates; SmoothStep is Cairn easing, not glTF cubic-spline interpolation.

The fixture uses rigid linked meshes to show the scene pose. This is not a GPU-skinned mesh or a glTF/FBX animation importer. The existing position-only timeline format and scenes without a clip remain valid.
