# Play integration

1. Export `pub mod next_27_character_controller;` from `cairn-dynamics/src/lib.rs`. No new dependencies are needed. Keep one `SceneCharacter::default()` per player in the editor and headless app alongside `PlaySession`. Call `reset()` on respawn and restart.
2. Add a movement callback to `PlaySession` so the app supplies the controller. A direct dependency from `cairn-scene` to `cairn-dynamics` would create a cycle. Preserve the current `step` entry point for existing callers.
3. In `move_player`, after timeline, look and wish calculation, invoke the callback once for positive finite `dt`. Pass `wish * WALK_SPEED` in world units per second, the held jump button and seconds. Replace the old gravity, position integration and collision block. The callback can return `Result<(f32, bool), CharacterError>` to the host through a generic error type.

```rust
use cairn_dynamics::character_controller::GroundState;
use cairn_dynamics::next_27_character_controller::CharacterError;

// Callback body in the app or editor, capturing the persistent motor.
let frame = motor.step(scene, player_id, velocity, jump_down, dt)?;
Ok::<_, CharacterError>((
    frame.vertical_speed,
    frame.movement.ground_state == GroundState::Grounded,
))
```

4. Store the returned velocity and grounded flag. The motor already wrote local `Entity.position` through the inverse parent transform. Keep rotation, health, triggers, checkpoints and spawning in the session. Continue treating the player as kinematic during `PhysicsWorld::step`.

Defaults use a 1.8 m capsule, 0.32 m radius, 1.7 m eye pivot, 0.35 m step, 45° slope limit and Y=0 floor. Set `eye_height = 0.0` for a foot pivot and `ground_y = None` for pits. The snapshot includes visible solid box colliders and visible rendered cubes without colliders or triggers. It excludes the player subtree. Moving boxes are sampled once per tick. Platform carrying, impulse exchange and triangle meshes are outside this adapter.
