// Append once to shader.wgsl. Only direct_ggx is provided by the host.
struct NaturalParams {
    // kind (0 rock, 1 leaf), wetness/transmission, porosity/depth, normal Y sign
    controls: vec4<f32>,
    // linear transmission filter RGB, wet film perceptual roughness
    optics: vec4<f32>,
}

struct NaturalGradients {
    dx: vec3<f32>,
    dy: vec3<f32>,
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
}

struct NaturalSurface {
    geo: vec3<f32>,
    n: vec3<f32>,
    reflected: vec3<f32>,
    transmitted: vec3<f32>,
    roughness: f32,
    leaf: bool,
}

// Evaluate derivatives and sample textures before divergent control flow.
// 'geo' is the original unit world normal. vs_main already applied the
// instance determinant to tangent.w. Do not apply it again on mirrored meshes.
fn natural_normal(geo: vec3<f32>, tangent: vec4<f32>, g: NaturalGradients,
                  texel: vec3<f32>, scale: f32, y_sign: f32) -> vec3<f32> {
    if (scale == 0.0) { return geo; }
    let ts = texel * 2.0 - 1.0;
    if (ts.z < 0.0 || dot(ts, ts) < 1e-10) { return geo; }

    var t = tangent.xyz - geo * dot(geo, tangent.xyz);
    var handedness = tangent.w;
    let min_t2 = max(1e-20, 1e-12 * dot(tangent.xyz, tangent.xyz));
    if (abs(handedness) < 0.5 || dot(t, t) <= min_t2) {
        // Inverse UV Jacobian, dropping a common positive scale. Reject
        // nearly parallel UV gradients independently of texture density.
        let det = g.uv_dx.x * g.uv_dy.y - g.uv_dx.y * g.uv_dy.x;
        if (det * det <= 1e-12 * dot(g.uv_dx, g.uv_dx) * dot(g.uv_dy, g.uv_dy)) {
            return geo;
        }
        let du = (g.dx * g.uv_dy.y - g.dy * g.uv_dx.y) * sign(det);
        let dv = (g.dy * g.uv_dx.x - g.dx * g.uv_dy.x) * sign(det);
        t = du - geo * dot(geo, du);
        let triple = dot(cross(geo, t), dv);
        if (dot(t, t) < 1e-30 || triple * triple <= 1e-12 * dot(du, du) * dot(dv, dv)) {
            return geo;
        }
        handedness = sign(triple);
    }
    t = normalize(t);
    let b = cross(geo, t) * sign(handedness);
    // glTF scales XY only. Rescale the whole vector before normalization to
    // avoid squaring a huge (but finite) imported normalTexture.scale.
    let divisor = max(1.0, abs(scale));
    let mapped = (t * ts.x + b * (ts.y * y_sign)) * (scale / divisor) + geo * (ts.z / divisor);
    if (dot(mapped, mapped) < 1e-20) { return geo; }
    return normalize(mapped);
}

// All colors are linear. Both materials are dielectrics. Prepare only once
// per fragment and reuse n and roughness for direct lighting and the IBL.
fn natural_surface(params: NaturalParams, albedo: vec3<f32>, roughness: f32,
                   geo: vec3<f32>, mapped: vec3<f32>, v: vec3<f32>) -> NaturalSurface {
    let base = saturate(albedo);
    let r = clamp(roughness, 0.04, 1.0);
    let amount = saturate(params.controls.y);
    if (params.controls.x > 0.5) {
        // Choose the visible side using the unperturbed normal. Negate the
        // whole mapped vector together with it, keeping UV handedness intact.
        let side = select(-1.0, 1.0, dot(geo, v) >= 0.0);
        let front = geo * side;
        // Fade steep relief near the eye horizon, avoiding a discontinuous
        // jump or an invalid N.V when a perturbed normal faces away.
        let weight = smoothstep(0.0, 0.08, dot(mapped * side, v));
        let n = normalize(mix(front, mapped * side, weight));
        let filter_rgb = saturate(params.optics.rgb) * exp2(-max(params.controls.z, 0.0));
        // Absorption removes part of the diverted diffuse energy.
        return NaturalSurface(front, n, base * (1.0 - amount), base * amount * filter_rgb, r, true);
    }

    if (amount == 0.0) {
        return NaturalSurface(geo, mapped, base, vec3<f32>(0.0), r, false);
    }
    let porosity = saturate(params.controls.z);
    // Pores darken as they fill. A porous surface develops a smooth external
    // film later than sealed stone. Interpolate in GGX alpha = roughness^2.
    let film = amount * (1.0 - porosity * (1.0 - amount));
    let wet_r = clamp(params.optics.w, 0.04, r);
    let adjusted_r = sqrt(mix(r * r, wet_r * wet_r, film));
    let body = base * (1.0 - 0.45 * porosity * amount);
    let n = normalize(mix(mapped, geo, 0.5 * film));
    return NaturalSurface(geo, n, body, vec3<f32>(0.0), adjusted_r, false);
}

// The host GGX already includes N.L, Fresnel, and Lambert diffuse. Opposite
// hemispheres get a diffuse thin-sheet BTDF with the same dielectric F0.
// Multiply the result by incident radiance and visibility exactly once.
fn natural_direct(s: NaturalSurface, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let reflected = direct_ggx(s.n, v, l, s.reflected, 0.0, s.roughness);
    let back_cos = saturate(-dot(s.n, l));
    return reflected + s.transmitted * (back_cos * (0.96 / 3.14159265));
}

// Front and back follow the host ambient convention (irradiance / pi,
// already visibility-weighted). The host adds one specular IBL separately.
fn natural_ambient(s: NaturalSurface, front: vec3<f32>, back: vec3<f32>) -> vec3<f32> {
    return s.reflected * front + 0.96 * s.transmitted * back;
}

// Use for PCSS bias and the box-shadow guard, not as an extra light factor.
fn natural_shadow_cos(s: NaturalSurface, l: vec3<f32>) -> f32 {
    let nl = dot(s.n, l);
    return saturate(select(nl, abs(nl), s.leaf));
}

fn natural_shadow_offset(s: NaturalSurface, l: vec3<f32>) -> vec3<f32> {
    return select(s.geo, -s.geo, s.leaf && dot(s.geo, l) < 0.0);
}
