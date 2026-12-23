// Bake from a separate scene-linear cube array so no mip reads its own output.
@group(0) @binding(0) var rp52_source: texture_cube_array<f32>;
@group(0) @binding(1) var rp52_linear: sampler;
@group(0) @binding(2) var rp52_dest: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(3) var<uniform> rp52_bake: Rp52Params;

// WebGPU cube faces +X, -X, +Y, -Y, +Z, -Z, with image rows increasing down.
fn rp52_face_ray(face: u32, uv: vec2f) -> vec3f {
    switch face {
        case 0u: { return vec3f( 1.0, -uv.y, -uv.x); }
        case 1u: { return vec3f(-1.0, -uv.y,  uv.x); }
        case 2u: { return vec3f( uv.x,  1.0,  uv.y); }
        case 3u: { return vec3f( uv.x, -1.0, -uv.y); }
        case 4u: { return vec3f( uv.x, -uv.y,  1.0); }
        default: { return vec3f(-uv.x, -uv.y, -1.0); }
    }
}

// GGX importance sampling around N = V = R. Only radiance goes into the
// atlas. Fresnel, material response and AO stay in the mesh shader.
fn rp52_convolve(n: vec3f, cube: i32, roughness: f32) -> vec3f {
    if (roughness <= 0.0) {
        return textureSampleLevel(rp52_source, rp52_linear, n, cube, 0.0).rgb;
    }
    let up = select(vec3f(0, 0, 1), vec3f(1, 0, 0), abs(n.z) > 0.999);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    let alpha = roughness * roughness;
    var rgb = vec3f(0.0);
    var total = 0.0;
    for (var j = 0u; j < 64u; j++) {
        let phi = 6.28318530718 * (f32(j) / 64.0);
        let u = f32(reverseBits(j)) * 2.3283064365386963e-10;
        let cos_h = sqrt((1.0 - u) / (1.0 + (alpha * alpha - 1.0) * u));
        let sin_h = sqrt(max(0.0, 1.0 - cos_h * cos_h));
        let h = (t * cos(phi) + b * sin(phi)) * sin_h + n * cos_h;
        let l = reflect(-n, h);
        let ndotl = dot(n, l);
        if (ndotl > 0.0) {
            rgb += textureSampleLevel(rp52_source, rp52_linear, l, cube, 0.0).rgb * ndotl;
            total += ndotl;
        }
    }
    return rgb / max(total, 1e-6);
}

@compute @workgroup_size(8, 8, 1)
fn rp52_prefilter(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(rp52_dest);
    if (any(id.xy >= size)) { return; }
    let cube = id.z / 6u;
    let last = rp52_bake.records[cube].gain_lod.w;
    // floor(log2(size)) decreases by exactly one per mip, including odd sizes.
    let level = firstLeadingBit(textureDimensions(rp52_source, 0).x) - firstLeadingBit(size.x);
    if (f32(level) > last) { return; }
    let uv = (vec2f(id.xy) + 0.5) * 2.0 / vec2f(size) - 1.0;
    let ray = normalize(rp52_face_ray(id.z % 6u, uv));
    let rgb = rp52_convolve(ray, i32(cube), f32(level) / max(last, 1.0));
    textureStore(rp52_dest, vec2i(id.xy), i32(id.z), vec4f(clamp(rgb, vec3f(0), vec3f(65504.0)), 1));
}
