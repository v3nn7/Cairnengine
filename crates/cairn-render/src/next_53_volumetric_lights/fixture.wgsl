// Isolated readback fixture. A pinhole camera looks down -Z at a gallery.
// Rays hit actual boxes. The first pass writes both linear color and device
// depth, so a foreground plinth can occlude a beam in the production pass.
struct TestHit { t: f32, n: vec3f, albedo: vec3f, emit: vec3f }

fn test_box(h: TestHit, ray: vec3f, pos: vec3f, radius: vec3f, color: vec3f, glow: vec3f) -> TestHit {
    let p = pos - vl.eye_end.xyz;
    let t0 = (p - radius) / ray;
    let t1 = (p + radius) / ray;
    let lo = min(t0, t1);
    let hi = max(t0, t1);
    let t = max(max(lo.x, lo.y), lo.z);
    if (t < 0.0 || t > min(min(hi.x,hi.y),hi.z) || t >= h.t) { return h; }
    let normal = -sign(ray) * step(vec3f(t), lo);
    return TestHit(t, normal, color, glow);
}

struct TestOutput {
    @location(0) color: vec4f,
    @builtin(frag_depth) z: f32,
}

@fragment fn test_scene(in: VlVertex) -> TestOutput {
    let uv = in.position.xy / vec2f(960.0, 540.0);
    let clip = vec4f(uv * vec2f(2.0,-2.0) + vec2f(-1.0,1.0), 0.5, 1.0);
    let world = vl.inverse * clip;
    let eye = vl.eye_end.xyz;
    let ray = normalize(world.xyz - eye * world.w);
    let black = vec3f(0.0);
    let stone = vec3f(0.26,0.28,0.32);
    var h = TestHit(128.0, vec3f(0.0,1.0,0.0), black, black);
    h = test_box(h, ray, vec3f(0.0,-0.1,0.0),vec3f(12.0,0.1,24.0),stone,black);
    h = test_box(h, ray, vec3f(0.0,6.1,0.0),vec3f(12.0,0.1,24.0),stone,black);
    h = test_box(h, ray, vec3f(0.0,3.0,-12.0),vec3f(12.0,3.0,0.1),stone,black);
    for (var i=0; i<6; i++) {
        let z = 2.0 - f32(i)*2.6;
        h = test_box(h,ray,vec3f(0.0,5.75,z),vec3f(8.0,0.25,0.2),stone*0.4,black);
        for (var j=0; j<2; j++) {
            let x = select(-4.55,4.55,j==1);
            h = test_box(h,ray,vec3f(x,3.0,z),vec3f(0.28,3.0,0.32),stone*0.7,black);
            h = test_box(h,ray,vec3f(x,0.21,z),vec3f(0.42,0.21,0.46),stone,black);
            h = test_box(h,ray,vec3f(1.22*x,2.9,z),vec3f(0.12,3.0,1.3),stone*0.33,black);
            h = test_box(h,ray,vec3f(1.18*x,0.36,z),vec3f(0.03,0.025,1.2),black,vec3f(0.26,0.62,0.96));
        }
    }
    h = test_box(h,ray,vec3f(-2.37,0.48,2.25),vec3f(0.38,0.48,0.43),stone,black);
    h = test_box(h,ray,vec3f(2.87,0.7,0.6),vec3f(0.51,0.7,0.48),stone,black);
    for (var i=0; i<3; i++) {
        let lamp = vl.lamps[i];
        let pos = lamp.position_range.xyz;
        let emission = lamp.power_inner.xyz * 0.12;
        h = test_box(h,ray,pos+vec3f(0.0,1.5,0.0),vec3f(0.018,1.5,0.018),stone,black);
        h = test_box(h,ray,pos+vec3f(0.0,0.16,0.0),vec3f(0.24,0.12,0.24),stone*0.3,black);
        h = test_box(h,ray,pos,vec3f(0.16,0.05,0.16),black,emission);
    }
    let p = eye + h.t * ray;
    let tile = abs(fract(p.xz * 0.95) - 0.5);
    let join = smoothstep(0.485,0.5,max(tile.x,tile.y));
    let albedo = h.albedo * select(1.0,1.0-0.65*join,h.n.y>0.9);
    var surface = h.emit + albedo * vec3f(0.016,0.027,0.048);
    for (var i=0; i<3; i++) {
        let lamp = vl.lamps[i];
        let delta = lamp.position_range.xyz - p;
        let d = length(delta);
        let l = normalize(delta);
        let a = lamp.axis_outer;
        var cone = 1.0;
        if (a.w >= 0.0) { cone = smoothstep(a.w,lamp.power_inner.w,dot(a.xyz,-l)); }
        let r = d / lamp.position_range.w;
        let falloff = saturate(1.0 - r*r*r*r);
        let light = lamp.power_inner.rgb * cone * falloff * falloff / max(d*d,0.01);
        let spec = pow(saturate(dot(h.n, normalize(l-ray))), 64.0) * 0.13;
        surface += light * exp(-vl_tau(lamp.position_range.y,p.y,d)) *
            saturate(dot(h.n,l)) * (albedo / 3.14159265 + spec);
    }
    let air = ca_air(eye.y,vec3f(0.0,-1.0,0.0),black,vec3f(0.018,0.034,0.061),vec3f(0.014,0.022,0.035));
    let hdr = ca_composite(ca_transport(air,ray,h.t,1.0,false),surface);
    let z = (256.0 / 255.9) * (1.0 - 0.1 / (-ray.z * h.t));
    return TestOutput(vec4f(hdr,1.0),z);
}
