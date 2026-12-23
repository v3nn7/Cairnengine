# Joint projection in the fixed step

Expose `pub mod next_30_joint_limits;` in `cairn-dynamics/src/lib.rs`. No manifest changes are needed. Keep one reusable `JointPass::default()` per world. Use the existing `joint::Joint` variants or `JointSolver::joints()`, in stable order. Project each link once per substep through this pass.

## PhysicsRuntime

1. Keep a persistent `Vec<RuntimeBody>` with unique enabled `BodyId` values. Joint indices refer to these slots. Rebind on removal. Set world-space unit quaternions and local diagonal inverse inertia. Static and kinematic endpoints are read-only.
2. In `PhysicsRuntime::step_fixed`, after force integration and position prediction, before narrowphase, run the following with externally owned state or temporarily take the joint state out of the runtime to avoid borrowing `self` twice.

```rust
let outcome = pass.project_runtime(self, &mut slots, solver.joints(), settings);
```

3. The pass applies position changes and adds `(corrected - predicted) / fixed_dt` to linear velocity. Supply initially assembled poses to avoid imparting a large velocity at spawn. Preserve corrected slot rotations for the next prediction and rendering. The runtime still has axis-aligned colliders. Angular velocity integration and contact feedback into the joints remain the caller's responsibility.

For an independent pose buffer, including a scene adapter, use `pass.project(joints, &mut bodies, dt, settings)` on world-space `JointBody` values and handle velocity and parent-local writeback in the caller.

## Outcomes

Default tolerances are 0.0001 world units and 0.001 radians. Hinge angles use the existing signed reference convention in [-PI, PI]. The default budget is 8 sweeps, capped at 32. Zero measures only. `Err` leaves input unchanged. `Ok(report)` commits the last complete sweep even if `converged` is false, e.g. for compliant or incompatible links. Report both residuals separately.

## Optional WGSL diagnostics

Dispatch `diagnostics::SHADER` / `measure_joints` with `ceil(joint_count / 64)` workgroups for a nonempty batch. Group 0 uses tightly packed storage buffers. Bind `pack_pose` results at 0 (32 bytes each), `pack_joint` results at 1 (112 bytes each), and writable `vec4f` records at 2 (16 bytes each). Bind only the active ranges. Each output gives position error, alignment or weld error, stop violation and status (1 satisfied, 0 violated, -1 invalid indices). Projection and authoritative convergence stay on CPU.
