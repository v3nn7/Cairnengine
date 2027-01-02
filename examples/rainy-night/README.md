# Rainy night

A wet off-roader under a street lamp in the woods, with fog, rain and leaves in the wind.

```sh
cargo run --release -p cairn-editor -- --project examples/rainy-night
cargo run --release -p cairn-app -- --project examples/rainy-night
```

The editor builds the same scene in any project: **GameObject > Scene -> Rainy night with a car**.
The lamp, the leaves and the wet ground are also available one at a time.

| Part | How it works |
| --- | --- |
| Night | `night: 1` in the scene removes the shaders' minimum daylight |
| Lamp | Spotlight, emissive panel and an entity tagged `VolumetricLights` for the fog |
| Light from the ground | Every lamp lights a disc of ground, which lights trees, leaves and the car. One analytic bounce in woodland scenes, no probes |
| Wet car | Beads, running drops and a water film on every mesh while it rains |
| Puddles | An entity tagged `PlanarMirror` with the `Wet Surface` component. It renders a real mirrored view |
| Leaves | `falling_leaves`. They drift with the gusts, settle on the ground and on meshes and slide along |
| Road | The forest's `clearing` levels the terrain and keeps plants away |

`make_models.py` builds all models in Blender 5. The car is an original design without a real
brand. To use another model, put it in `local/`, which Git ignores, and change the mesh path.
