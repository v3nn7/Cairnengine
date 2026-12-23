// Test-only HDR room. Both panels sample the same two captures.
struct Quad {
    @builtin(position) clip: vec4f,
    @location(0) ndc: vec2f,
}
@vertex fn fullscreen(@builtin(vertex_index) index: u32) -> Quad {
    let p = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3))[index];
    return Quad(vec4f(p,0,1), p);
}

@fragment fn checks(q: Quad) -> @location(0) vec4f {
    if (q.clip.x >= 8.0) {
        let x = select(-2.5, -3.0, q.clip.x >= 10.0);
        let world = vec3f(select(-1.0, x, q.clip.x >= 9.0),0,0);
        return vec4f(rp52_environment(world,vec3f(0,0,1),0.0,vec3f(1)),1);
    }
    let i = min(7u, u32(q.clip.x));
    let x = array<f32, 8>(-1.0,-0.1,0.5,1.0,5.5,4.75,-1.0,-1.0)[i];
    let roughness = select(select(0.0,1.0,i==6u),0.375,i==7u);
    let color = rp52_environment(vec3f(x,0,0), vec3f(0,1,0), roughness, vec3f(0.25,0.5,0.75));
    return vec4f(color,1);
}

const amber = vec3f(1.0,0.32,0.072);
const ice = vec3f(0.20,0.70,1.0);

fn emitter(distance_to_edge: f32) -> f32 {
    let d = max(distance_to_edge,0.0);
    return 7.0 * (1.0 - smoothstep(0.0,0.025,d)) + 1.4*exp(-14.0*d) + 0.28*exp(-3.8*d);
}

// The radiance field used for the captures is also the visible background.
fn room(o: vec3f, ray: vec3f) -> vec3f {
    let sides = select(vec3f(-6.8,-3.1,-6.0), vec3f(6.8,5.0,7.0), ray > vec3f(0));
    let travel = abs(sides - o) / max(abs(ray), vec3f(1e-6));
    let p = o + ray * min(min(travel.x, travel.y), travel.z);
    var rgb = vec3f(0.022,0.032,0.052);
    if (p.y > 4.999) {
        let bands = abs(fract(p.x * 0.25 + 0.5) - 0.5) * 4.0;
        rgb += vec3f(1.0,0.955,0.9) * emitter(max(bands-0.38, abs(p.z) - 3.1));
    } else if (p.y < -3.099) {
        rgb += vec3f(0.012);
    } else if (p.z < -5.999) {
        let circle = abs(length(p.xy - vec2f(-2.35,2.10)) - 1.23);
        rgb += amber * emitter(circle - 0.047);
        let bar = abs(fract((p.x - 1.43) / 0.63 + 0.5) - 0.5) * 0.63;
        let style = max(max(bar - 0.060, abs(p.x - 3.32) - 2.07), abs(p.y - 2.16) - 1.62);
        rgb += ice * emitter(style);
        let seams = abs(fract(p.x * 0.68) - 0.5);
        rgb *= 0.86 + 0.14 * smoothstep(0.0,0.012,seams);
        rgb += vec3f(0.065,0.078,0.093) * exp(-abs(p.y)*0.65);
    } else if (abs(p.x) > 6.79) {
        let bar = abs(fract(p.z * 0.33) - 0.5);
        rgb += select(amber,ice,p.x>0.0) * emitter(max(bar - 0.085, abs(p.y-1.6) - 2.1));
    } else {
        rgb += vec3f(0.87,0.90,1.0) * emitter(max(abs(abs(p.x)-3.3) - 0.80, abs(p.y-2.3)-1.65));
    }
    return rgb;
}

@compute @workgroup_size(8,8)
fn capture_room(@builtin(global_invocation_id) id: vec3u) {
    let o = vec3f(select(-2.3,2.3,id.z>=6u),1.45,0.0);
    let uv = (vec2f(id.xy)+0.5)*2.0/vec2f(textureDimensions(rp52_dest))-1.0;
    let ray = normalize(rp52_face_ray(id.z%6u, uv));
    textureStore(rp52_dest, vec2i(id.xy), i32(id.z), vec4f(room(o,ray),1));
}

const spheres = array<vec4f,3>(
    vec4f(-1.90,0.645,0.12,0.645),
    vec4f(0.0,0.97,-0.53,0.97),
    vec4f(1.90,0.645,0.12,0.645),
);
const finishes = array<vec4f,3>(
    vec4f(0.97,0.55,0.28,0.14),
    vec4f(0.92,0.94,0.95,0.048),
    vec4f(0.61,0.77,0.88,0.32),
);

fn shade(screen: vec2f) -> vec3f {
    let eye = vec3f(0.0,1.65,5.5);
    let ray = normalize(vec3f(screen.x*704.0/448.0,screen.y-0.34,-2.7));
    var hit = 1e3;
    var object = 3u;
    if (ray.y < -0.0001) {
        let floor_t = -eye.y/ray.y;
        if (eye.z + ray.z*floor_t >= -6.0) { hit = floor_t; }
    }
    for (var i = 0u; i < 3u; i++) {
        let delta = eye - spheres[i].xyz;
        let b = dot(delta,ray);
        let disc = b*b - dot(delta,delta) + spheres[i].w*spheres[i].w;
        if (disc > 0.0) {
            let t = -b-sqrt(disc);
            if (t>0.0 && t<hit) { hit=t; object=i; }
        }
    }
    if (hit >= 1e3) { return room(eye,ray); }
    let world = eye + ray*hit;
    var n = vec3f(0,1,0);
    var f0 = vec3f(0.225,0.242,0.265);
    var rough = 0.115;
    var ao = 1.0;
    var diffuse = vec3f(0.022,0.027,0.038);
    if (object < 3u) {
        n = normalize(world - spheres[object].xyz);
        f0 = finishes[object].xyz;
        rough = finishes[object].w;
        ao = 0.26 + 0.74*smoothstep(0.0,0.48,world.y);
        diffuse = vec3f(0.002);
    } else {
        for (var i = 0u; i < 3u; i++) {
            let d = length(world.xz-spheres[i].xz) / spheres[i].w;
            ao *= 1.0 - 0.77*exp(-1.32*d*d) - 0.22*exp(-14.0*d*d);
        }
        let tile = abs(fract(world.xz*0.65+0.5)-0.5);
        let seam = smoothstep(0.494,0.5,max(tile.x,tile.y));
        rough += seam * 0.42;
        ao *= (1.0-0.48*seam);
    }
    let outgoing = reflect(ray,n);
    let env = rp52_environment(world,outgoing,rough,vec3f(0.070,0.084,0.115));
    let fresnel = f0+(max(vec3f(1.0-rough),f0)-f0)*pow(1.0-max(dot(n,-ray),0.0),5.0);
    return (diffuse+env*fresnel*(1.0-0.35*rough*rough))*ao;
}

@fragment fn preview(q: Quad) -> @location(0) vec4f {
    if (abs(q.ndc.x)>0.994) { return vec4f(0.004,0.005,0.008,1.0); }
    var light = vec3f(0.0);
    for (var i = 0u; i < 4u; i++) {
        let offset = vec2f(f32(i%2u)-0.5,f32(i/2u)-0.5)/vec2f(704,448);
        light += shade(q.ndc + offset)*0.25;
    }
    let c = light*1.12;
    let mapped = (c*(2.51*c+0.03))/(c*(2.43*c+0.59)+0.14);
    return vec4f(saturate(mapped),1.0);
}
