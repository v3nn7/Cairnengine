# NPC scheduling contract

1. Export `pub mod next_32_npc_runtime;` from `cairn-gameplay/src/lib.rs`. Keep the workspace version of `behavior_tree.rs` with `BehaviorTree::execution`, `BtExecution::tick` and `interrupt`. The module uses only that API and `std`. The simulation host must link `cairn-gameplay` (the current `cairn-app` manifest does not).
2. Keep immutable trees alive longer than `NpcRuntime<'tree, Id>`. Register each stable `Copy + Ord` entity ID once on spawn. A duplicate returns `false` and preserves the cursor. Store action state per entity in the host.
3. Implement `NpcWorld<Id>`. Return world positions as `Vec3::to_array()`. In `sense`, offer eligible contacts via `senses.offer(source_id, position, strength)`. Use the host's `PerceptionSensorComponent` for visibility, hearing and memory. For example, an enabled sensor with memory can offer its last known position with `awareness_ratio()` and the mapped target ID, or `None` for anonymous sound. An empty sample clears focus. Advance sensor timers using simulation time independently of the sampling quota.
4. Call `tick` once per simulation step after transforms are available, before applying action commands. Pass all observer positions. Empty or invalid observations sleep affected NPCs. The following values are illustrative.

```rust
use cairn_gameplay::next_32_npc_runtime::{NpcPolicy, NpcRuntime, TickBudget};

// Once at scene setup
let mut npcs = NpcRuntime::new(NpcPolicy {
    near: 12.0, wake: 45.0, sleep: 55.0, idle_period: 8, max_sample_age: 3,
}).expect("valid NPC policy");
assert!(npcs.register(id, &tree));

// Each fixed step
let report = npcs.tick(&observers, TickBudget {
    max_senses: 64, max_ticks: 32, max_steps: 256, steps_per_tick: 16,
}, &mut world);
```

Near, focused, unfinished and running NPCs request a slice each step. Other active NPCs wait `idle_period` steps between traversals. The limits count sensor calls, NPC slices and actual tree steps. Distance checks run for every registered ID even at zero budget. Host probe cost and callback duration are outside these limits. Use `report.deferred` and `report.unfinished` to tune capacity.

Dispatch named conditions and actions using the current focus. Revalidate targets on resume because completed conditions are skipped. Return `BtStatus::Running` to yield. Implement `cancel` to release action resources on sleep, explicit `interrupt` or `remove`. Call `remove(id, &mut world)` before despawn or ID reuse.
