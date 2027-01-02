# Snow

**Lighting > Snow** covers a scene with snow. Models need no changes.

| Setting | Meaning |
| --- | --- |
| Amount | From a dusting to deep winter |
| Depth | Depth of lying snow in meters |
| Wind from | Side on which frost grows on posts and rocks |
| Tracks | Objects and the player press into the snow |

## How it works

- **Caps** (`snow_caps.rs`): every object that is open to the sky gets a layer with real thickness, built from its height map on a thread of its own. Nothing lies below roofs. Narrow boards hold less than roofs, snow banks up against walls and posts, and boughs carry loads.
- **Frost**: small crystals grow on the windward side of objects that stand alone.
- **Surface** (`snow.wgsl`): wind-packed ridges that shade each other, grain, glitter, and light that turns blue inside the snow. The same code covers the landscape, its trees and the distant hills.
- **CairnPhysicsShader** (`cairn_physics.wgsl`): a compute shader with a field of 1024 x 1024 cells of 4 cm around the viewer. Objects and steps press into it. The displaced snow rises beside them, walls that are too steep slide down, and packed snow stands steeper and looks darker. The shader writes the vertices of the visible surface, so tracks are real geometry. It starts with the first touch and rests when nothing moves.

## Limits

- Tracks work on objects with more than 60 square meters of snow, such as a ground model or a large box. The landscape of a forest is white, but does not give way yet.
- Tracks last while they are within about 20 m of the viewer.
- Models wider than 400 m are treated as scenery and keep their own look.
- Snow does not slow the player down.

See the [winter cabin](../examples/winter-cabin/README.md).
