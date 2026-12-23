// Opaque terrain replaces the glTF material block only on terrain draws.
// Grass, rock, sand, snow in array slices and in all four-channel controls.
struct TerrainParams {
    elevation: vec4<f32>,  // sand -> grass, grass -> snow
    slope: vec4<f32>,      // cos(end), cos(begin), texture height stops, reserved
    frequency: vec4<f32>,  // repeats per world unit
    roughness: vec4<f32>,  // perceptual
    paint: vec4<f32>,      // world origin XZ, reciprocal cell size, opacity
}

struct TerrainSurface {
    geo: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    weights: vec4<f32>,
}

@group(2) @binding(7) var<uniform> terrain_params: TerrainParams;
@group(2) @binding(8) var terrain_layers: texture_2d_array<f32>;
@group(2) @binding(9) var terrain_repeat: sampler;
@group(2) @binding(10) var terrain_paint: texture_2d<f32>;

fn terrain_coverage(p: vec3<f32>, up: f32) -> vec4<f32> {
    let e = terrain_params.elevation;
    let soil = smoothstep(terrain_params.slope.x, terrain_params.slope.y, up);
    let grass = smoothstep(e.x, e.y, p.y);
    let snow = smoothstep(e.z, e.w, p.y);
    // The elevation ramps cannot overlap. Cliffs, including overhangs, stay rock.
    let automatic = vec4<f32>(soil * (grass - snow), 1.0 - soil, soil * (1.0 - grass), soil * snow);

    let grid = terrain_params.paint;
    if (grid.w == 0.0) { return automatic; }
    // Editor samples live on vertices. Clamp to texel centers before lookup
    // so a repeating layer sampler never wraps paint across the terrain edge.
    let size = vec2<f32>(textureDimensions(terrain_paint));
    let cell = clamp((p.xz - grid.xy) * grid.z, vec2<f32>(0.0), size - 1.0);
    let paint = textureSampleLevel(terrain_paint, terrain_repeat, (cell + 0.5) / size, 0.0);
    let sum = dot(paint, vec4<f32>(1.0));
    // Unpainted coverage stays automatic. Overfull texels are normalized.
    return automatic * (1.0 - grid.w * min(sum, 1.0)) + paint * (grid.w / max(sum, 1.0));
}

// Same ZY/XZ/XY convention as uv_unwrap::BoxProjection::project_triplanar.
// Explicit world derivatives keep mip selection valid when a layer or axis
// has zero weight in only part of a pixel quad. Repeat wrapping is in hardware.
fn terrain_texel(i: i32, axes: vec3<f32>, p: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> vec4<f32> {
    var t = vec4<f32>(0.0);
    if (axes.x > 0.0) {
        t += axes.x * textureSampleGrad(terrain_layers, terrain_repeat, p.zy, i, dx.zy, dy.zy);
    }
    if (axes.y > 0.0) {
        t += axes.y * textureSampleGrad(terrain_layers, terrain_repeat, p.xz, i, dx.xz, dy.xz);
    }
    if (axes.z > 0.0) {
        t += axes.z * textureSampleGrad(terrain_layers, terrain_repeat, p.xy, i, dx.xy, dy.xy);
    }
    return t;
}

// Pass the unperturbed world normal and dpdx/dpdy of world position.
// The caller owns all normal detail, shadows, direct lighting, IBL and fog.
fn terrain_surface(p: vec3<f32>, normal: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> TerrainSurface {
    let len2 = dot(normal, normal);
    let n = select(vec3<f32>(0.0, 1.0, 0.0), normal * inverseSqrt(max(len2, 1e-12)), len2 > 1e-12);
    let n4 = (n * n) * (n * n);
    let axes = n4 / dot(n4, vec3<f32>(1.0));
    let coverage = terrain_coverage(p, n.y);
    var texels: array<vec4<f32>, 4>;
    var heights = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        if (coverage[i] > 0.0) {
            let f = terrain_params.frequency[i];
            let t = terrain_texel(i, axes, p * f, dx * f, dy * f);
            texels[i] = t;
            heights[i] = t.a;
        }
    }

    // Linear alpha is relief, not opacity. Multiplication preserves exact
    // exclusions. Bounded stops keep the denominator >= 2^-8 before rounding.
    let score = coverage * exp2((saturate(heights) - 1.0) * terrain_params.slope.z);
    let weights = score / dot(score, vec4<f32>(1.0));
    let rgb = texels[0].rgb * weights.x + texels[1].rgb * weights.y
            + texels[2].rgb * weights.z + texels[3].rgb * weights.w;
    let r = terrain_params.roughness;
    let roughness = sqrt(clamp(dot(weights, r * r), 0.0016, 1.0));
    return TerrainSurface(n, rgb, roughness, weights);
}
