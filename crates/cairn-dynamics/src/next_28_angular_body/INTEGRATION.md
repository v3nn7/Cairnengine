# Angular bodies in the fixed step

Expose `pub mod next_28_angular_body;` in `cairn-dynamics/src/lib.rs` during central integration. Production uses existing dependencies. Keep one `AngularBody::from_rigidbody(body, world_rotation)` per stable `BodyId` outside `Rigidbody`. Remove it on despawn, call `sync_rigidbody` after mass, box, type or enabled changes, and `clear_motion` on sleep. Use `angular_velocity()` for island sleep tests.

## PhysicsRuntime::step_fixed

1. Treat the uniform box center as the center of mass (COM). Supply scaled half-extents in principal axes. For a local pivot offset `o`, preserve `COM = origin + q * o` and recover `origin = COM - q * o` after rotation. Keep joint anchors COM-relative.
2. Accumulate world torques with `apply_torque`. For a force at a point, call both `body.apply_force(F)` and `spin.apply_force_at_offset(point - COM, F)`. Once per fixed step call `integrate_momentum(dt, angular_damping)`, then `integrate_orientation(dt)` alongside position prediction. Use seconds and radians. Locked or invalid updates return `false`.
3. For `next_30_joint_limits`, supply `spin.rotation()` and `spin.inverse_inertia_local()` in each dynamic slot. On successful `JointPass::project_runtime`, call `commit_projection(slot.rotation, dt)` once before narrowphase.
4. For each solid normal or friction row, use world `r = contact_point - COM`, unit direction `d`, point velocity `v + spin.velocity_at_offset(r)` and weight `inv_mass + spin.angular_inverse_mass(r, d)`. Sum both weights. For relative velocity B minus A, pair each linear impulse increment with `apply_impulse_at_offset(r, signed_delta)` using `-J` on A and `+J` on B. Skip triggers. Recompute point velocities after each impulse.
5. Write back the world quaternion through the parent transform. Rebuild collision geometry from the predicted pose. The existing AABB runtime and translational scene sweeps need separate rotation-aware contacts and sweeps.

## GPU and isolated checks

Append `ANGULAR_WGSL` to the consuming shader. Upload `gpu_lanes()` in matching body order as `array<AngularBodyGpu>` with 48-byte stride (xyzw rotation, world angular momentum, local inverse inertia). The host provides bindings and entry points.

`rustc --edition 2024 --test isolated.rs` needs prebuilt glam, serde, serde_json and naga via `--extern` and dependency search paths. Add `--cfg angular_joint_pass` for the joint adapter and `--cfg angular_gpu` with wgpu, pollster and bytemuck for Vulkan or another native compute backend.
