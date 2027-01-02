const SSCS_REACH = 0.85;
const SSCS_START = 0.045;
const SSCS_STEPS = 12u;
const SSCS_NEAR_FADE = 20.0;
const SSCS_FAR_FADE = 40.0;

fn sscs_valid_depth(d: f32) -> bool { return d >= 0.0 && d < 1.0; }
fn sscs_reconstruct(texel: vec2i, dims: vec2f, d:f32)->vec3f {
    let uv=(vec2f(texel)+0.5)/dims;
    let h=cam.inv_vp*vec4f(uv*vec2f(2.0,-2.0)+vec2f(-1.0,1.0),d,1.0);
    return h.xyz/h.w;
}
fn sscs_hit(receiver: vec3f, origin: vec3f, ray_point: vec3f,
    blocker: vec3f, normal: vec3f, light: vec3f, view_forward:vec3f,
    bias:f32, thickness:f32, footprint:f32) -> f32 {
    // Must be above the biased receiver plane, on the finite world-space
    // segment, close to the ray, and only slightly in front of it in depth.
    let height=dot(blocker-receiver,normal);
    let along=dot(blocker-origin,light);
    let separation=dot(ray_point-blocker,view_forward);
    let lateral=length(blocker-ray_point+view_forward*separation);
    let to_ray=length(blocker-(origin+light*along));
    if !(height > bias*1.35 && along >= SSCS_START*0.65 && along <= SSCS_REACH
      && separation >= -0.003 && separation < thickness
      && lateral <= footprint && to_ray <= max(footprint,thickness)) {
        return 0.0;
    }
    return (1.0-smoothstep(SSCS_REACH*0.65,SSCS_REACH,along))
         * (1.0-smoothstep(thickness*0.55,thickness,max(separation,0.0)));
}

fn sscs_direct_visibility(ij:vec2i, dims:vec2f, d:f32, receiver:vec3f, normal:vec3f)->f32 {
    // Negative alpha is an explicit host opt-in. CameraUniform defaults use
    // positive alpha; never mistake an ordinary capture for the main view.
    if !(cam.sun_color.w < 0.0) || !sscs_valid_depth(d) { return 1.0; }
    let light_raw=-cam.sun_dir.xyz;
    let light_len=dot(light_raw,light_raw);
    let view_raw=-cross(cam.inv_vp[0].xyz,cam.inv_vp[1].xyz);
    let view_len=dot(view_raw,view_raw);
    if !(light_len>1e-7 && view_len>1e-15) { return 1.0; }
    let l=light_raw*inverseSqrt(light_len);
    let fw=view_raw*inverseSqrt(view_len);
    let eye_dist=distance(receiver,cam.eye.xyz);
    if !(dot(normal,l)>0.05 && eye_dist<SSCS_FAR_FADE) { return 1.0; }
    let extent=vec2i(dims);
    let clip_w=abs((cam.vp*vec4f(receiver,1.0)).w);
    let y_proj=length(vec3f(cam.vp[0].y,cam.vp[1].y,cam.vp[2].y));
    let world_pixel=2.0*clip_w/max(dims.y*y_proj,0.0001);
    let bias=clamp(0.012+world_pixel*0.2,0.012,0.035);
    let thickness=clamp(0.045+world_pixel*0.8,0.045,0.10);
    let footprint=clamp(0.015+world_pixel*0.7,0.015,0.065);
    let origin=receiver+normal*bias;
    var best=0.0;
    for (var k=0u;k<SSCS_STEPS;k++) {
        let t=mix(SSCS_START,SSCS_REACH,f32(k)/f32(SSCS_STEPS-1u));
        let ray_point=origin+l*t;
        let h=cam.vp*vec4f(ray_point,1.0);
        if !(h.w>0.00001 && h.z>=0.0 && h.z<h.w) { continue; }
        let uv=h.xy/h.w*vec2f(0.5,-0.5)+0.5;
        if !(all(uv>=vec2f(0.0)) && all(uv<vec2f(1.0))) { continue; }
        let q=vec2i(floor(uv*dims));
        if all(q==ij) {continue;}
        if any(q<vec2i(0)) || any(q>=extent) {continue;}
        let qd=textureLoad(depths,q,0);
        if !sscs_valid_depth(qd) {continue;}
        let blocker=sscs_reconstruct(q,dims,qd);
        best=max(best,sscs_hit(receiver,origin,ray_point,blocker,normal,l,fw,bias,thickness,footprint));
    }
    return clamp(1.0-best*(1.0-smoothstep(SSCS_NEAR_FADE,SSCS_FAR_FADE,eye_dist)),0.0,1.0);
}


// Separate direct-output fragment; existing RG16F horizon entry stays untouched.
@fragment fn visibility_direct_fs(@builtin(position) pixel:vec4f)->@location(0) vec4f {
    let ij=vec2i(pixel.xy);
    let result=direct_visibility(ij);
    if !(cam.ambient_color.w>0.5) || result.y>=65504.0 {return result;}
    return vec4f(horizon_visibility(ij),result.z,0.0);
}
// Unoccluded ambient, receiver distance and the direct sun channel.
fn direct_visibility(ij:vec2i)->vec4f {
    let dims=vec2f(textureDimensions(depths));
    let d=textureLoad(depths,ij,0);
    if !sscs_valid_depth(d) {return vec4f(1.0,65504.0,1.0,0.0);}
    let p=sscs_reconstruct(ij,dims,d);
    let ao=vec2f(1.0,min(distance(p,cam.eye.xyz),65000.0));
    var direct=1.0;
    if cam.sun_color.w<0.0 {
        let raw=textureLoad(normals,ij,0).xyz*2.0-1.0;
        let len=dot(raw,raw);
        if len>1e-7 {direct=sscs_direct_visibility(ij,dims,d,p,raw*inverseSqrt(len));}
    }
    return vec4f(ao,direct,0.0);
}
