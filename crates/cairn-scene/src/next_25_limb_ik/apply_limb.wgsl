// Dispatch once per solved chain on the same pre-palette globals used for the solve.
// Each region selects one cumulative rig-space correction, including its ancestors.
struct LimbCorrections {
    transforms: array<mat4x4<f32>, 3>,
}

@group(0) @binding(0) var<storage, read> regions: array<u32>;
@group(0) @binding(1) var<uniform> limb: LimbCorrections;
@group(0) @binding(2) var<storage, read_write> globals: array<mat4x4<f32>>;

@compute @workgroup_size(64)
fn apply_limb(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&regions) || i >= arrayLength(&globals) {
        return;
    }
    let region = regions[i];
    if region > 0u && region <= 3u {
        globals[i] = limb.transforms[region - 1u] * globals[i];
    }
}
