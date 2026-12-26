//! Directional and finite-scene regressions for optional sky reflection.
use super::*;
use std::cell::Cell;

struct Plane {
    sky: Vec3,
    albedo: Vec3,
    positive_x_limit: f32,
    primary: Cell<usize>,
    visibility: Cell<usize>,
}
impl Plane {
    fn new(sky: Vec3, albedo: Vec3, positive_x_limit: f32) -> Self {
        Self {
            sky,
            albedo,
            positive_x_limit,
            primary: Cell::new(0),
            visibility: Cell::new(0),
        }
    }
    fn reset(&self) {
        self.primary.set(0);
        self.visibility.set(0);
    }
}
impl Scene for Plane {
    fn trace(&self, p: Vec3, d: Vec3) -> Option<Hit> {
        self.primary.set(self.primary.get() + 1);
        (d.y < 0.).then_some(Hit {
            distance: -p.y / d.y,
            normal: Vec3::Y,
            diffuse: self.albedo,
            emission: Vec3::ZERO,
        })
    }
    fn sky(&self, _: Vec3) -> Vec3 {
        self.sky
    }
    fn occluded(&self, _: Vec3, d: Vec3) -> bool {
        self.visibility.set(self.visibility.get() + 1);
        d.x > self.positive_x_limit
    }
}
fn close(a: Vec3, b: Vec3, tolerance: f32) {
    assert!((a - b).abs().max_element() < tolerance, "{a:?} vs {b:?}");
}

#[test]
fn sky_bounce_obeys_diffuse_albedo_and_visibility_without_adding_sky_twice() {
    let plain = Baker::new(Quality::Preview, None).unwrap();
    let bounce = Baker::new(Quality::Preview, None)
        .unwrap()
        .with_sky_diffuse_bounce(true);
    let sky = Vec3::new(0.25, 0.5, 0.75);
    for albedo in [Vec3::ONE, Vec3::new(0.8, 0.4, 0.2), Vec3::ZERO] {
        for mask in [-1., 0., 1.] {
            let scene = Plane::new(sky, albedo, mask);
            let old = plain.capture(&scene, Vec3::Y, 1.).unwrap();
            assert_eq!(scene.primary.get(), 256);
            assert_eq!(scene.visibility.get(), 0);
            scene.reset();
            let new = bounce.capture(&scene, Vec3::Y, 1.).unwrap();
            assert_eq!(scene.primary.get(), 256);
            assert_eq!(
                scene.visibility.get(),
                if albedo == Vec3::ZERO { 0 } else { 128 }
            );
            assert_eq!(new.depth, old.depth);
            // Upward rays see exactly the same primary sky. Downward rays
            // intersect the floor and reflect only its visible sky fraction.
            close(Vec3::from_slice(&old.faces[3]), Vec3::ZERO, 1e-5);
            close(Vec3::from_slice(&new.faces[2]), sky, 1e-5);
            let expected = sky * albedo * (mask + 1.) * 0.5;
            close(
                Vec3::from_slice(&new.faces[3]),
                expected,
                if mask == 0. { 0.015 } else { 1e-5 },
            );
        }
    }
}

#[test]
fn black_sky_does_not_change_direct_sun_or_add_visibility_rays() {
    let scene = Plane::new(Vec3::ZERO, Vec3::ONE, 1.);
    let sun = Some(Sun {
        direction: Vec3::Y,
        irradiance: Vec3::splat(std::f32::consts::PI),
        radius: 0.01,
    });
    let mut b = Baker::new(Quality::Preview, sun).unwrap();
    let old = b.capture(&scene, Vec3::Y, 1.).unwrap();
    let calls = scene.visibility.get();
    scene.reset();
    b.set_sky_diffuse_bounce(true);
    let new = b.capture(&scene, Vec3::Y, 1.).unwrap();
    assert_eq!(old.faces, new.faces);
    assert_eq!(old.depth, new.depth);
    assert_eq!(scene.visibility.get(), calls);
    scene.reset();
    b.set_sky_diffuse_bounce(false);
    let restored = b.capture(&scene, Vec3::Y, 1.).unwrap();
    assert_eq!(restored.faces, old.faces);
    assert_eq!(scene.visibility.get(), calls);
}
