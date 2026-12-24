use glam::{IVec2, Mat4, Vec2, Vec3};
const REACH: f32 = 0.85;
const START: f32 = 0.045;
const STEPS: u32 = 12;
const NEAR: f32 = 20.;
const FAR: f32 = 40.;
#[derive(Clone, Copy)]
struct Cam {
    vp: Mat4,
    inv: Mat4,
    eye: Vec3,
    light: Vec3,
    enabled: bool,
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn valid_depth(d: f32) -> bool {
    (0.0..1.0).contains(&d)
}
fn reconstruct(cam: Cam, ij: IVec2, dim: Vec2, d: f32) -> Vec3 {
    let uv = (ij.as_vec2() + Vec2::splat(0.5)) / dim;
    let h = cam.inv * Vec3::new(uv.x * 2. - 1., 1. - uv.y * 2., d).extend(1.);
    h.truncate() / h.w
}
fn project(cam: Cam, p: Vec3, dim: Vec2) -> Option<IVec2> {
    let h = cam.vp * p.extend(1.);
    if !(h.w > 1e-5 && h.z >= 0. && h.z < h.w) {
        return None;
    }
    let uv = Vec2::new(0.5 + h.x / h.w * 0.5, 0.5 - h.y / h.w * 0.5);
    if !(uv.min_element() >= 0. && uv.max_element() < 1.) {
        return None;
    }
    Some((uv * dim).floor().as_ivec2())
}
fn hit(
    receiver: Vec3,
    origin: Vec3,
    ray: Vec3,
    blocker: Vec3,
    n: Vec3,
    l: Vec3,
    fw: Vec3,
    bias: f32,
    thickness: f32,
    foot: f32,
) -> f32 {
    let height = (blocker - receiver).dot(n);
    let along = (blocker - origin).dot(l);
    let gap = (ray - blocker).dot(fw);
    let lateral = (blocker - ray + fw * gap).length();
    let side = (blocker - (origin + l * along)).length();
    if !(height > bias * 1.35
        && along >= START * 0.65
        && along <= REACH
        && gap >= -0.003
        && gap < thickness
        && lateral <= foot
        && side <= foot.max(thickness))
    {
        return 0.;
    }
    (1. - smooth(REACH * 0.65, REACH, along))
        * (1. - smooth(thickness * 0.55, thickness, gap.max(0.)))
}
fn visibility(cam: Cam, ij: IVec2, size: IVec2, n: Vec3, depth: impl Fn(IVec2) -> f32) -> f32 {
    if !cam.enabled {
        return 1.;
    }
    let d = depth(ij);
    if !valid_depth(d) {
        return 1.;
    }
    let dims = size.as_vec2();
    let p = reconstruct(cam, ij, dims, d);
    let normal = n.normalize_or_zero();
    let l = cam.light.normalize_or_zero();
    let fw = -cam
        .inv
        .x_axis
        .truncate()
        .cross(cam.inv.y_axis.truncate())
        .normalize_or_zero();
    let eye_dist = p.distance(cam.eye);
    if !(normal.dot(l) > 0.05 && fw.length_squared() > 0. && eye_dist < FAR) {
        return 1.;
    }
    let y = Vec3::new(cam.vp.x_axis.y, cam.vp.y_axis.y, cam.vp.z_axis.y).length();
    let wp = 2. * (cam.vp * p.extend(1.)).w.abs() / (dims.y * y).max(0.0001);
    let bias = (0.012 + wp * 0.2).clamp(0.012, 0.035);
    let thickness = (0.045 + wp * 0.8).clamp(0.045, 0.10);
    let foot = (0.015 + wp * 0.7).clamp(0.015, 0.065);
    let origin = p + normal * bias;
    let mut best: f32 = 0.;
    for k in 0..STEPS {
        let t = START + (REACH - START) * (k as f32 / (STEPS - 1) as f32);
        let ray = origin + l * t;
        let Some(q) = project(cam, ray, dims) else {
            continue;
        };
        if q == ij || q.min_element() < 0 || q.x >= size.x || q.y >= size.y {
            continue;
        }
        let qd = depth(q);
        if !valid_depth(qd) {
            continue;
        }
        best = best.max(hit(
            p,
            origin,
            ray,
            reconstruct(cam, q, dims, qd),
            normal,
            l,
            fw,
            bias,
            thickness,
            foot,
        ));
    }
    (1. - best * (1. - smooth(NEAR, FAR, eye_dist))).clamp(0., 1.)
}
fn camera(eye_z: f32) -> Cam {
    let eye = Vec3::new(0., 0., eye_z);
    let vp = Mat4::orthographic_rh(-1., 1., -1., 1., 0.1, 150.)
        * Mat4::look_to_rh(eye, -Vec3::Z, Vec3::Y);
    Cam {
        vp,
        inv: vp.inverse(),
        eye,
        light: Vec3::new(0.6, 0., 0.8),
        enabled: true,
    }
}
fn depth_z(c: Cam, z: f32) -> f32 {
    let h = c.vp * Vec3::new(0., 0., z).extend(1.);
    h.z / h.w
}
#[test]
fn wgsl_prototype_validates() {
    let s = super::CONTACT_SOURCE;
    let module =
        naga::front::wgsl::parse_str(s).unwrap_or_else(|e| panic!("{}", e.emit_to_string(s)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap();
}
#[test]
fn flat_noop_sky_and_offscreen() {
    let c = camera(3.);
    let size = IVec2::splat(128);
    let mid = IVec2::splat(64);
    let flat = |q: IVec2| {
        assert!(q.min_element() >= 0 && q.max_element() < 128);
        depth_z(c, 0.)
    };
    assert_eq!(visibility(c, mid, size, Vec3::Z, flat), 1.);
    assert_eq!(visibility(c, IVec2::new(127, 64), size, Vec3::Z, flat), 1.);
    assert_eq!(visibility(c, mid, size, Vec3::Z, |_| 1.), 1.);
    assert_eq!(
        visibility(
            Cam {
                enabled: false,
                ..c
            },
            mid,
            size,
            Vec3::Z,
            |_| panic!("disabled cannot sample depth")
        ),
        1.
    );
    assert_eq!(
        visibility(
            Cam {
                light: -Vec3::Z,
                ..c
            },
            mid,
            size,
            Vec3::Z,
            flat
        ),
        1.
    );
}
#[test]
fn near_blocker_detected_far_blockers_rejected() {
    let c = camera(3.);
    let size = IVec2::splat(128);
    let mid = IVec2::splat(64);
    let sample = |height: f32, q: IVec2| {
        // Analytic opaque panel over an x-band crossing the projected light ray.
        let x = (q.x as f32 + 0.5) / 128. * 2. - 1.;
        depth_z(
            c,
            if (0.13..0.20).contains(&x) && q.y.abs_diff(mid.y) < 5 {
                height
            } else {
                0.
            },
        )
    };
    let near = visibility(c, mid, size, Vec3::Z, |q| sample(0.245, q));
    let far = visibility(c, mid, size, Vec3::Z, |q| sample(1.3, q));
    println!("near panel visibility={near:.3}, remote foreground visibility={far:.3}");
    assert!(near < 0.3);
    assert_eq!(far, 1.);
    let far_camera = camera(60.);
    assert_eq!(
        visibility(far_camera, mid, size, Vec3::Z, |_| depth_z(far_camera, 0.)),
        1.
    );
}
#[test]
fn direct_shadow_min_never_compounds_ao_or_map() {
    let direct = |map: f32, contact: f32| map.min(contact);
    assert_eq!(direct(0., 0.3), 0.);
    assert_eq!(direct(0.4, 0.6), 0.4);
    assert_eq!(direct(1., 0.3), 0.3);
    assert_eq!(direct(0.4, 1.), 0.4);
}
