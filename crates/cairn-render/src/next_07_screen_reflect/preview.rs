//! A deterministic GPU comparison with prelit triangle meshes and a tiled floor.
//! The only difference between panels is the floor's SSR replacement weight.
use super::*;
use glam::vec3;
use std::f32::consts::{PI, TAU};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

fn material(normal: Vec3, color: Vec3) -> [[f32; 4]; 4] {
    [
        normal.extend(1.0).to_array(),
        color.extend(1.0).to_array(),
        [0.0; 4],
        [0.0; 4],
    ]
}

fn geometry(strength: f32) -> Vec<Vertex> {
    let mut v = vec![];
    let panel = |x, y, z, w, h| {
        [
            vec3(x, y, z),
            vec3(x + w, y, z),
            vec3(x + w, y + h, z),
            vec3(x, y + h, z),
        ]
    };
    quad(
        &mut v,
        panel(-24.0, -0.1, -7.0, 48.0, 22.0),
        material(Vec3::Z, vec3(0.038, 0.068, 0.115)),
    );
    for x in -22..22 {
        quad(
            &mut v,
            panel(x as f32 * 0.9, 0.0, -6.9, 0.04, 15.0),
            material(Vec3::Z, vec3(0.026, 0.05, 0.082)),
        );
    }
    for x in -18..18 {
        for z in -7..9 {
            let a = vec3(x as f32, 0.0, z as f32);
            let b = Vec3::X;
            let c = Vec3::Z;
            let tile = 1.0 + ((x + z) & 1) as f32 * 0.15;
            quad(
                &mut v,
                [a, a + b, a + b + c, a + c],
                [
                    [0.0, 1.0, 0.0, 0.1],
                    [0.037 * tile, 0.057 * tile, 0.085 * tile, 1.0],
                    [0.03, 0.05, 0.08, 0.0],
                    [strength; 4],
                ],
            );
        }
    }
    // Vertical strips, seen at an angle to make their depth ordering visible.
    for i in 0..4 {
        let x = -3.95 + i as f32 * 0.52;
        let height = 3.8 - i as f32 * 0.42;
        let z = -1.9 + i as f32 * 0.24;
        let tint = vec3(0.04, 0.72, 1.0) * (0.8 + 0.4 * i as f32);
        let [a, b, c, d] = panel(x, 0.0, z, 0.35, height);
        quad(&mut v, [a, b, c, d], material(Vec3::Z, tint));
        let side = Vec3::Z * 0.35;
        quad(
            &mut v,
            [b, b - side, c - side, c],
            material(Vec3::X, tint * 0.15),
        );
        quad(
            &mut v,
            [d, c, c - side, d - side],
            material(Vec3::Y, tint * 1.25),
        );
    }
    // Interpolated vertex lighting. The SSR pass receives the rasterized image
    // and depth only, with no access to the generating shapes.
    let sun = vec3(-0.48, 0.79, 0.42).normalize();
    for sphere in [false, true] {
        let vertex = |i: usize, j: usize| {
            let (su, cu) = (i as f32 * TAU / 128.0).sin_cos();
            let (sv, cv) = (j as f32 * PI / 32.0).sin_cos();
            let (p, n, albedo) = if sphere {
                let normal = vec3(su * sv, cv, cu * sv);
                (
                    vec3(2.72, 0.90, -0.38) + normal * 0.90,
                    normal,
                    vec3(1.6, 1.26, 0.62),
                )
            } else {
                let axis = vec3(cu, su, 0.0);
                let normal = axis * cv + Vec3::Z * sv;
                (
                    vec3(0.0, 1.68, -0.8) + axis * 1.3 + normal * 0.38,
                    normal,
                    vec3(1.45, 0.12, 0.04),
                )
            };
            let light = 0.13 + n.dot(sun).max(0.0);
            let glint = n.dot((sun + Vec3::Z).normalize()).max(0.0).powi(36) * 0.85;
            let [nr, color, env, gain] = material(n, albedo * light + glint);
            [p.extend(1.0).to_array(), nr, color, env, gain]
        };
        for i in 0..128 {
            for j in 0..if sphere { 32 } else { 64 } {
                let a = vertex(i, j);
                let c = vertex(i + 1, j + 1);
                v.extend([a, vertex(i + 1, j), c, a, c, vertex(i, j + 1)]);
            }
        }
    }
    v
}

#[test]
#[ignore = "requires a headless wgpu adapter"]
fn reflected_floor() {
    let mut fixture = Fixture::new(WIDTH, HEIGHT);
    let eye = vec3(2.6, 2.8, 9.5);
    let vp = Mat4::perspective_rh(
        41.0_f32.to_radians(),
        WIDTH as f32 / HEIGHT as f32,
        0.1,
        60.0,
    ) * Mat4::look_at_rh(eye, vec3(0.0, 0.5, -0.85), Vec3::Y);
    let mut draw = |gain| {
        fixture.draw(
            vp,
            eye,
            &geometry(gain),
            SsrQuality::High.preset(),
            Settings::filmic(0.0),
            false,
        )
    };
    let base = draw(0.0);
    let ssr = draw(0.52);
    let row = WIDTH as usize * 4;
    let changed = base
        .as_chunks::<4>()
        .0
        .iter()
        .zip(ssr.as_chunks::<4>().0)
        .filter(|(a, b)| {
            a[..3]
                .iter()
                .zip(b.iter())
                .any(|(a, b)| a.abs_diff(*b) > 10)
        })
        .count();
    eprintln!("SSR floor, pixels changed by >10/255: {changed}");
    assert!(changed > (WIDTH * HEIGHT / 20) as usize);
    assert_eq!(&base[..row * 160], &ssr[..row * 160]);
    if let Some(path) = std::env::var_os("CAIRN_SSR_PREVIEW") {
        let pixels = base
            .chunks_exact(row)
            .zip(ssr.chunks_exact(row))
            .flat_map(|(a, b)| a.iter().chain(b).copied())
            .collect::<Vec<_>>();
        image::save_buffer(path, &pixels, WIDTH * 2, HEIGHT, image::ColorType::Rgba8).unwrap();
    }
}
