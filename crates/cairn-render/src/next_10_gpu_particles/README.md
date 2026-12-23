# GPU particles

## Runtime contract

1. Export `pub mod next_10_gpu_particles;` from `cairn-render/src/lib.rs`. Keep an `Option<GpuParticles>` in `SceneRenderer`, initially `None`. Add an opt-in initializer receiving the adapter and device from `GpuContext`, preserving the current constructor. Bind the existing camera buffer. Recreate the pool on device, camera buffer, slot count or budget change. No dependency changes.
2. At the gameplay boundary, convert each `cairn_gameplay::particles_cpu::CpuParticleSystem` using `cairn_render::cairn_gpu_emitter!(&system)?`. Cache the returned `Emitter` until settings change. This transfers configuration, seed and emission switch only. Existing particles, private fractional credit and RNG state stay on the CPU. Choose the backend before spawning. Keep the CPU path for snapshots, bit-exact replay, unsupported devices or gradients with more than eight stops.
3. Assign stable slot indices. Set `burst` for explicit requests, even while `emitting` is false. Set `restart` to `Restart::Clear` to discard live particles and fractional credit, or `Restart::Reset` to rewind the sequence as well. Reset a reassigned slot. Use `Emitter::default()` for vacant slots. The GPU owns motion and lifetime for these slots. Avoid stepping the same effect on the CPU.
4. Record each simulation tick once before rendering. Submit commands in order. Multiple substeps can share an encoder. Positive finite steps consume bursts and restarts. For additional views, draw without advancing time and submit before rewriting the shared camera buffer.

```rust,ignore
use crate::next_10_gpu_particles::{Budget, GpuParticles};

// SceneRenderer initializer returning anyhow::Result.
self.particles = Some(GpuParticles::new(
    adapter, device, &self.camera_buffer, slots, Budget::default(),
)?);

// Simulation tick method returning anyhow::Result. emitters is &mut [Emitter].
if let Some(particles) = &mut self.particles {
    particles.step(encoder, dt_seconds, emitters)?;
}

// render_to_view_with_mode, after opaque geometry, immediately before drop(pass).
if let Some(particles) = &self.particles {
    particles.draw(&mut pass);
}
```

## Costs and behavior

- 1–256 slots. The two dense instance buffers cost 128 bytes per capacity unit in total. Default capacity is 65,536 (8 MiB), with at most 8,192 births per step. The hard pool ceiling is 1,048,576 subject to device limits. Input upload is 16 bytes plus 304 bytes per slot per step.
- A 64-thread indirect update compacts survivors. A bounded scan rotates slot priority, enforces per-slot and global limits and writes indirect arguments. A 64-thread indirect spawn fills the free tail. No backlog or CPU round trip. Lowering a slot cap immediately culls excess survivors.
- Point or box spawning, directional spread, linear wind drag, gravity, ground contact, size, gradient and fade follow `particles_cpu`. GPU random samples and compaction order differ. The single indirect draw uses soft additive billboards, depth test without depth writes and preserved destination alpha. It leaves its pipeline and bindings set.
- For optional telemetry, copy the 32-byte `Counters` prefix from `particles.counters()` after the step. Per-slot pairs of u32 live count and rotated inclusive spawn prefix follow it. Rejected requests saturate at u32::MAX.
- The native test `headless_dispatch_recycles_and_draws_with_depth` is opt-in with `--ignored`. It requires a compute-capable adapter supporting indirect execution.

[Native GPU preview](CairnEngine-GPU-particles.png) shows nine slots after 160 steps at 1/80 s. A headless Vulkan run on a GeForce GTX 1650 drew 32,559 instances in one indirect call, then resolved the frame with Cairn's `PostFx`. This is a standalone render of the module.
