// Forward material extension. Group 3 binding 0 remains contact_visibility.
struct DecalProjector {
    world_to_box: mat4x4f,
    u_edge: vec4f,
    z_strength: vec4f,
    rect: vec4f,
    tint_opacity: vec4f,
    orm_amount: vec4f,
    fade: vec2f,
    layer: u32,
    flags: u32,
}

struct DecalBatch {
    header: vec4u,
    items: array<DecalProjector, 64>,
}

@group(3) @binding(1) var<uniform> decal_batch: DecalBatch;
@group(3) @binding(2) var decal_color: texture_2d_array<f32>;
@group(3) @binding(3) var decal_normals: texture_2d_array<f32>;
@group(3) @binding(4) var decal_orm: texture_2d_array<f32>;
@group(3) @binding(5) var decal_sampler: sampler;

const DECAL_COLOR = 1u;
const DECAL_NORMAL = 2u;
const DECAL_ORM = 4u;
const DECAL_MULTIPLY = 8u;
const DECAL_TWO_SIDED = 16u;
const DECAL_CROPPED = 32u;

struct DecalSurface {
    albedo: vec3f,
    normal: vec3f,
    orm: vec3f,
}

// Equivalent to decal_system::evaluate_decal_sample. Use the geometric normal
// for coverage so the height details from an earlier decal cannot cull a later one.
fn decal_weight(d: DecalProjector, local: vec3f, geo_n: vec3f) -> f32 {
    let a = abs(local);
    if any(a > vec3f(1.0)) { return 0.0; }
    var incidence = clamp(dot(geo_n, d.z_strength.xyz), -1.0, 1.0);
    if (d.flags & DECAL_TWO_SIDED) != 0u { incidence = abs(incidence); }
    var angle = step(d.fade.x, incidence);
    if d.fade.x - d.fade.y > 1e-6 {
        angle = smoothstep(d.fade.y, d.fade.x, incidence);
    }
    var edge = vec3f(1.0);
    if d.u_edge.w > 1e-6 {
        edge = smoothstep(vec3f(0.0), vec3f(d.u_edge.w), vec3f(1.0) - a);
    }
    return d.tint_opacity.a * angle * edge.x * edge.y * edge.z;
}

fn decal_relief(n: vec3f, d: DecalProjector, texel: vec3f, opacity: f32) -> vec3f {
    // Exact neutral for the common RGB8 normal [128, 128, 255].
    let map = clamp((texel * 255.0 - 128.0) / 127.0, vec3f(-1.0), vec3f(1.0));
    let u = d.u_edge.xyz;
    let z = d.z_strength.xyz;
    // A descending U range mirrors the stamp and its tangent-space relief.
    let detail = u * (map.x * sign(d.rect.z - d.rect.x)) + cross(z, u) * map.y;
    // Parallel transport the projector tangent plane onto the current shading
    // normal. Choosing the nearer pole keeps both UV axes on a two-sided hit.
    let pole = select(z, -z, dot(z, n) < 0.0);
    let tangent = detail - (pole + n) * (dot(detail, n) / (1.0 + dot(pole, n)));
    let mapped = n * max(map.z, 0.0) + tangent * d.z_strength.w;
    if dot(mapped, mapped) < 1e-10 { return n; }
    return normalize(mix(n, normalize(mapped), opacity));
}

// Input normals are unit length, dx/dy are derivatives of world position
// taken before divergent control flow. No screen depth or extra sort pass.
fn pbr_decals_apply(world: vec3f, geo_n: vec3f, dx: vec3f, dy: vec3f,
                    base: DecalSurface) -> DecalSurface {
    var s = base;
    let count = min(decal_batch.header.x, 64u);
    for (var i = 0u; i < count; i++) {
        let d = decal_batch.items[i];
        let local = (d.world_to_box * vec4f(world, 1.0)).xyz;
        let weight = decal_weight(d, local, geo_n);
        if weight <= 0.0 { continue; }

        let span = d.rect.zw - d.rect.xy;
        var uv = d.rect.xy + span * (0.5 * local.xy + 0.5);
        var du = (d.world_to_box * vec4f(dx, 0.0)).xy * (0.5 * span);
        var dv = (d.world_to_box * vec4f(dy, 0.0)).xy * (0.5 * span);
        if (d.flags & DECAL_CROPPED) != 0u {
            // An arbitrary packed atlas cannot guarantee gutters in lower mips.
            // Clamp to texel centers on each axis and pin only cropped tiles to LOD 0.
            let half_texel = 0.5 / vec2f(textureDimensions(decal_color, 0));
            let center = (d.rect.xy + d.rect.zw) * 0.5;
            let radius = max(abs(span) * 0.5 - half_texel, vec2f(0.0));
            uv = clamp(uv, center - radius, center + radius);
            du = vec2f(0.0);
            dv = vec2f(0.0);
        }
        let layer = i32(d.layer);
        let paint = textureSampleGrad(decal_color, decal_sampler, uv, layer, du, dv);
        let alpha = weight * paint.a;
        if alpha <= 0.0 { continue; }
        if (d.flags & DECAL_COLOR) != 0u {
            var color = saturate(paint.rgb * d.tint_opacity.rgb);
            if (d.flags & DECAL_MULTIPLY) != 0u { color *= s.albedo; }
            s.albedo = mix(s.albedo, color, alpha);
        }
        if (d.flags & DECAL_NORMAL) != 0u && d.z_strength.w > 0.0 {
            let texel = textureSampleGrad(decal_normals, decal_sampler, uv, layer, du, dv);
            s.normal = decal_relief(s.normal, d, texel.xyz, alpha);
        }
        if (d.flags & DECAL_ORM) != 0u && d.orm_amount.w > 0.0 {
            let orm = textureSampleGrad(decal_orm, decal_sampler, uv, layer, du, dv);
            let values = saturate(orm.rgb * d.orm_amount.rgb);
            let w = alpha * d.orm_amount.w;
            // Blend GGX alpha, then convert back to perceptual roughness.
            let rough = max(values.g, 0.04);
            let r2 = mix(s.orm.y * s.orm.y, rough * rough, w);
            s.orm = vec3f(mix(s.orm.x, values.r, w), sqrt(r2), mix(s.orm.z, values.b, w));
        }
    }
    return s;
}
