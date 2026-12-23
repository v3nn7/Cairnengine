# Active ragdoll and skeletal animation

Register `pub mod next_29_ragdoll_constraints;` in `cairn-dynamics/src/lib.rs`. Wire it in the application, which already depends on dynamics and render. No manifest changes are needed.

1. **Bind once per rig.** Call `RagdollAdapter::bind(&ragdoll, &parents, Rotations::Local(&rest), &bindings)?` with the renderer's bone order and parent indices. Each `HingeBinding` pairs a bone with one index in `ActiveRagdoll::joints`. Use a bone-local rest axis and radians. Rebind after layout changes.
2. **Each physics substep**, call `adapter.set_targets(&mut ragdoll, Rotations::Local(&animation))?` before `ragdoll.step(runtime.config().fixed_dt)`. With `PhysicsRuntime::update`, use `report.substeps_run` ticks. Skip sampling for externally driven targets. Bind and sampling also accept `Rotations::Model` in a common rigid frame. Seed each target near the initial angle and sample less than half a turn apart. The returned count reports undefined twists held at the last clamped target.
3. **Before skinning**, call `adapter.apply_local(&ragdoll, &mut local, weight)?` on a fresh copy of animated local quaternions. Write back only `BoneTransform::rotation`, then call `cairn_render::skinning::build_bone_palette` with unchanged parents and inverse binds. Weight 0 keeps animation and 1 gives a pure hinge (`rest_local * axis_angle`). Muscle strength stays independent. On error retain the last valid pose.

**Optional GPU path.** Replace only `apply_local` with `BLEND_WGSL`. Upload `adapter.updates(&ragdoll, weight)?.map(|u| u.gpu_words())` at group 0 binding 0 as read-only storage, exactly 32 bytes per unique driven bone. Binding 1 holds read-write unit XYZW quaternions, 16 bytes per bone. Dispatch `blend_ragdoll` with `(count.div_ceil(64), 1, 1)` before computing global poses. Skip empty batches.

**Checks.** `tests.rs` runs with the module. Keep `isolated.rs` as a separate `rustc --edition 2024 --test` root using cached glam, serde, serde_json and Naga for palette and WGSL checks.
