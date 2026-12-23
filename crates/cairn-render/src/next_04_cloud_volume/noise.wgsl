// One-time tile bake. R = gradient fBm. GBA = three inverted Worley bands.
// Cell counts are powers of two. Wrap feature indices, never their distances.
@group(0) @binding(0) var tile: texture_storage_3d<rgba8unorm, write>;

fn cell_rand(cell: vec3i, cells: i32) -> vec3f {
    let c = vec3u(cell & vec3i(cells - 1));
    var n = (c.x * 73856093u) ^ (c.y * 19349663u) ^ (c.z * 83492791u) ^ 0x9e3779b9u;
    n = (n ^ (n >> 16u)) * 0x7feb352du;
    n = (n ^ (n >> 15u)) * 0x846ca68bu;
    n ^= n >> 16u;
    return vec3f(vec3u(n, n >> 10u, n >> 20u) & vec3u(1023u)) / 1023.0;
}

fn gradient(p: vec3f, cells: i32) -> f32 {
    let q = p * f32(cells);
    let cell = vec3i(floor(q));
    let f = fract(q);
    let fade = f * f * f * (f * (6.0 * f - 15.0) + 10.0);
    var v = 0.0;
    for (var i = 0; i < 8; i++) {
        let offset = vec3i(i & 1, (i >> 1u) & 1, i >> 2u);
        let weights = mix(1.0 - fade, fade, vec3f(offset));
        let grad = normalize(cell_rand(cell + offset + vec3i(1, 3, 2), cells) - 0.5);
        v += dot(grad, f - vec3f(offset)) * weights.x * weights.y * weights.z;
    }
    return v;
}

fn billows(p: vec3f, cells: i32) -> f32 {
    let q = p * f32(cells);
    let cell = vec3i(floor(q));
    let f = fract(q);
    var nearest = 1.0;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let offset = vec3i(x, y, z);
                let delta = vec3f(offset) + cell_rand(cell + offset, cells) - f;
                nearest = min(nearest, dot(delta, delta));
            }
        }
    }
    return 1.0 - sqrt(nearest);
}

@compute @workgroup_size(4, 4, 4)
fn bake_cloud_noise(@builtin(global_invocation_id) id: vec3u) {
    let p = (vec3f(id) + 0.5) / vec3f(textureDimensions(tile));
    let field = 0.5 + gradient(p, 4) * 0.82 + gradient(p, 8) * 0.41 + gradient(p, 16) * 0.205;
    textureStore(tile, vec3i(id), vec4f(field, billows(p, 4), billows(p, 8), billows(p, 16)));
}
