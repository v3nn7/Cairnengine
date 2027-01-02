// CairnPhysicsShader: snow that gives way. A field of cells around the viewer stores how far the
// surface moved and how hard the snow was packed.
//
// Each step presses the field below feet and objects, pushes the displaced snow up beside them,
// and lets walls that are too steep slide down. `shape` then turns the field into the vertices of
// the visible surface.
struct Params {
    // First cell of the field now and in the last step, in cells of the world.
    origin:vec2i, before:vec2i,
    // First cell of the mesh, and the part of it that a finer mesh covers.
    window:vec2i, inner_low:vec2i,
    inner_high:vec2i,
    points:u32, stride:i32,
    cell:f32, dt:f32, fresh:f32, presses:u32,
    // Corner of the coarse map of the undisturbed snow in meters, and the size of its cells.
    map_low:vec2f, map_cell:f32, map_side:u32,
}
// A box or an ellipsoid that touches the snow. `inverse` leads from the world into the unit shape.
struct Press {
    inverse:mat4x4f,
    half:vec3f, round:f32,
    speed:f32, spare_a:f32, spare_b:f32, spare_c:f32,
}
const SIDE:i32=1024;
@group(0) @binding(0) var<uniform> q:Params;
// Height of the ground and thickness of the undisturbed snow.
@group(0) @binding(1) var<storage,read> map:array<vec2f>;
@group(0) @binding(2) var<storage,read> old:array<vec2f>;
@group(0) @binding(3) var<storage,read_write> next:array<vec2f>;
@group(0) @binding(4) var<storage,read> presses:array<Press>;
@group(0) @binding(5) var<storage,read_write> vertices:array<f32>;
@group(0) @binding(6) var<storage,read_write> extras:array<f32>;

fn slot(c:vec2i)->u32 {
    let w=((c%SIDE)+SIDE)%SIDE;
    return u32(w.y*SIDE+w.x);
}
fn inside(c:vec2i,low:vec2i)->bool {
    return all(c>=low) && all(c<low+SIDE);
}
// Cells that the field did not contain in the last step begin untouched.
fn state(c:vec2i,low:vec2i)->vec2f {
    if !inside(c,low) {return vec2f(0.);}
    return old[slot(c)];
}
fn ground(c:vec2i)->vec2f {
    let p=(vec2f(c)*q.cell-q.map_low)/q.map_cell;
    let i=clamp(vec2i(floor(p)),vec2i(0),vec2i(i32(q.map_side)-2));
    let f=clamp(p-vec2f(i),vec2f(0.),vec2f(1.));
    let k=u32(i.y)*q.map_side+u32(i.x);
    let a=map[k];
    let b=map[k+1u];
    let c0=map[k+q.map_side];
    let d=map[k+q.map_side+1u];
    let m=mix(mix(a,b,f.x),mix(c0,d,f.x),f.y);
    // Beside a wall the map has no snow, and a mixed value would hang in the air.
    return vec2f(m.x,select(m.y,0.,min(min(a.y,b.y),min(c0.y,d.y))<=0.));
}
// Lowest and highest point of a shape on a vertical line. The first is above the second if the
// line misses it. `margin` widens the shape sideways.
fn span(s:Press,p:vec2f,margin:f32)->vec2f {
    let grow=s.half/(s.half+vec3f(margin));
    let o=(s.inverse*vec4f(p.x,0.,p.y,1.)).xyz*grow;
    let d=(s.inverse*vec4f(0.,1.,0.,0.)).xyz*grow;
    if s.round>0.5 {
        let a=dot(d,d);
        let b=dot(o,d);
        let e=b*b-a*(dot(o,o)-1.);
        if e<=0. {return vec2f(1.,-1.);}
        return (vec2f(-b)+vec2f(-1.,1.)*sqrt(e))/a;
    }
    let r=select(d,vec3f(1e-6),abs(d)<vec3f(1e-6));
    let one=(-1.-o)/r;
    let two=(1.-o)/r;
    let low=min(one,two);
    let high=max(one,two);
    return vec2f(max(max(low.x,low.y),low.z),min(min(high.x,high.y),high.z));
}
@compute @workgroup_size(8,8) fn press(@builtin(global_invocation_id) id:vec3u) {
    let c=q.origin+((vec2i(id.xy)-q.origin)%SIDE+SIDE)%SIDE;
    let g=ground(c);
    if g.y<=0.004 {next[slot(c)]=vec2f(0.);return;}
    let s=state(c,q.before);
    var d=s.x;
    var packed=s.y;
    // Loose snow slides until it rests at about 42 degrees. Packed snow stands steeper.
    for(var k=0;k<4;k++){
        let step=array<vec2i,4>(vec2i(1,0),vec2i(-1,0),vec2i(0,1),vec2i(0,-1))[k];
        let t=state(c+step,q.before);
        if s.x==0. && t.x==0. {continue;}
        let h=ground(c+step);
        if h.y<=0.004 {continue;}
        let rise=(h.x+h.y+t.x)-(g.x+g.y+s.x);
        let rest=q.cell*(0.90+1.5*max(s.y,t.y));
        let over=max(0.,abs(rise)-rest);
        // Only what is there can slide.
        let source=select(g.y+s.x,h.y+t.x,rise>0.);
        d+=sign(rise)*over*0.20*clamp(source/0.05,0.,1.);
    }
    d=mix(d,0.,clamp(q.fresh*q.dt,0.,1.));
    packed=mix(packed,0.,clamp(q.fresh*q.dt,0.,1.));
    let p=vec2f(c)*q.cell;
    for(var k=0u;k<q.presses;k++){
        let shape=presses[k];
        let top=g.x+g.y+d;
        let hit=span(shape,p,0.);
        if hit.x<hit.y {
            if hit.x<top && hit.y>g.x {
                // Snow can be pressed to about an eighth of its depth.
                let goal=max(hit.x,g.x+0.13*g.y);
                let sunk=max(0.,top-goal);
                d-=sunk;
                packed=clamp(packed+sunk/max(g.y,0.05)*1.3,0.,1.);
            }
            continue;
        }
        // A foot moves less snow than a crate.
        let reach=min(select(0.16,0.075,shape.round>0.5),0.05+0.5*g.y);
        let near=span(shape,p,reach);
        if near.x<near.y && near.x<top && near.y>g.x && near.x<g.x+g.y {
            // Snow that gave way rises beside the shape, in crumbs and not in a smooth wall.
            let crumb=0.55+0.9*fract(sin(dot(vec2f(c),vec2f(12.9898,78.233)))*43758.5453);
            let high=g.y*0.42*crumb;
            let gain=min(1.,shape.speed*q.dt*5.);
            d=max(d,mix(d,high,gain*step(0.,d+0.02)));
        }
    }
    next[slot(c)]=vec2f(clamp(d,-g.y,g.y*0.7+0.02),packed);
}
struct Surface { y:f32, packed:f32, moved:f32, there:bool }
fn surface(c:vec2i)->Surface {
    let g=ground(c);
    if g.y<=0.004 {return Surface(g.x-0.35,0.,0.,false);}
    var s=state(c,q.origin);
    if q.stride>1 {
        // The coarse mesh shows the mean, or narrow tracks would flicker in and out.
        let r=q.stride/2;
        s=s*2.;
        for(var k=0;k<4;k++){
            s+=state(c+r*array<vec2i,4>(vec2i(1,1),vec2i(-1,1),vec2i(1,-1),vec2i(-1,-1))[k],q.origin);
        }
        s/=6.;
    }
    return Surface(g.x+g.y+s.x,s.y,s.x,true);
}
@compute @workgroup_size(8,8) fn shape(@builtin(global_invocation_id) id:vec3u) {
    if any(id.xy>=vec2u(q.points)) {return;}
    let i=vec2i(id.xy);
    let c=q.window+i*q.stride;
    let s=surface(c);
    var y=s.y;
    var n=vec3f(0.,1.,0.);
    if s.there {
        let w=f32(q.stride)*q.cell;
        let a=surface(c-vec2i(q.stride,0));
        let b=surface(c+vec2i(q.stride,0));
        let e=surface(c-vec2i(0,q.stride));
        let f=surface(c+vec2i(0,q.stride));
        let x=vec2f(select(s.y,a.y,a.there),select(s.y,b.y,b.there));
        let z=vec2f(select(s.y,e.y,e.there),select(s.y,f.y,f.there));
        n=normalize(vec3f(x.x-x.y,2.*w,z.x-z.y));
        y+=0.004*f32(q.stride);
    }
    // The edge tucks under the snow around it, and the coarse mesh makes room for the fine one.
    if any(i==vec2i(0)) || any(i==vec2i(i32(q.points)-1)) {y-=0.22;}
    if all(c>q.inner_low) && all(c<q.inner_high) {y-=0.6;}
    let k=(id.y*q.points+id.x)*6u;
    let p=vec2f(c)*q.cell;
    vertices[k]=p.x;
    vertices[k+1u]=y;
    vertices[k+2u]=p.y;
    vertices[k+3u]=n.x;
    vertices[k+4u]=n.y;
    vertices[k+5u]=n.z;
    extras[k]=s.packed;
    extras[k+1u]=s.moved;
    extras[k+2u]=0.;
    extras[k+3u]=0.;
    extras[k+4u]=0.;
    extras[k+5u]=0.;
}
