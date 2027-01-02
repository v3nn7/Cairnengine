// WGSL port of github.com/simeonradivoev/NNAO (MIT, see LICENSE in this folder).
// Appended to contact_visibility.wgsl, which owns groups 0 and 1.
@group(2) @binding(0) var filters:texture_2d_array<f32>;

const F_SCALE=array<vec4f,4>(
    vec4f(2.364370,2.399485,0.889055,4.055205),
    vec4f(1.418117,1.505182,1.105307,1.728971),
    vec4f(1.181042,1.292263,2.136337,1.616358),
    vec4f(1.317336,2.012828,1.945621,5.841383));
const F_BIAS=array<vec4f,4>(
    vec4f(-1.296360,-0.926747,-0.441784,-3.308158),
    vec4f(-0.491502,-0.789398,-0.328302,-1.141073),
    vec4f(-0.535625,-0.900996,-0.405372,-1.030838),
    vec4f(-0.530946,-1.091267,-1.413035,-3.908190));
const X_MEAN=vec4f(0.000052,-0.000003,-0.000076,0.004600);
const X_STD=vec4f(0.047157,0.052956,0.030938,0.056321);
const Y_STD=0.116180;
// Each column is one row of the published matrix, so M * h equals transpose(W) * h there.
const W1=mat4x4f(
    vec4f(-0.147624,-0.150471,0.154306,-0.006904),
    vec4f(0.303306,0.057305,-0.240071,0.036727),
    vec4f(0.009158,-0.371759,-0.259837,0.302215),
    vec4f(-0.111847,-0.183312,0.044680,-0.190296));
const W2=mat4x4f(
    vec4f(0.212815,0.028991,0.105671,-0.111834),
    vec4f(0.316173,-0.166099,0.058121,-0.170316),
    vec4f(0.135707,-0.478362,-0.156021,-0.413203),
    vec4f(-0.097283,0.189983,0.019879,-0.260882));
const W3=vec4f(0.774455,0.778138,-0.318566,-0.523377);
const B0=vec4f(0.428451,2.619065,3.756697,1.636395);
const B1=vec4f(0.566310,1.877808,1.316716,1.091115);
const B2=vec4f(0.033848,0.036487,-1.316707,-1.067260);
const B3=0.151472;
const A0=vec4f(0.326746,-0.380245,0.179183,0.104307);
const A1=vec4f(0.255981,0.009228,0.211068,0.110055);
const A2=vec4f(-0.252365,0.016463,-0.232611,0.069798);
const A3=-0.553760;
const C0=vec4f(0.482399,0.562806,0.947146,0.460560);
const C1=vec4f(0.670060,1.090481,0.461880,0.322837);
const C2=vec4f(0.760696,1.016398,1.686991,1.744554);
const C3=0.777760;

const NNAO_SAMPLES=8;
const NNAO_RADIUS=0.85;
const TURN=6.28318531;

fn prelu(x:vec4f,a:vec4f,b:vec4f)->vec4f {return b*max(x,vec4f(0))+a*min(x,vec4f(0));}

fn neural_visibility(ij:vec2i)->vec2f {
    let extent=vec2i(textureDimensions(depths)); let dims=vec2f(extent);
    let d=textureLoad(depths,ij,0);
    if d>=1.0 {return vec2f(1.0,65504.0);}
    let p=reconstruct(ij,dims,d);
    let eye_dist=min(distance(p,cam.eye.xyz),65000.0);
    // The network expects a view space with X right, Y up and Z away from the camera.
    let right=normalize(cam.inv_vp[0].xyz);
    let up=normalize(cam.inv_vp[1].xyz);
    let ahead=cross(up,right);
    let clip_w=abs((cam.vp*vec4f(p,1.0)).w);
    let y_proj=length(vec3f(cam.vp[0].y,cam.vp[1].y,cam.vp[2].y));
    let radius_px=NNAO_RADIUS*0.5*dims.y*y_proj/max(clip_w,0.001);
    if radius_px<1.5 {return vec2f(1.0,eye_dist);}
    // Undersampled close-ups use a smaller world radius.
    let radius=NNAO_RADIUS*min(1.0,90.0/radius_px);
    let view=mat3x3f(right,up,ahead);
    let n=(textureLoad(normals,ij,0).xyz*2.0-1.0)*view;
    let cell=vec2u(ij)&vec2u(3u);
    let turn=f32((cell.x*5u+cell.y*9u+(cell.x^cell.y)*2u)&15u)/16.0;
    var h=vec4f(0);
    for(var i=0;i<NNAO_SAMPLES;i++){
        let t=f32(i+1)/f32(NNAO_SAMPLES+1);
        let weight=3.14159265*31.0*31.0*t/f32(NNAO_SAMPLES*2);
        let angle=TURN*(2.5*t+turn);
        let offset=t*vec2f(cos(angle),sin(angle));
        var x=vec4f(0);
        let target_clip=cam.vp*vec4f(p+(right*offset.x+up*offset.y)*radius,1.0);
        let uv=target_clip.xy/max(target_clip.w,1e-5)*vec2f(0.5,-0.5)+0.5;
        let q=vec2i(floor(uv*dims));
        if all(q>=vec2i(0)) && all(q<extent) {
            let qd=textureLoad(depths,q,0);
            if qd<1.0 {
                let delta=reconstruct(q,dims,qd)-p;
                let m=(textureLoad(normals,q,0).xyz*2.0-1.0)*view;
                x=vec4f(m-n,dot(delta,ahead)/radius)*saturate(1.0-length(delta)/radius);
                x=x*vec4f(-1,1,-1,-1);
            }
        }
        x=(x-X_MEAN)/X_STD;
        let texel=vec2i(offset*15.0+15.5);
        for(var k=0;k<4;k++){
            let f=textureLoad(filters,texel,k,0)*F_SCALE[k]+F_BIAS[k];
            h[k]+=weight*dot(f,x);
        }
    }
    h=prelu(h+B0,A0,C0);
    h=prelu(W1*h+B1,A1,C1);
    h=prelu(W2*h+B2,A2,C2);
    let y=dot(W3,h)+B3;
    let occlusion=saturate((C3*max(y,0.0)+A3*min(y,0.0))*Y_STD);
    return vec2f(1.0-min(0.86,occlusion),eye_dist);
}
@fragment fn neural_fs(@builtin(position) pixel:vec4f)->@location(0) vec2f {return neural_visibility(vec2i(pixel.xy));}
@fragment fn neural_direct_fs(@builtin(position) pixel:vec4f)->@location(0) vec4f {
    let direct=direct_visibility(vec2i(pixel.xy));
    if !(cam.ambient_color.w>0.5) {return vec4f(direct.xyz,0);}
    return vec4f(neural_visibility(vec2i(pixel.xy)),direct.z,0);
}
