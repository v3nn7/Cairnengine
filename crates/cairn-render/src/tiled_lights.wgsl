// A 2 KiB page starts with 32 triples of vec4f (position, power,
// axis), then 127 u32 axis masks and one list pointer. Use the same
// binding for optional contiguous cell lists following the active pages.
@group(1) @binding(14) var<storage,read> light_data:array<vec4u>;
fn light_word(word:u32)->u32 {
    return light_data[word>>2u][word&3u];
}
// The geometric normal of a thin sheet is oriented towards the eye by
// the foliage shader. The rear lobe models diffuse transmission through
// pigment plus a broader forward peak when looking towards the emitter.
// A zero weight leaves opaque materials on the regular GGX path.
fn punctual_surface(n:vec3f,v:vec3f,dir:vec3f,base:vec3f,metal:f32,rough:f32,sheet:f32)->vec3f {
    let incidence=dot(n,dir);
    if incidence<=0.0 {
        if sheet<=0.0 {return vec3f(0);}
        let alignment=max(0.,dot(-v,dir));
        let phase=alignment*alignment;
        let forward=0.46+0.74*phase*phase;
        let filter_color=vec3f(1.04,0.87,0.38);
        return base*filter_color*(sheet*(-incidence)*forward/3.14159265);
    }
    return direct_ggx(n,v,dir,base,metal,rough);
}
fn tiled_emitter(i:u32,p:vec3f,n:vec3f,v:vec3f,base:vec3f,metal:f32,rough:f32,sheet:f32)->vec3f {
    let pos=bitcast<vec4f>(light_data[i]);
    let delta=pos.xyz-p;
    let d2=dot(delta,delta);
    if d2>=pos.w*pos.w || (sheet<=0.0 && dot(delta,n)<=0.0) {return vec3f(0);}
    let dir=delta*inverseSqrt(max(d2,1e-10));
    let axis=bitcast<vec4f>(light_data[i+2u]);
    let cone=select(1.0,smoothstep(0.819152,0.906308,dot(-dir,axis.xyz)),axis.w>0.5);
    if cone<=0.0 {return vec3f(0);}
    let power=bitcast<vec4f>(light_data[i+1u]);
    return punctual_surface(n,v,dir,base,metal,rough,sheet)*power.rgb*(power.w*cone*punctual_attenuation(d2,pos.w));
}
fn tiled_surface(p:vec3f,n:vec3f,v:vec3f,base:vec3f,metal:f32,rough:f32,sheet:f32)->vec3f {
    if camera.debug_flags.y<=4.0 || (sheet<=0.0 && dot(n,v)<=0.0) {return vec3f(0);}
    let clip=camera.view_proj*vec4f(p,1);
    let xy=vec2u(clamp((clip.xy/max(clip.w,0.0001)+1.0)*vec2f(8,4),vec2f(0),vec2f(15,7)));
    // Exponent and top three mantissa bits of positive clip W, as in
    // depth_bin on the host. 0.25 maps to 0 and 1792 maps to 102.
    let z=(bitcast<u32>(clamp(clip.w,0.25,1792.0))>>20u)-1000u;
    var sum=vec3f(0);
    let table=light_data[127u].w;
    if table!=0u {
        let cell=table+xy.x+16u*xy.y+128u*z;
        let end=light_word(cell+1u);
        for(var i=light_word(cell);i<end;i++) {
            sum+=tiled_emitter(light_word(i),p,n,v,base,metal,rough,sheet);
        }
    } else {
        let pages=(u32(camera.debug_flags.y)-4u+31u)/32u;
        for(var pg=0u;pg<pages;pg++){
            let masks=pg*512u+384u;
            var bits=light_word(masks+xy.x)
                   & light_word(masks+16u+xy.y)
                   & light_word(masks+24u+z);
            while bits!=0u {
                let slot=firstTrailingBit(bits);
                bits &= bits-1u;
                sum+=tiled_emitter(pg*128u+slot*3u,p,n,v,base,metal,rough,sheet);
            }
        }
    }
    return sum;
}
fn tiled_lighting(p:vec3f,n:vec3f,v:vec3f,base:vec3f,metal:f32,rough:f32)->vec3f {
    return tiled_surface(p,n,v,base,metal,rough,0.);
}
