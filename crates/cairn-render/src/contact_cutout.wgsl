// Solid parts of glTF `alphaMode: MASK` surfaces. Appended to contact_visibility.wgsl.
struct Cutout { flags:vec4<f32>, emission:vec4<f32>, transmission:vec4<f32> };
@group(2) @binding(0) var cutout_color:texture_2d<f32>;
@group(2) @binding(3) var cutout_sampler:sampler;
@group(2) @binding(6) var<uniform> cutout:Cutout;
struct CutoutGeo { @builtin(position) pos:vec4<f32>, @location(0) n:vec3<f32>, @location(1) uv:vec2<f32> };
@vertex fn cutout_vs(@location(0) p:vec3<f32>, @location(1) n:vec3<f32>,
                     @location(2) x:vec4<f32>, @location(3) y:vec4<f32>,
                     @location(4) z:vec4<f32>, @location(5) t:vec4<f32>,
                     @location(8) uv:vec2<f32>) -> CutoutGeo {
    // The same transform as geom_vs of contact_visibility.wgsl.
    let m=mat4x4<f32>(x,y,z,t);
    let cof=mat3x3<f32>(cross(y.xyz,z.xyz),cross(z.xyz,x.xyz),cross(x.xyz,y.xyz));
    return CutoutGeo(cam.vp*(m*vec4<f32>(p,1.0)),(cof*n)*sign(dot(x.xyz,cof[0])),uv);
}
@fragment fn cutout_fs(i:CutoutGeo)->@location(0) vec4<f32> {
    // The same test as is_cut_out of shader.wgsl.
    let texels=vec2<f32>(textureDimensions(cutout_color));
    let level=max(0.0,log2(max(length(dpdx(i.uv)*texels),length(dpdy(i.uv)*texels))));
    let coverage=textureSample(cutout_color,cutout_sampler,i.uv).a;
    if(coverage<cutout.emission.w*mix(1.0,0.5,clamp(level*0.25,0.0,1.0))){discard;}
    let n=i.n*inverseSqrt(max(1e-20,dot(i.n,i.n)));
    return vec4<f32>(n*0.5+0.5,1.0);
}
