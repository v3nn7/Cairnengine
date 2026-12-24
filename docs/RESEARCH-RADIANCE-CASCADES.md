# CairnEngine — 3D Radiance Cascades implementation plan

**Status:** read-only architecture audit plus a separate, std-only CPU transfer-math proof (6/6 tests). No runtime Radiance Cascades exist in the engine today. `experimental_transport` and `next_06_probe_stream` are existing irradiance/depth probe systems; cascaded sun shadows are unrelated. Neither should be renamed RC. The validated, test-only reference is stored at `crates/cairn-render/tests/rc_transfer_reference.rs`. That target is not registered in the production renderer or transport modules, and cannot activate any render path. Run it explicitly with `cargo test -p cairn-render --test rc_transfer_reference`; the identical source was independently compiled and passed all six tests with rustc.

## 1. Correct transfer contract (verified)

Each interval on an oriented world-space ray describes radiance integrated **toward the receiver** and transmittance in three non-negative RGB bands:

- `L = Lnear + Tnear * Lfar` (componentwise).
- `T = Tnear * Tfar`.
- Transparent empty interval: L=0, T=1. Opaque surface hit: T=0 and L is its outgoing radiance. An unlit opaque hit blocks all farther emission/background. Uniform medium integrates its emissive/in-scattering source with Beer–Lambert attenuation.
- A terminal sky is evaluated once, only when the complete traced ray reaches a known exterior boundary/miss. A truncated ray is not proof of unobstructed sky.
- Compose only contiguous half-open intervals on the same oriented ray. Reject overlap/gap/reversal and unmatched ray identity in the exact reference. Intermediate misses remain transparent, not sky.
- Finite, nonnegative linear-HDR radiance; T in [0,1]. Overflow/invalid input must request a fallback, not silently clamp or create light. The independent temp tests cover analytical cases, colored/opaque occlusion, split invariance and associative composition, ordering, extent validation, numerically thin/thick limits, and overflow.

## 2. First actual 3D implementation — stages, not a second GI

### A. Shared scene and exact reference tracer

Use the existing static transport geometry/material/light snapshot and existing TriangleScene CPU BVH as the initial source of truth. No new scene ownership, no duplicate material model, no Unreal code. Add a finite [near, far) ray query to the snapshot only if needed; a hit beyond the interval is not a hit for this interval. Return a valid transfer for a real finite hit/miss, or an explicit invalid result on traversal budget exhaustion. At an opaque hit, outgoing radiance consists of existing compatible emissive and direct-light evaluation, with correct radiance units. No recursively reinjected indirect light.

First reference is exhaustive interval queries from the exact same probe/ray, plus a direct unsplit-ray reference. Use ordinary opaque geometry only. Volume transfer math is independently valid, but participating media, textures with transmission, deforming geometry, foliage, and skinned dynamic casters are not automatically implemented by this stage.

### B. World-space sample layout

Each level stores a stable world probe grid, angular sample layout, finite radial interval, validity/revision and transfer. An octahedral direction grid is a possible compact 3D representation, but its integration must use direction-bin solid-angle weights and its seam handling must be tested. Increasing levels trade fewer spatial probes for finer angular resolution. Coordinates anchor to a stable world lattice; camera movement selects a working set rather than rebuilding the entire world.

Illustrative small first capture, not a final quality setting:

| Level | Grid | Directions per probe | Example interval |
|-------|------|----------------------|------------------|
| 0 | 8³ | 4×4 = 16 | [0,2 m) |
| 1 | 4³ | 8×8 = 64 | [2,8 m) |
| 2 | 2³ | 16×16 = 256 | [8,32 m) |

This yields 8,192 + 4,096 + 2,048 = **14,336 interval records**. If the eventual GPU layout uses two RGBA16F resources (radiance and colored transmission), one capture's raw record payload is 229,376 bytes = 224 KiB, before validity, hit-depth/leak-check data, alignment, BVH, index buffers or history. Do not assume storage-buffer f16 support: work on standard f32 or supported texture formats first. Spatial spacing, interval ratios and angular widths are experiment variables; the example is not a proven penumbra/quality choice.

### C. The critical Radiance Cascades operation

Trace finite intervals independently. Merge far-to-near only after reconstructing the farther contribution along the desired near query's world ray. Farther samples have **different probe origins and directions**, so simply looking up the same array/angular index and summing is physically wrong.

Phase 1 must have an exact same-ray reference with explicit half-open endpoints. Phase 2 compare angular/spatial reconstruction against that oracle; direction-aware interpolation/reprojection and distance/visibility checks are essential near occluders and high-frequency emission. Reject unsupported reprojected samples rather than admitting light between walls. A bounded fallback may trace the exact farther interval, or select the existing diffuse fallback if the record is invalid. Track an explicit confidence/validity flag; a compute budget failure is not an empty unoccluded interval.

Retain finite-range transmission separately until sky/background is applied at the complete terminal boundary. This preserves the ability to reason about or recompose intervals without injecting background multiple times. Terminal sky from an explicitly known exterior ray can be composed afterward.

### D. GPU path compatible with GTX 1650

Build/upload software-friendly BVH/triangle arrays from the existing geometry snapshot, with bounded traversal stack, maximum intersections/dispatch, and range-aware ray tests. Do not require hardware RT. Start with one near level in a small fixed scene, and validate compute results against the CPU reference before implementing interval merge. A possible initial work budget is 1,024 interval queries/frame, then tune based on actual GPU measurements (14,336 records takes roughly 14 full-budget frames for one complete refresh; cost of each ray is not constant).

Keep stable keys and versioned validity for geometry/casters, emitters, sky/sun where relevant. Invalidate affected intervals before reuse; if influence reach cannot be bounded safely, invalidate the global scene revision. Dirty records cannot be exposed as valid during partial updates. Use the existing transport's fallback and versioned publication ideas, not a new unrelated streaming manager. Later add actual radiance interpolation and leak mitigation; dynamic geometry cannot be claimed until represented in the shared snapshot.

### E. Actual renderer integration

Resolve near merged directional radiance into diffuse irradiance via cosine-weighted, properly solid-angle weighted integration. Existing Cairn diffuse transport expects the **irradiance divided by pi** convention; validate constant environment analytically (uniform radiance E should resolve to E, not pi*E or E/pi at the receiving shader's expected input). Apply material albedo and AO at the existing forward shading stage just once.

Expose RC as an explicit alternate diffuse GI source after real output exists; use the existing transport binding/fallback contract (or an explicitly coordinated layout extension) and preserve DDGI/streamed-probe modes. Never add RC atop DDGI and call double-counted ambient better GI. A device lacking requirements, invalidated/missing intervals or a budget overflow falls back to existing GI; report which source actually shaded the view.

## 3. Acceptance gates before a 'real RC' claim

1. **CPU core** (test-only reference preserved): all six exact transfer/interval tests. No GPU/render claim.
2. **Real finite-query reference:** CPU BVH exact queries and unsplit-vs-split radiance on tiny ordinary mesh scene; near dark occluder blocks far emission; emissive target behind opening contributes; external uniform sky gives expected energy. This is still only a reference.
3. **One GPU cascade:** Naga validation of actual shaders, independent sample readback comparison against the same CPU finite-ray fixture; known coordinate/solid-angle convention; bounded memory/iteration count; explicit overflow/fallback.
4. **3D cascade composition:** two or three different spatial/angular grids really reconstructed and merged in compute; occluder wall, thin wall, directional seam, spatial boundary and moving light/geometry invalidation regression scenes. Compare to exact rays using RMSE/mean and max errors, not screenshots alone. Test preservation of sky equilibrium and no material/albedo double application.
5. **Runtime source:** real render pipeline selects RC, validated GPU output and fallback/hot-reload behavior, not a demo-only math helper. Compare DDGI against RC in matched scene, same camera/material/light, collect actual GPU ms, VRAM and error on GTX 1650 before expanding volume, quality, distances or making performance promises.

**Recommendation:** the preserved CPU reference remains renderer-independent and test-only. Promote it into a runtime module only when a real finite ray query and cascade integration are implemented. Do not create a second GI cache or publish a full feature claim until stages B–E are actually integrated and verified.
