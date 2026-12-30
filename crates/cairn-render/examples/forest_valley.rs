//! Capture the same interactive scene from the ridge, river and woodland floor.
//! Timed paths exclude swaps, PNG IO and startup. Use --playback to
//! overlap CPU work on the next frame with GPU execution of the last one.
//! --stills-only takes one capture per selected camera, skipping repeated
//! timing draws, variant comparisons and subsequent motion paths.
#[path = "forest_valley/playback.rs"]
mod playback;
use cairn_render::forest::sun_shower::{GOLDEN_BEND, river_flight as air_pose};
use cairn_render::{GpuContext, OffscreenTarget, SceneRenderer, ShadingMode};
use cairn_scene::{FlyCamera, LightComponent, LightKind, Scene};
use glam::Vec3;
use std::{path::Path, time::Instant};

fn changed(a: &[u8], b: &[u8], threshold: u8) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > threshold))
        .count()
}

fn centre_rgb_change(before: &[u8], after: &[u8], w: u32, h: u32) -> f64 {
    let mut delta = 0_u64;
    let mut samples = 0;
    for row in h / 4..3 * h / 4 {
        for col in w / 3..2 * w / 3 {
            let start = ((row * w + col) * 4) as usize;
            for i in start..start + 3 {
                delta += u64::from(before[i].abs_diff(after[i]));
                samples += 1;
            }
        }
    }
    delta as f64 / samples as f64
}

fn sun_shower(scene: &mut Scene) {
    use cairn_render::forest::sun_shower as preset;
    preset::weather(scene.forest.as_mut().unwrap());
    scene.sun_direction = preset::direction();
    scene.sun_color = preset::SUN;
    scene.sky_color = preset::SKY;
    scene.ambient_color = preset::AMBIENT;
}

// Track one stand across the sun. Keep the light fixed as the camera
// arcs from the edge of the clearing down towards the lower branches.
fn transmission_pose(scene: &Scene, t: f32) -> anyhow::Result<([f32; 3], [f32; 3], f32)> {
    let forest = scene.forest.unwrap();
    let [x, y, z, h] = forest
        .tree(-3, 3)
        .ok_or_else(|| anyhow::anyhow!("Missing birch"))?;
    let turn = 0.88 * t - 0.44;
    let (s, c) = turn.sin_cos();
    let dir = Vec3::new(c * x - s * z, 0., s * x + c * z).normalize();
    let root = Vec3::new(x, y, z);
    let mut eye = root - dir * (18.5 - 12.5 * t);
    eye.y = forest.ground(eye.x, eye.z) + 2.25 + 1.6 * (1. - t);
    let aim = root + Vec3::Y * h * (0.78 - 0.22 * t);
    Ok((eye.to_array(), aim.to_array(), 36. + t * 11.))
}

fn rim_sun(scene: &mut Scene) {
    scene.sun_direction = Vec3::new(0.65, -0.46, -0.76).normalize();
    scene.sun_color = [2.04, 1.64, 1.08];
}

fn walk_camera(scene: &Scene, t: f32, height: f32, down: f32) -> FlyCamera {
    let x = -6. - 7.5 * t;
    let z = -10. - 3. * t;
    let y = scene.forest.unwrap().ground(x, z);
    let dir = Vec3::new(-0.74, -down, -0.67).normalize();
    FlyCamera {
        position: Vec3::new(x, y + height, z),
        yaw: dir.z.atan2(dir.x),
        pitch: dir.y.asin(),
        fov_y_radians: 58_f32.to_radians(),
        ..Default::default()
    }
}

// Pull away from the spreading tree at the clearing. Arc across the
// lower stem before looking up into its first pair of major limbs.
fn bole_camera(scene: &Scene, t: f32) -> anyhow::Result<FlyCamera> {
    let forest = scene.forest.unwrap();
    let [x, y, z, h] = forest
        .tree(4, 0)
        .ok_or_else(|| anyhow::anyhow!("Missing spreading tree"))?;
    let root = Vec3::new(x, y, z);
    let inward = Vec3::new(-x, 0., -z).normalize();
    let u = t * t * (3. - 2. * t);
    let turn = -0.64 + 0.94 * u;
    let radial = inward * turn.cos() + inward.cross(Vec3::Y) * turn.sin();
    let mut position = root + radial * (1.7 + 3.6 * u * u);
    position.y = (y + 0.86 + 1.64 * u).max(forest.ground(position.x, position.z) + 0.56);
    let aim = root + Vec3::Y * h * (0.072 + 0.41 * u);
    let dir = (aim - position).normalize();
    Ok(FlyCamera {
        position,
        yaw: dir.z.atan2(dir.x),
        pitch: dir.y.asin(),
        fov_y_radians: 48_f32.to_radians(),
        ..Default::default()
    })
}

// Arc around the silver birch at the edge of the clearing. Start
// below eye level, then pull away and look up towards its crown.
fn bark_camera(scene: &Scene, t: f32) -> anyhow::Result<FlyCamera> {
    let forest = scene.forest.unwrap();
    let [x, y, z, h] = forest
        .tree(-3, 3)
        .ok_or_else(|| anyhow::anyhow!("Missing birch"))?;
    let u = t * t * (3. - 2. * t);
    let turn = 0.88 * t - 0.56;
    let (s, c) = turn.sin_cos();
    let dir = Vec3::new(c * x - s * z, 0., s * x + c * z).normalize();
    let mut position = Vec3::new(x, y, z) - dir * (1.45 + 3.8 * u * u);
    position.y = forest.ground(position.x, position.z) + 0.62 + u * 1.12;
    let aim = Vec3::new(x, y + h * (0.035 + 0.17 * u + 0.46 * u * u), z);
    let dir = (aim - position).normalize();
    Ok(FlyCamera {
        position,
        yaw: dir.z.atan2(dir.x),
        pitch: dir.y.asin(),
        fov_y_radians: 52_f32.to_radians(),
        ..Default::default()
    })
}

// Look through the lower crown while crossing the outer tips. Keep the
// same branch in view as its side shoots turn against the sky.
fn twig_pose(scene: &Scene, t: f32) -> anyhow::Result<(Vec3, Vec3)> {
    let f = scene.forest.unwrap();
    let [x, y, z, h] = f
        .tree(-3, 3)
        .ok_or_else(|| anyhow::anyhow!("Missing birch"))?;
    let inward = Vec3::new(x, 0., z).normalize();
    let across = inward.cross(Vec3::Y);
    let root = Vec3::new(x, y, z);
    let eye = root - inward * 4.65 + across * (t * 5.6 - 2.8) + Vec3::Y * (1.9 + 0.9 * t);
    let aim = root - inward * 1.65 + across * (1.25 * t - 0.18) + Vec3::Y * h * (0.47 + 0.14 * t);
    Ok((eye, aim))
}

// Pass across a real fern colony under the sample's tree line. Keep the
// subject fixed for a direct check at the 8 m mesh boundary.
fn fern_root(scene: &Scene) -> Vec3 {
    let (x, z) = (-25.419544, -14.792994);
    Vec3::new(x, scene.forest.unwrap().ground(x, z), z)
}

// Hold the middle of the opposite slope while crossing the crest.
// The same trajectory drives the lighting checks and exported film.
fn skyline_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let a = t * t * (3. - 2. * t);
    (
        [8. + 42. * t, 34. - 10. * a, 18. - 45. * t],
        [-46. + 16. * t, 7. + 4. * a, -156. + 24. * t],
        26. + 11. * a,
    )
}

// Tilt above the valley and track the sunlit edges of the cloud deck.
fn cloud_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let a = t * t * (3. - 2. * t);
    let arc = (std::f32::consts::PI * a).sin();
    let eye = Vec3::new(73. - 38. * a, 43. + 5. * arc, 54. - 24. * t);
    let dir = Vec3::new(-1.28 + 1.53 * a, 0.045 + 0.34 * arc, -1.);
    (
        eye.to_array(),
        (eye + 100. * dir).to_array(),
        46. - 7. * arc,
    )
}

// The ridge behind the river emerges above the nearer crowns during the ascent.
// Track it across the planted tree cutoff from both sides.
fn belt_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let shift = t - 0.5;
    (
        [
            63.75 - 104. * shift,
            28.62 + 9. * shift,
            52.16 - 91. * shift,
        ],
        [-201., 38., -344.],
        10.5 + 4. * shift,
    )
}

// Hold the view on the edge of a clearing as the lens widens.
// Start on the high ridge with individual crowns against clear sky.
fn crest_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let a = t * t * (3. - 2. * t);
    (
        [-14. + 52. * t, 63. - 20. * a, -231. - 44. * t],
        [-141. + 110. * t, 96. - 72. * a, -820. + 128. * t],
        7. + 11. * a,
    )
}

fn range_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let a = t * t * (3. - 2. * t);
    (
        [-92. + 162. * t, 101. - 55. * a, -123. + 137. * t],
        [-205. + 28. * t, 47. - 13. * a, -760. + 78. * t],
        18. + 18. * a,
    )
}

fn bramble_root(scene: &Scene) -> Vec3 {
    let (x, z) = (-29.341272, -21.836555);
    Vec3::new(x, scene.forest.unwrap().ground(x, z), z)
}

fn bramble_pose(scene: &Scene, t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let plant = bramble_root(scene);
    let a = -0.58 + u * 1.53;
    let radius = 1.09 + u * 1.52;
    let mut eye = plant - Vec3::new(a.sin(), 0., a.cos()) * radius;
    eye.y = (plant.y + 1.04 + 1.26 * u).max(scene.forest.unwrap().ground(eye.x, eye.z) + 0.76);
    let aim = plant + Vec3::Y * (0.6 + u * 0.19) + Vec3::Z * u * 0.86;
    (eye.to_array(), aim.to_array(), 42. + u * 12.)
}

fn blossom_pose(scene: &Scene, t: f32) -> ([f32; 3], [f32; 3], f32) {
    // Open on the lower flowering cane, then lift into the existing arc.
    if t >= 0.36 {
        return bramble_pose(scene, (t - 0.36) / 0.64);
    }
    let u = t / 0.36;
    let s = u * u * (3. - 2. * u);
    let (eye, aim, fov) = bramble_pose(scene, 0.);
    let dir = (Vec3::from(aim) - Vec3::from(eye)).normalize();
    let right = dir.cross(Vec3::Y).normalize();
    let up = right.cross(dir);
    let target = Vec3::from(eye) + dir - (right * 0.31 + up * 0.38) * (1. - s);
    (eye, target.to_array(), 16. + (fov - 16.) * s)
}

fn fern_pose(scene: &Scene, t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let plant = fern_root(scene);
    let a = -1.24 + u * 1.63;
    let radius = 1.48 + 0.69 * u;
    let mut eye = plant - Vec3::new(a.sin(), 0., a.cos()) * radius;
    eye.y = (plant.y + 0.93 + 1.24 * u).max(scene.forest.unwrap().ground(eye.x, eye.z) + 0.58);
    let aim = plant + Vec3::Y * (0.62 + u * 0.19) + Vec3::Z * u * 0.62;
    (eye.to_array(), aim.to_array(), 44. + u * 12.)
}

// Follow the slope under the canopy, passing the Woodland camera and
// turning uphill. The walking controller samples the same ground heights.
fn understory_camera(scene: &Scene, t: f32) -> FlyCamera {
    let x = -31. - 0.9 + 8.6 * t;
    let z = -19. - 0.26 + 2.45 * t;
    let y = scene.forest.unwrap().ground(x, z);
    FlyCamera {
        position: Vec3::new(x, y + 1.58, z),
        yaw: 0.205 + 0.65 * t,
        pitch: -0.084 - 0.145 * (t * std::f32::consts::PI).sin(),
        fov_y_radians: 58_f32.to_radians(),
        ..Default::default()
    }
}

// Ease out from the reeds, across the shallows and up into the channel.
// The midpoint is the editor's Shallows view, just above the waterline.
fn bank_view(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = (t - 0.5) * 2.;
    let level = cairn_scene::forest::RIVER_LEVEL;
    (
        [
            54. + u * (1.55 + u * 0.93),
            level + 1.3 + u * (1.22 + 0.54 * u),
            7. - 4. * u,
        ],
        [53. - u * 0.62, level, -u * (11. + 5. * u)],
        55.,
    )
}

// Descend along the tree line towards the river, from above the canopy
// into the opening in the stand on the eastern bank.
fn growth_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let z = 75. - 49. * t;
    let x = cairn_scene::forest::river_center(z);
    let look = z - 47.;
    (
        [x + 1.25, 8. - 13.4 * u, z],
        [
            cairn_scene::forest::river_center(look),
            -3.1 - 4.1 * u,
            look,
        ],
        40. + 4. * u,
    )
}

// Follow the shallows below the trees, then climb out over the channel.
// Track one bank from a grassy reach down to the exposed shingle.
fn shingle_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let z = 43. - 25. * t;
    let look = z - 11. + 8.9 * u;
    let center = cairn_scene::forest::river_center;
    let level = cairn_scene::forest::RIVER_LEVEL;
    (
        [
            center(z) + 0.4 + 2.42 * u,
            level + 1.15 + 3.45 * (1. - u),
            z,
        ],
        [center(look) + 4.65, level + 0.12, look],
        50. - 3. * u,
    )
}

fn rush_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let z = 5.5 - t * 15.;
    let x = cairn_scene::forest::river_center;
    let look = z - 2.2 - 9. * u;
    let level = cairn_scene::forest::RIVER_LEVEL;
    (
        [x(z) - 4.21 + 1.9 * u, level + 0.69 + 1.54 * u, z],
        [x(look) - 5.49 + 2.6 * u, level + 0.15 + 0.12 * u, look],
        54. - 4. * u,
    )
}

// Fly just above the surface, then rise enough to see the two banks
// moving at different speeds relative to the centre of the channel.
fn current_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let z = 13. - 25. * t;
    let x = cairn_scene::forest::river_center(z);
    let look = z - 6. - 11. * u;
    (
        [x - 1.6 + 2.2 * t, -9.41 + 2.25 * u, z],
        [
            cairn_scene::forest::river_center(look) - 0.37,
            -10.65 - 2.8 * u,
            look,
        ],
        54. - 4. * u,
    )
}

// Track reflected tree crowns while rising from a grazing view of the bend.
fn mirror_pose(t: f32) -> ([f32; 3], [f32; 3], f32) {
    let u = t * t * (3. - 2. * t);
    let z = 80. - 23. * t;
    let look = z - 6. - 23. * u;
    let center = cairn_scene::forest::river_center;
    (
        [center(z) + 1.65 - 2.35 * u, -9.48 + 5.65 * u, z],
        [center(look) - 0.95 + 1.2 * u, -10.38 + 1.15 * u, look],
        53. - 6. * u,
    )
}

fn shower_camera(t: f32, mirror: bool) -> FlyCamera {
    let (eye, aim, fov) = if mirror { mirror_pose(t) } else { air_pose(t) };
    let position = Vec3::from(eye);
    let dir = (Vec3::from(aim) - position).normalize();
    FlyCamera {
        position,
        yaw: dir.z.atan2(dir.x),
        pitch: dir.y.asin(),
        fov_y_radians: fov.to_radians(),
        ..Default::default()
    }
}

fn river_camera(frame: usize) -> FlyCamera {
    let z = 96. - frame as f32 * 0.68;
    let center = cairn_scene::forest::river_center;
    let eye = Vec3::new(center(z), -4.8, z);
    let dir = (Vec3::new(center(z - 38.), -8., z - 38.) - eye).normalize();
    FlyCamera {
        position: eye,
        yaw: dir.z.atan2(dir.x),
        pitch: dir.y.asin(),
        ..Default::default()
    }
}

// Pull back from a low grazing angle on the right bank to a long lens
// looking across the full meadow. Keep the same low shrubs in sight.
fn swath_pose(scene: &Scene, t: f32) -> ([f32; 3], [f32; 3], f32) {
    let f = scene.forest.unwrap();
    let at = |x, z, y| [x, f.ground(x, z) + y, z];
    let u = t * t * (3. - 2. * t);

    let end = at(50., 34., 12.);
    let start = at(63., 16., 1.4);
    let eye = Vec3::from(start).lerp(Vec3::from(end), u).to_array();
    (
        eye,
        at(68. + 3. * u, 4. - 3. * u, 0.15 - 0.02 * u),
        13. - 4. * u,
    )
}

// A seeded shrub in the open on the right bank. Keep the same crown
// in the frame from the simplified spray tier down to individual leaves.
fn shrub_pose(scene: &Scene, t: f32) -> ([f32; 3], [f32; 3], f32) {
    let f = scene.forest.unwrap();
    let r = |s| cairn_scene::forest::noise(68, 0, f.seed ^ s);
    let x = 68. + 4. * r(650);
    let z = 4. * r(361);
    let h = 0.82 + 1.75 * r(542);
    let aim = Vec3::new(x, f.ground(x, z) + 0.54 * h, z);
    let u = t * t * (3. - 2. * t);
    let (a, b) = (u * 1.52 - 0.92).sin_cos();
    let distance = 15. - 12.35 * u;
    let eye = aim + Vec3::new(a, 0.12, b) * distance;
    (
        eye.to_array(),
        aim.to_array(),
        (1.3 / distance).atan().to_degrees() * 2.,
    )
}

// Track a clump from below the heads, then rise above the pasture.
fn panicle_pose(scene: &Scene, t: f32) -> ([f32; 3], [f32; 3], f32) {
    let forest = scene.forest.unwrap();
    let eye = |x, z, y| [x, forest.ground(x, z) + y, z];
    let u = t * t * (3. - 2. * t);
    let x = -6. + t * 3.1;
    let z = -10. + t * 3.8;
    (
        eye(x, z, 0.46 + u * u * 3.7),
        eye(x - 1.11 - u * 4.5, z - 0.88 - u * 3.7, 0.24),
        41. + u * 12.,
    )
}

// Place one warm emitter behind a real plant. Non-emitting lights occupy
// earlier slots so the same ray can exercise each GPU selection path.
fn leaf_source(
    scene: &mut Scene,
    camera: &FlyCamera,
    aim: Vec3,
    reach: f32,
    slot: usize,
    kind: LightKind,
    sweep: f32,
) {
    scene.sun_color = [0.072, 0.091, 0.13];
    scene.sky_color = [0.12, 0.19, 0.32];
    scene.ambient_color = [0.035, 0.047, 0.085];
    let start = scene.entities.len();
    for _ in 1..slot {
        scene.add_empty("Unlit slot", None);
        let e = scene.entities.last_mut().unwrap();
        e.position = camera.position + camera.forward() * 18.;
        e.light = Some(LightComponent {
            kind: LightKind::Point,
            color: [0.; 3],
            intensity: 1.,
            range: 0.1,
        });
    }
    scene.add_empty("Canopy lamp", None);
    let lamp = &mut scene.entities[start + slot - 1];
    let offset = camera.right() * sweep + camera.up() * (0.32 + 0.28 * sweep);
    lamp.position = aim + (camera.forward() + offset) * reach;
    let q = glam::Quat::from_rotation_arc(Vec3::NEG_Z, (aim - lamp.position).normalize());
    let (yaw, pitch, roll) = q.to_euler(glam::EulerRot::YXZ);
    lamp.rotation_deg = Vec3::new(pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees());
    lamp.light = Some(LightComponent {
        kind,
        color: [1., 0.68, 0.28],
        intensity: 5.4 * reach * reach,
        range: 3.2 * reach,
    });
}

// Preserve the camera indices before sorting the timing samples so we
// can distinguish a repeatable scene hotspot from an isolated stall.
fn motion_peaks(name: &str, times: &[f64]) {
    let mut peaks: Vec<_> = times.iter().enumerate().collect();
    peaks.sort_unstable_by(|a, b| b.1.total_cmp(a.1));
    let over = times.iter().filter(|&&ms| ms > 1000. / 60.).count();
    println!(
        "{name}: {over} over budget at 60 Hz, five slowest frames (index, ms) {:.2?}",
        &peaks[..5]
    );
}

// Follow one tree through the edge of the clearing. Keep the whole
// trunk and its lower scaffolds in frame while the viewing angle changes.
fn tree_view(scene: &Scene, cell: (i32, i32), t: f32) -> anyhow::Result<([f32; 3], [f32; 3], f32)> {
    let f = scene.forest.unwrap();
    let [x, y, z, h] = f
        .tree(cell.0, cell.1)
        .ok_or_else(|| anyhow::anyhow!("No tree at {cell:?}"))?;
    let u = t * t * (3. - 2. * t);
    let angle = -0.52 + 1.12 * u;
    let inward = Vec3::new(-x, 0., -z).normalize();
    let radial = inward * angle.cos() + inward.cross(Vec3::Y) * angle.sin();
    let root = Vec3::new(x, y, z);
    let aim = root + Vec3::Y * h * (0.47 - 0.155 * u);
    let mut eye = root + radial * h * (1.16 - 0.54 * u);
    eye.y = (y + h * (0.24 - 0.075 * u)).max(f.ground(eye.x, eye.z) + 1.55);
    Ok((eye.to_array(), aim.to_array(), 47. + 5. * u))
}

fn dusk_lamps(field: &mut Scene, camera: &FlyCamera, aspect: f32, indices: std::ops::Range<usize>) {
    let aperture = (0.5 * camera.fov_y_radians).tan();
    for i in indices {
        let x = i as f32 + 0.5;
        let z = 2.5 * (1. + 22. * (0.618034 * x).fract());
        let u = (x * 0.754878).fract() * 1.86 - 0.93;
        let v = (x * 0.56984).fract() * 1.62 - 0.85;
        field.add_empty("Dusk lamp", None);
        let e = field.entities.last_mut().unwrap();
        e.position = camera.position
            + z * (camera.forward() + aperture * (camera.right() * u * aspect + camera.up() * v));
        e.light = Some(LightComponent {
            kind: if i % 5 == 0 {
                LightKind::Spot
            } else {
                LightKind::Point
            },
            color: if i % 3 == 0 {
                [0.18, 0.45, 1.]
            } else {
                [1., 0.43, 0.12]
            },
            range: 1.6 + 2.8 * (x * 0.324718).fract(),
            intensity: 1.3 + 0.06 * z,
        });
    }
}

// Thirty seconds at 30 Hz. Direct scene renders with fixed simulation
// steps so readback and encoding time cannot alter the weather or motion.
fn reel_frame(source: &Scene, frame: usize, aspect: f32) -> (Scene, FlyCamera) {
    let mut scene = source.clone();
    let camera = |(eye, aim, fov): ([f32; 3], [f32; 3], f32)| {
        let position = Vec3::from(eye);
        let dir = (Vec3::from(aim) - position).normalize();
        FlyCamera {
            position,
            yaw: dir.z.atan2(dir.x),
            pitch: dir.y.asin(),
            fov_y_radians: fov.to_radians(),
            ..Default::default()
        }
    };
    let time = |first: usize, frames: usize| (frame - first) as f32 / (frames - 1) as f32;
    let view = match frame {
        0..150 => {
            let t = time(0, 150);
            camera((
                [8. + t * 28., 52. - t * 9., 9. - t * 20.],
                [-41. + t * 18., 23. - t * 6., -160. - t * 16.],
                39.,
            ))
        }
        150..270 => camera(panicle_pose(&scene, 0.12 + 0.69 * time(150, 120))),
        270..390 => understory_camera(&scene, 0.01 + 0.73 * time(270, 120)),
        390..510 => camera(shrub_pose(&scene, 0.45 + 0.55 * time(390, 120))),
        510..600 => camera(bank_view(0.06 + 0.46 * time(510, 90))),
        600..780 => {
            sun_shower(&mut scene);
            camera(air_pose(0.015 + 0.93 * time(600, 180)))
        }
        _ => {
            let phase = time(780, 120) * std::f32::consts::TAU;
            let base = river_camera(9);
            let mut view = base.clone();
            view.position +=
                0.7 * phase.sin() * base.right() + 0.9 * (1. - phase.cos()) * base.forward();
            view.yaw += 0.09 * phase.sin();
            scene.sun_color = [0.19, 0.22, 0.31];
            scene.sky_color = [0.15, 0.23, 0.41];
            scene.ambient_color = [0.038, 0.052, 0.084];
            let start = scene.entities.len();
            dusk_lamps(&mut scene, &base, aspect, 0..2049);
            for (i, e) in scene.entities[start..].iter_mut().enumerate().skip(4) {
                let angle = phase + 0.81 * i as f32;
                let (s, c) = angle.sin_cos();
                e.position += 1.4 * s * base.right() + 0.71 * c * base.up();
                e.rotation_deg.y = angle.to_degrees();
                e.light.as_mut().unwrap().range *= 1. + 0.19 * s;
            }
            view
        }
    };
    (scene, view)
}

fn save_frame(dir: &Path, frame: usize, rgba: &[u8], w: u32, h: u32) -> anyhow::Result<()> {
    use image::{
        ImageEncoder,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };
    let file = std::fs::File::create(dir.join(format!("frame-{frame:04}.png")))?;
    PngEncoder::new_with_quality(
        std::io::BufWriter::new(file),
        CompressionType::Fast,
        FilterType::Sub,
    )
    .write_image(rgba, w, h, image::ExtendedColorType::Rgba8)?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let dir = Path::new("examples/alder-vale");
    let mut source = Scene::load(&dir.join("valley.cairn"))?;
    if std::env::args().any(|a| a == "--no-hills") {
        source.forest.as_mut().unwrap().horizon = false;
    }
    if std::env::args().any(|a| a == "--no-mist") {
        source.forest.as_mut().unwrap().mist = 0.;
    }
    let mist_check = std::env::args().any(|a| a == "--mist-check");
    let out = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with("--"))
        .unwrap_or_else(|| "target/alder-vale".to_owned());
    let out = Path::new(&out);
    std::fs::create_dir_all(out)?;
    let (w, h) = if std::env::args().any(|a| a == "--1080p") {
        (1920, 1080)
    } else {
        (1280, 720)
    };
    let gpu = GpuContext::new_headless(w, h)?;
    let mut r = SceneRenderer::new_headless(&gpu.device);
    let wakes = !std::env::args().any(|a| a == "--no-wakes");
    r.set_river_wakes(wakes);
    let current = !std::env::args().any(|a| a == "--no-current");
    r.set_river_current(current);
    let parallax = !std::env::args().any(|a| a == "--no-parallax");
    r.set_river_parallax(parallax);
    let particles = !std::env::args().any(|a| a == "--no-drops");
    r.set_rain_particles(particles);
    let bounce = !std::env::args().any(|a| a == "--no-bounce");
    let bounce_only = std::env::args().any(|a| a == "--bounce-only");
    let bounce_check = bounce_only || std::env::args().any(|a| a == "--bounce-check");
    r.set_forest_bounce(bounce);
    let leaves = !std::env::args().any(|a| a == "--no-leaf-shadows");
    let dapple_only = std::env::args().any(|a| a == "--dapple-only");
    let dapple_check = dapple_only || std::env::args().any(|a| a == "--dapple-check");
    r.set_forest_leaf_shadows(leaves);
    r.set_forest_performance(!std::env::args().any(|a| a == "--forest-quality"));
    r.configure_adapter(&gpu.adapter);
    r.set_project_root(dir);
    r.set_show_grid(false);
    let reflection = !std::env::args().any(|a| a == "--no-planar");
    r.set_water_planar_reflection(reflection);
    r.set_screen_reflections(cairn_render::ssr::SsrSettings {
        enabled: false,
        ..Default::default()
    });
    r.set_contact_occlusion(false);
    let target = OffscreenTarget::new(&gpu.device, w, h, wgpu::TextureFormat::Rgba8UnormSrgb);
    println!(
        "Adapter {:?}, {w}x{h}, offscreen, planar {reflection}, bounce {bounce}, SSR/contact off",
        gpu.adapter.get_info().name
    );
    let profiling = std::env::args().any(|a| a == "--profile");
    if std::env::args().any(|a| a == "--playback") {
        return playback::measure(&gpu, &mut r, &target, &source, out);
    }
    let profile = |r: &mut SceneRenderer| {
        if profiling && let Some(data) = r.render_pass_timing() {
            let passes = data
                .timings
                .passes
                .into_iter()
                .map(|p| format!("{} {:.2}", p.name, p.ema_ms))
                .collect::<Vec<_>>()
                .join(", ");
            println!("  {:?} pass EMA (ms) {passes}", data.source);
        }
    };
    let submit_mode = |r: &mut SceneRenderer,
                       scene: &Scene,
                       camera: &FlyCamera,
                       pose: f64,
                       weather: f64,
                       mode: ShadingMode| {
        r.set_pose_time(Some(pose));
        r.set_water_time(Some(weather));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        r.render_to_view_with_mode(
            &gpu.device,
            &gpu.queue,
            &mut enc,
            &target.view,
            &target.depth.view,
            w,
            h,
            camera,
            scene,
            mode,
        );
        gpu.queue.submit(Some(enc.finish()));
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    };
    let submit_at =
        |r: &mut SceneRenderer, scene: &Scene, camera: &FlyCamera, pose: f64, weather: f64| {
            submit_mode(r, scene, camera, pose, weather, ShadingMode::Shaded)
        };
    let submit = |r: &mut SceneRenderer, scene: &Scene, camera: &FlyCamera, t: f64| {
        submit_at(r, scene, camera, t, t)
    };
    if std::env::args().any(|a| a == "--showreel") {
        let frames = out.join("frames");
        std::fs::create_dir(&frames)?;
        for frame in 0..900 {
            let (scene, view) = reel_frame(&source, frame, w as f32 / h as f32);
            submit(&mut r, &scene, &view, frame as f64 / 30.);
            let rgba = target.readback_bytes(&gpu.device, &gpu.queue);
            save_frame(&frames, frame, &rgba, w, h)?;
            if (frame + 1) % 90 == 0 {
                println!("Showreel {}/900", frame + 1);
                profile(&mut r);
            }
        }
        return Ok(());
    }
    let leaf_lamps_only = std::env::args().any(|a| a == "--leaf-lamps-only");
    if leaf_lamps_only || std::env::args().any(|a| a == "--leaf-lamps-check") {
        let (eye, twig) = twig_pose(&source, 0.5)?;
        for (name, (eye, aim, fov), reach, kind) in [
            (
                "fern-light",
                fern_pose(&source, 0.28),
                0.81,
                LightKind::Point,
            ),
            (
                "blade-light",
                bramble_pose(&source, 0.05),
                0.72,
                LightKind::Spot,
            ),
            (
                "twig-light",
                (eye.to_array(), twig.to_array(), 46.),
                1.83,
                LightKind::Point,
            ),
            (
                "meadow-light",
                panicle_pose(&source, 0.05),
                1.1,
                LightKind::Spot,
            ),
        ] {
            let position = Vec3::from(eye);
            let aim = Vec3::from(aim);
            let dir = (aim - position).normalize();
            let camera = FlyCamera {
                position,
                yaw: dir.z.atan2(dir.x),
                pitch: dir.y.asin(),
                fov_y_radians: fov.to_radians(),
                ..Default::default()
            };
            let mut reference = None;
            for slot in [1, 5, 129, 1029, 1] {
                let mut field = source.clone();
                leaf_source(&mut field, &camera, aim, reach, slot, kind, -0.22);
                let mut capture = |enabled| {
                    r.set_forest_lamp_transmission(enabled);
                    submit(&mut r, &field, &camera, 2.75);
                    target.readback_bytes(&gpu.device, &gpu.queue)
                };
                let blocked = capture(false);
                let lit = capture(true);
                let count = changed(&blocked, &lit, 2);
                let response = centre_rgb_change(&blocked, &lit, w, h);
                let drift = reference
                    .as_ref()
                    .map_or(0, |first: &Vec<u8>| changed(first, &lit, 2));
                println!(
                    "{name} emitter {slot}, {count} transmitted pixels, centre {response:.3}/255, drift {drift}"
                );
                if reference.is_none() {
                    for (suffix, pixels) in [("", &lit), ("-opaque", &blocked)] {
                        image::save_buffer(
                            out.join(format!("{name}{suffix}.png")),
                            pixels,
                            w,
                            h,
                            image::ColorType::Rgba8,
                        )?;
                    }
                    reference = Some(lit);
                }
                anyhow::ensure!(
                    count > (w * h / 2000) as usize,
                    "No lamp transmission on {name}"
                );
                anyhow::ensure!(
                    drift <= (w * h / 100_000) as usize,
                    "Unstable slot transition on {name}"
                );
            }
        }
        if leaf_lamps_only {
            return Ok(());
        }
    }
    let lamps_only = std::env::args().any(|a| a == "--lamps-only");
    let lamp_orbit = std::env::args().any(|a| a == "--lamp-orbit");
    if lamps_only || std::env::args().any(|a| a == "--lamps-check") {
        // Scatter finite emitters through the frustum, including lights
        // projected onto the same leaves from different depths. The first
        // four slots use the ordinary forward path. No light is black.
        for (name, camera) in [
            ("path", walk_camera(&source, 0.73, 1.58, 0.23)),
            ("branch", bark_camera(&source, 44. / 119.)?),
            ("bend", river_camera(9)),
        ] {
            let mut field = source.clone();
            field.sun_color = [0.19, 0.22, 0.31];
            field.sky_color = [0.15, 0.23, 0.41];
            field.ambient_color = [0.038, 0.052, 0.084];
            let base = field.entities.len();
            let add_lamps = |field: &mut Scene, indices: std::ops::Range<usize>| {
                dusk_lamps(field, &camera, w as f32 / h as f32, indices);
            };
            let mut first = None;
            let mut high = 0;
            for count in [4, 33, 129, 257, 4] {
                field.entities.truncate(base);
                add_lamps(&mut field, 0..count);
                let time = 2.75;
                for _ in 0..8 {
                    submit(&mut r, &field, &camera, time);
                }
                let capacity = r.dynamic_light_capacity();
                high = high.max(count);
                anyhow::ensure!(capacity >= high, "Lights dropped from {name}");
                let mut times = [0_f64; 32];
                for sample in &mut times {
                    let start = Instant::now();
                    submit(&mut r, &field, &camera, time);
                    *sample = start.elapsed().as_secs_f64() * 1000.;
                }
                times.sort_by(f64::total_cmp);
                let mean = times.iter().sum::<f64>() / times.len() as f64;
                let image = target.readback_bytes(&gpu.device, &gpu.queue);
                let control = first.get_or_insert_with(|| image.clone());
                let affected = changed(&image, control, 2);
                println!(
                    "lamps-{name}-{count} {mean:.2} ms/frame, p95 {:.2} ms, capacity {capacity}, {affected} affected pixels",
                    times[30]
                );
                profile(&mut r);
                if let Some((before, after)) = r.dynamic_light_cell_counts() {
                    println!("lamps-cells {name} {count}, {before} candidates, {after} retained");
                }
                if count == 4 && high > 4 {
                    anyhow::ensure!(affected == 0, "Stale light on {name}");
                } else {
                    if count == 257 {
                        anyhow::ensure!(affected > 1000, "No extra illumination on {name}");
                    }
                    image::save_buffer(
                        out.join(format!("lamps-{name}-{count}.png")),
                        &image,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    )?;
                    if count == 257
                        && (lamp_orbit || std::env::args().any(|a| a == "--lamp-motion"))
                    {
                        // Move every extra light across tile and depth boundaries.
                        // Leave the four primary slots, camera and wind fixed.
                        let mut moving = field.clone();
                        let mut sweep = Vec::new();
                        for frame in 0..90 {
                            let t = frame as f32 * std::f32::consts::TAU / 90.;
                            for (i, e) in moving.entities.iter_mut().enumerate().skip(base + 4) {
                                let phase = (i - base) as f32 * 0.71;
                                let (s, c) = (t + phase).sin_cos();
                                e.position = field.entities[i].position
                                    + camera.right() * (3.4 * s)
                                    + camera.forward() * (2.1 * c)
                                    + camera.up() * (1.3 * (2. * t + phase).sin());
                            }
                            let start = Instant::now();
                            submit(&mut r, &moving, &camera, time);
                            sweep.push(start.elapsed().as_secs_f64() * 1000.);
                            if matches!(frame, 0 | 30 | 60) {
                                let moved = target.readback_bytes(&gpu.device, &gpu.queue);
                                anyhow::ensure!(changed(&moved, &image, 2) > 1000, "Frozen lamps");
                                image::save_buffer(
                                    out.join(format!("moving-{name}-{frame}.png")),
                                    &moved,
                                    w,
                                    h,
                                    image::ColorType::Rgba8,
                                )?;
                            }
                        }
                        sweep.sort_by(f64::total_cmp);
                        println!(
                            "lamps-moving-{name} 90 frames, avg {:.2} ms, p95 {:.2} ms, max {:.2} ms",
                            sweep.iter().sum::<f64>() / 90.,
                            sweep[85],
                            sweep[89]
                        );

                        // Keep masks fixed while the emitter power changes.
                        submit(&mut r, &field, &camera, time);
                        let mut black = field.clone();
                        for entity in &mut black.entities[base + 4..] {
                            entity.light.as_mut().unwrap().color = [0.; 3];
                        }
                        submit(&mut r, &black, &camera, time);
                        let dark = target.readback_bytes(&gpu.device, &gpu.queue);
                        anyhow::ensure!(
                            changed(control, &dark, 1) == 0,
                            "Stale powers in light lists"
                        );

                        if name == "bend" {
                            // Cross page 32 and separately force dense fallback.
                            let mut large = field.clone();
                            add_lamps(&mut large, count..1029);
                            // Put the very last light in reach of visible
                            // leaves to prove the 33rd page contributes.
                            let last = large.entities.last_mut().unwrap();
                            last.position = camera.position + camera.forward();
                            let source = last.light.as_mut().unwrap();
                            source.range = 15.;
                            source.intensity = 12.;
                            let mut guard = large.clone();
                            for e in &mut guard.entities[base + count..] {
                                e.position = camera.position;
                                let light = e.light.as_mut().unwrap();
                                light.color = [0.; 3];
                                light.kind = LightKind::Point;
                                light.range = 120.;
                            }
                            submit(&mut r, &guard, &camera, time);
                            let full = target.readback_bytes(&gpu.device, &gpu.queue);
                            let allocated = r.dynamic_light_capacity();
                            let drift = changed(&full, &image, 1);
                            println!(
                                "lamps-page-control 1029 emitters, capacity {allocated}, {drift} pixels over one level"
                            );
                            anyhow::ensure!(
                                allocated >= 1029
                                    && drift == 0
                                    && r.dynamic_light_cell_counts().is_none(),
                                "Lost light in direct page path"
                            );

                            let mut all = [0.; 32];
                            for _ in 0..8 {
                                submit(&mut r, &large, &camera, time);
                            }
                            for sample in &mut all {
                                let start = Instant::now();
                                submit(&mut r, &large, &camera, time);
                                *sample = start.elapsed().as_secs_f64() * 1000.;
                            }
                            all.sort_by(f64::total_cmp);
                            if let Some((before, after)) = r.dynamic_light_cell_counts() {
                                println!(
                                    "lamps-cells {name} 1029, {before} candidates, {after} retained"
                                );
                            }
                            let full = target.readback_bytes(&gpu.device, &gpu.queue);
                            image::save_buffer(
                                out.join("stress-1029.png"),
                                &full,
                                w,
                                h,
                                image::ColorType::Rgba8,
                            )?;
                            large.entities.pop();
                            submit(&mut r, &large, &camera, time);
                            let prior = target.readback_bytes(&gpu.device, &gpu.queue);
                            let last_changed = changed(&prior, &full, 2);
                            println!(
                                "lamps-stress 1029 active, avg {:.2} ms, p95 {:.2} ms, last lamp {last_changed} pixels",
                                all.iter().sum::<f64>() / 32.,
                                all[30]
                            );
                            anyhow::ensure!(
                                last_changed > 1000,
                                "Missing contribution from page 33"
                            );
                            if lamp_orbit {
                                add_lamps(&mut large, 1028..2049);
                                let mut moving = large.clone();
                                let mut orbit = [0.; 90];
                                let mut listed = 0;
                                let mut peak = 0;
                                for (frame, elapsed) in orbit.iter_mut().enumerate() {
                                    let phase = frame as f32 * std::f32::consts::TAU / 90.;
                                    let mut cam = camera.clone();
                                    cam.position += 0.9 * phase.sin() * camera.right()
                                        + 1.1 * (1. - phase.cos()) * camera.forward();
                                    cam.yaw += 0.15 * phase.sin();
                                    cam.pitch += 0.04 * (phase * 2.).sin();
                                    for (i, e) in
                                        moving.entities.iter_mut().enumerate().skip(base + 4)
                                    {
                                        let initial = &large.entities[i];
                                        let angle = phase + 0.81 * (i - base) as f32;
                                        let (s, c) = angle.sin_cos();
                                        e.position = initial.position
                                            + 1.4 * s * camera.right()
                                            + 0.71 * c * camera.up();
                                        e.rotation_deg.y = angle.to_degrees();
                                        e.light.as_mut().unwrap().range =
                                            initial.light.as_ref().unwrap().range * (1. + 0.19 * s);
                                    }
                                    let t = time + frame as f64 / 60.;
                                    let start = Instant::now();
                                    submit(&mut r, &moving, &cam, t);
                                    *elapsed = start.elapsed().as_secs_f64() * 1000.;
                                    if let Some((_, kept)) = r.dynamic_light_cell_counts() {
                                        listed += 1;
                                        peak = peak.max(kept);
                                    }
                                    if matches!(frame, 0 | 15 | 30 | 45 | 60 | 75 | 89) {
                                        let result = target.readback_bytes(&gpu.device, &gpu.queue);
                                        r.set_dynamic_light_lists(false);
                                        submit(&mut r, &moving, &cam, t);
                                        let direct = target.readback_bytes(&gpu.device, &gpu.queue);
                                        anyhow::ensure!(
                                            r.dynamic_light_cell_counts().is_none(),
                                            "Expected direct masks"
                                        );
                                        let drift = changed(&direct, &result, 1);
                                        println!(
                                            "lamps-orbit frame {frame}, {drift} pixels over one level"
                                        );
                                        anyhow::ensure!(
                                            drift == 0,
                                            "Lost a moving emitter at {frame}"
                                        );
                                        r.set_dynamic_light_lists(true);
                                        image::save_buffer(
                                            out.join(format!("orbit-{frame}.png")),
                                            &result,
                                            w,
                                            h,
                                            image::ColorType::Rgba8,
                                        )?;
                                    }
                                }
                                orbit.sort_by(f64::total_cmp);
                                println!(
                                    "lamps-orbit 2049 animated sources, {listed}/90 listed, peak {peak} references, avg {:.2} ms, p95 {:.2} ms, max {:.2} ms",
                                    orbit.iter().sum::<f64>() / 90.,
                                    orbit[85],
                                    orbit[89]
                                );
                            }
                        }
                        submit(&mut r, &field, &camera, time);
                        let reset = target.readback_bytes(&gpu.device, &gpu.queue);
                        anyhow::ensure!(changed(&reset, &image, 1) == 0, "Stale light after sweep");
                    }
                }
            }
        }
        if lamps_only {
            return Ok(());
        }
    }
    // Hold the exact path pose, weather and light clock fixed. Repeating
    // individual frames lets the GPU pass timers settle at a single viewpoint.
    let bend_only = std::env::args().any(|a| a == "--bend-only");
    let hotspots = std::env::args().any(|a| a == "--hotspots-only");
    if hotspots || bend_only || std::env::args().any(|a| a == "--bend-check") {
        let mut scene = source.clone();
        scene.forest.as_mut().unwrap().rain = 0.56;
        let mut poses = Vec::new();
        let mut shower = source.clone();
        if hotspots {
            sun_shower(&mut shower);
            for frame in [0, 37, 70, 111, 149] {
                poses.push((
                    format!("mirror-{frame}"),
                    &shower,
                    shower_camera(frame as f32 / 149., true),
                    8. * frame as f64 / 150.,
                ));
            }
            for frame in [0, 44, 54, 60, 111] {
                let camera = bark_camera(&source, frame as f32 / 119.)?;
                poses.push((
                    format!("bark-{frame}"),
                    &source,
                    camera,
                    (frame + 8) as f64 / 30.,
                ));
            }
            for frame in [36, 116] {
                let camera = walk_camera(&source, frame as f32 / 119., 1.58, 0.23);
                poses.push((
                    format!("walk-{frame}"),
                    &source,
                    camera,
                    (frame + 8) as f64 / 30.,
                ));
            }
        }
        for frame in [0, 6, 9, 15, 74] {
            poses.push((
                format!("bend-{frame}"),
                &scene,
                river_camera(frame),
                frame as f64 / 60.,
            ));
        }
        for (name, scene, camera, time) in poses {
            for _ in 0..20 {
                submit(&mut r, scene, &camera, time);
            }
            let mut times = [0.0f64; 32];
            for sample in &mut times {
                let start = Instant::now();
                submit(&mut r, scene, &camera, time);
                *sample = start.elapsed().as_secs_f64() * 1000.;
            }
            times.sort_by(f64::total_cmp);
            let ms = times.iter().sum::<f64>() / times.len() as f64;
            println!(
                "{name} {ms:.2} ms/frame, p95 {:.2} ms, {:?}",
                times[30],
                r.forest_stats().unwrap()
            );
            profile(&mut r);
            let pixels = target.readback_bytes(&gpu.device, &gpu.queue);
            image::save_buffer(
                out.join(format!("{name}.png")),
                &pixels,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
        }
        if hotspots || bend_only {
            return Ok(());
        }
    }
    let mut views = vec![
        ("ridge", [8., 23., 9.], [-41., -1., -116.], 43.0f32),
        ("river", [56., -5.8, 24.], [43., -8., -27.], 47.),
        ("grove", [-13.5, 0., -13.], [-4., -6., -34.], 63.),
        ("sunshower", [55., -3.2, 67.], [59., -10., 21.], 48.),
        ("meadow", [65., -5.1, 21.], [50., -8., -35.], 48.),
        ("bank", [55., -8.5, 6.], [48., -9., -21.], 57.),
        ("woodland", [-31., 0., -19.], [-10., 0., -13.], 58.),
    ];
    if std::env::args().any(|a| a == "--hills-check") {
        views.extend([
            ("valley", [8., 52., 9.], [-41., 23., -160.], 39.),
            ("west", [114., 41., -46.], [-131., 22., -62.], 45.),
            ("bends", [38., 32., 83.], [50., -1., -96.], 39.),
            ("hills-rain", [8., 52., 9.], [-41., 23., -160.], 39.),
        ]);
    }
    if std::env::args().any(|a| a == "--floor-check") {
        let forest = source.forest.unwrap();
        let [x, _, z, _] = (-6..=0)
            .flat_map(|iz| (-8..0).filter_map(move |ix| forest.tree(ix, iz)))
            .min_by(|a, b| {
                let d = |p: &[f32; 4]| (p[0] + 15.).hypot(p[2] + 12.);
                d(a).total_cmp(&d(b))
            })
            .ok_or_else(|| anyhow::anyhow!("No trees west of the clearing"))?;
        let ground = |x, z, offset| [x, forest.ground(x, z) + offset, z];
        let eye = ground(x + 1.2, z + 1.55, 1.08);
        let base = ground(x, z, 0.14);
        views.extend([
            (
                "grass",
                ground(-6., -10., 0.79),
                ground(-7.3, -11.2, 0.29),
                58.,
            ),
            ("litter", eye, base, 54.),
            ("litter-rain", eye, base, 54.),
            (
                "floor",
                ground(-31., -19., 1.26),
                ground(-28., -18., 0.19),
                60.,
            ),
        ]);
    }
    let leaves_only = std::env::args().any(|a| a == "--leaves-only");
    if leaves_only || std::env::args().any(|a| a == "--leaves-check") {
        if leaves_only {
            views.retain(|v| matches!(v.0, "sunshower" | "grove" | "river"));
        }
        let forest = source.forest.unwrap();
        for (name, i, j, distance) in [
            ("poplar", -4, 0, 17.),
            ("canopy", 4, 0, 24.),
            ("fringe", -3, 3, 35.),
        ] {
            let [x, y, z, h] = forest
                .tree(i, j)
                .ok_or_else(|| anyhow::anyhow!("No tree at ({i},{j})"))?;
            let axis = Vec3::new(x, 0., z).normalize();
            let aim = Vec3::new(x, y + h * 0.74, z);
            let mut eye = aim - axis * distance - Vec3::Y * (0.17 * distance);
            eye.y = eye.y.max(forest.ground(eye.x, eye.z) + 2.2);
            views.push((name, eye.to_array(), aim.to_array(), 28.));
        }
    }
    let tree_only = std::env::args().any(|a| a == "--tree-only");
    if tree_only || std::env::args().any(|a| a == "--tree-check") {
        if tree_only {
            views.clear();
        }
        for (name, cell, t) in [
            ("broad-edge", (4, 0), 0.),
            ("broad-limbs", (4, 0), 0.84),
            ("silver-edge", (-3, 3), 0.12),
            ("silver-limbs", (-3, 3), 0.91),
            ("aspen-edge", (-4, 0), 0.12),
            ("aspen-limbs", (-4, 0), 0.92),
        ] {
            let (eye, aim, fov) = tree_view(&source, cell, t)?;
            views.push((name, eye, aim, fov));
        }
    }
    if std::env::args().any(|a| a == "--crown-check") {
        let forest = source.forest.unwrap();
        // The three stands at the edges of the clearing. Preserve both
        // the scene lighting and the surrounding trees in these close-ups.
        for (name, i, j, height, radius) in [
            ("aspen", -4, 0, 0.26, 0.32),
            ("silver", -3, 3, 0.48, 0.41),
            ("crown", 4, 0, 0.66, 0.49),
        ] {
            let [x, y, z, h] = forest
                .tree(i, j)
                .ok_or_else(|| anyhow::anyhow!("No {name} tree at ({i},{j})"))?;
            let axis = Vec3::new(x, 0., z).normalize();
            let aim = Vec3::new(x, y + h * height, z);
            let eye = aim - axis * (radius * h) - Vec3::Y * 0.65;
            views.push((name, eye.to_array(), aim.to_array(), 50.));
        }
    }
    if std::env::args().any(|a| a == "--water-check") {
        // The glint crossing the shaded bank halfway through --sequence.
        let z = 69. - 46. * (120. / 239.);
        let center = cairn_scene::forest::river_center;
        views.extend([
            (
                "glint",
                [center(z), -3.1 - 1.6 * (120. / 239.), z],
                [center(z - 40.), -9., z - 40.],
                48.,
            ),
            (
                "channel",
                [center(90.), -7.5, 90.],
                [center(62.), -10., 62.],
                49.,
            ),
        ]);
        for (name, t) in [("reeds", 0.), ("shallows", 0.5), ("outflow", 1.)] {
            let (eye, aim, fov) = bank_view(t);
            views.push((name, eye, aim, fov));
        }
    }
    let wake_only = std::env::args().any(|a| a == "--wake-only");
    if wake_only || std::env::args().any(|a| a == "--wake-check") {
        if wake_only {
            views.clear();
        }
        views.extend([
            ("eddy", [54.1, -8.76, 2.7], [51.98, -10., 1.02], 44.),
            ("riffle", [53.5, -8.95, 6.1], [52.68, -10., 4.18], 47.),
            ("crossing", [55., -4.9, 1.], [54., -10., 0.], 62.),
        ]);
    }
    let rain_only = std::env::args().any(|a| a == "--rain-only");
    let rain_check = rain_only || std::env::args().any(|a| a == "--rain-check");
    if rain_check {
        if rain_only {
            views.retain(|v| matches!(v.0, "sunshower" | "river"));
        }
        let forest = source.forest.unwrap();
        let shelter = forest.ground(-31., -19.) + 1.58;
        let x = cairn_scene::forest::river_center(61.);
        views.extend([
            ("drops", [x, -9.41, 61.], [x - 0.64, -10., 59.5], 46.),
            ("downpour", [x, -8.6, 61.], [x - 2., -8.92, 44.], 52.),
            ("showers", [55., 0.5, 68.], [61., -10., 23.], 47.),
            (
                "shelter",
                [-31., shelter, -19.],
                [-10., shelter - 1.8, -13.],
                58.,
            ),
        ]);
    }
    let shrub_only = std::env::args().any(|a| a == "--shrub-only");
    let shrub_check = shrub_only || std::env::args().any(|a| a == "--shrub-check");
    if shrub_check {
        if shrub_only {
            views.clear();
        }
        for (name, t) in [("hazel", 0.), ("hazel-turn", 0.5), ("hazel-tip", 1.)] {
            let (eye, aim, fov) = shrub_pose(&source, t);
            views.push((name, eye, aim, fov));
        }
    }
    let grass_only = std::env::args().any(|a| a == "--grass-only");
    if grass_only || std::env::args().any(|a| a == "--grass-check") {
        if grass_only {
            views.retain(|v| matches!(v.0, "meadow" | "bank"));
        }
        let forest = source.forest.unwrap();
        let eye = |x, z, h| [x, forest.ground(x, z) + h, z];
        views.extend([
            ("sward", eye(-6., -10., 0.79), eye(-7.3, -11.2, 0.29), 58.),
            ("tufts", eye(-3., -7., 1.58), eye(-6.5, -9., 0.24), 51.),
            ("pasture", eye(-3., -7., 5.3), eye(-10., -11., 0.), 53.),
            ("stems", eye(64., 13., 1.15), eye(68., -2., 0.26), 37.),
            ("terrace", eye(55., 24., 7.3), eye(68., 1., 0.11), 39.),
            // Narrow, elevated view of the clearing. No grass patch is
            // close enough to draw geometry at this distance.
            ("high-grass", eye(-2., 0., 64.), eye(-3., -6., 0.), 12.),
        ]);
        for (name, t) in [("crosslight", 0.), ("far-slope", 1.)] {
            let (eye, aim, fov) = swath_pose(&source, t);
            views.push((name, eye, aim, fov));
        }
        for (name, t) in [("panicles", 0.), ("haying", 0.5), ("rise", 1.)] {
            let (eye, aim, fov) = panicle_pose(&source, t);
            views.push((name, eye, aim, fov));
        }
    }
    let understory_only = std::env::args().any(|a| a == "--understory-only");
    if understory_only || std::env::args().any(|a| a == "--understory-check") {
        if understory_only {
            views.retain(|v| matches!(v.0, "woodland" | "grove"));
        }
        let forest = source.forest.unwrap();
        let eye = |x, z, h| [x, forest.ground(x, z) + h, z];
        views.extend([
            ("thicket", eye(-18., -13., 1.48), eye(-22., -16., 0.86), 58.),
            ("canes", eye(-31., -19., 1.15), eye(-33., -22., 0.53), 55.),
            ("edge", eye(-8., -9., 1.58), eye(-19., -12., 1.19), 50.),
        ]);
    }
    let bark_only = std::env::args().any(|a| a == "--bark-only");
    if bark_only || std::env::args().any(|a| a == "--bark-check") {
        if bark_only {
            views.clear();
        }
        let forest = source.forest.unwrap();
        for (name, i, j, height, distance, lift) in [
            ("bole", 4, 0, 0.095, 1.65, 0.24),
            ("fork", 4, 0, 0.36, 4.1, -1.35),
            ("birch", -3, 3, 0.11, 1.65, 0.20),
            ("poplar-bark", -4, 0, 0.10, 1.65, 0.22),
            ("roots", 4, 0, 0.025, 1.8, 0.73),
        ] {
            let [x, y, z, h] = forest
                .tree(i, j)
                .ok_or_else(|| anyhow::anyhow!("No tree at ({i},{j})"))?;
            let axis = Vec3::new(x, 0., z).normalize();
            let aim = Vec3::new(x, y + height * h, z);
            let mut eye = aim - axis * distance + Vec3::Y * lift;
            eye.y = eye.y.max(forest.ground(eye.x, eye.z) + 0.4);
            views.push((name, eye.to_array(), aim.to_array(), 46.));
        }
    }
    let twigs_only = std::env::args().any(|a| a == "--twigs-only");
    if twigs_only || std::env::args().any(|a| a == "--twigs-check") {
        if twigs_only {
            views.clear();
        }
        for (name, t) in [("underleaf", 0.), ("twigs", 0.5), ("sideleaf", 1.)] {
            let (eye, aim) = twig_pose(&source, t)?;
            views.push((name, eye.to_array(), aim.to_array(), 38.));
        }
    }
    let bounce_view = |name: &str| matches!(name, "woodland" | "river" | "sunshower" | "grove");
    if bounce_only {
        views.retain(|v| bounce_view(v.0));
    }
    let dapple_view = |name: &str| {
        matches!(
            name,
            "grove" | "woodland" | "dapple" | "saplings" | "sunflecks"
        )
    };
    if dapple_check {
        if dapple_only {
            views.retain(|v| dapple_view(v.0));
        }
        let forest = source.forest.unwrap();
        let eye = |x, z, h| [x, forest.ground(x, z) + h, z];
        views.extend([
            ("dapple", eye(-31., -19., 2.15), eye(-34., -20., 0.22), 54.),
            (
                "saplings",
                eye(-18., -13., 1.62),
                eye(-16., -16., 0.67),
                49.,
            ),
            ("sunflecks", eye(-12., 12., 1.76), eye(-15., 10., 0.14), 47.),
        ]);
    }
    let transmission_only = std::env::args().any(|a| a == "--transmission-only");
    let transmission_check =
        transmission_only || std::env::args().any(|a| a == "--transmission-check");
    let rim = |name: &str| matches!(name, "gold-leaf" | "crownlight" | "rim");
    let transmission_view = |name: &str| {
        rim(name)
            || matches!(
                name,
                "canopy" | "sunshower" | "woodland" | "river" | "fringe" | "poplar" | "twigs"
            )
    };
    if transmission_check {
        if transmission_only {
            views.retain(|v| transmission_view(v.0));
        }
        for (name, t) in [("gold-leaf", 0.), ("crownlight", 0.5), ("rim", 1.)] {
            let (eye, aim, fov) = transmission_pose(&source, t)?;
            views.push((name, eye, aim, fov));
        }
    }
    let growth_only = std::env::args().any(|a| a == "--growth-only");
    if growth_only || std::env::args().any(|a| a == "--growth-check") {
        if growth_only {
            views.clear();
        }
        for (name, t) in [("banks", 0.), ("stand", 0.5), ("clearing", 1.)] {
            let (eye, aim, fov) = growth_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let current_only = std::env::args().any(|a| a == "--current-only");
    let current_check = current_only || std::env::args().any(|a| a == "--current-check");
    let current_view = |name: &str| {
        matches!(
            name,
            "sunshower"
                | "river"
                | "bank"
                | "stand"
                | "clearing"
                | "eddy"
                | "riffle"
                | "crossing"
                | "surface"
                | "sweep"
                | "runout"
                | "channel"
        )
    };
    if current_check {
        if current_only {
            views.retain(|v| current_view(v.0));
        }
        for (name, t) in [("surface", 0.), ("sweep", 0.5), ("runout", 1.)] {
            let (eye, aim, fov) = current_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let shingle_only = std::env::args().any(|a| a == "--shingle-only");
    if shingle_only || std::env::args().any(|a| a == "--shingle-check") {
        if shingle_only {
            views.clear();
        }
        for (name, t) in [("turf", 0.), ("lip", 0.30), ("spit", 0.68), ("shingle", 1.)] {
            let (eye, aim, fov) = shingle_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let rush_only = std::env::args().any(|a| a == "--rush-only");
    let rush_check = rush_only || std::env::args().any(|a| a == "--rush-check");
    if rush_check {
        if rush_only {
            views.clear();
        }
        // Match the daylight bank shots in the 30 Hz tour, including wind.
        for (name, frame) in [("sedge-bed", 510), ("reed-feet", 540), ("rush-line", 570)] {
            let (eye, aim, fov) = bank_view(0.06 + 0.46 * ((frame - 510) as f32 / 89.));
            views.push((name, eye, aim, fov));
        }
        for (name, t) in [
            ("rushes", 0.),
            ("shelf", 0.37),
            ("waterside", 0.74),
            ("reach", 1.),
        ] {
            let (eye, aim, fov) = rush_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let fern_only = std::env::args().any(|a| a == "--fern-only");
    let fern_check = fern_only || std::env::args().any(|a| a == "--fern-check");
    if fern_check {
        if fern_only {
            views.clear();
        }
        for (name, t) in [("frond", 0.), ("fern", 0.48), ("colony", 1.)] {
            let (eye, aim, fov) = fern_pose(&source, t);
            views.push((name, eye, aim, fov));
        }
        let f = source.forest.unwrap();
        for (name, x, z) in [
            ("shade", -30.95736, -21.13685),
            ("hollow", -21.046404, -18.226973),
        ] {
            let eye = [x - 0.8, f.ground(x - 0.8, z - 1.42) + 1.08, z - 1.42];
            views.push((name, eye, [x, f.ground(x, z) + 0.4, z], 48.));
        }
    }
    let bramble_only = std::env::args().any(|a| a == "--bramble-only");
    let bramble_check = bramble_only || std::env::args().any(|a| a == "--bramble-check");
    if bramble_check {
        if bramble_only {
            views.clear();
        }
        for (name, t) in [("bramble", 0.), ("shoot", 0.48), ("brake", 1.)] {
            let (eye, aim, fov) = bramble_pose(&source, t);
            views.push((name, eye, aim, fov));
        }
        let (eye, aim, fov) = blossom_pose(&source, 0.);
        views.push(("blossom", eye, aim, fov));
    }
    let skyline_only = std::env::args().any(|a| a == "--skyline-only");
    if skyline_only || std::env::args().any(|a| a == "--skyline-check") {
        if skyline_only {
            views.clear();
        }
        for (name, t) in [("slope", 0.), ("treeline", 0.5), ("crest", 1.)] {
            let (eye, aim, fov) = skyline_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let range_only = std::env::args().any(|a| a == "--range-only");
    if range_only || std::env::args().any(|a| a == "--range-check") {
        if range_only {
            views.clear();
        }
        for (name, t) in [("foothills", 0.), ("upland", 0.48), ("basin", 1.)] {
            let (eye, aim, fov) = range_pose(t);
            views.push((name, eye, aim, fov));
        }
        views.extend([
            ("north-rim", [12., 53., -253.], [-74., 37., -745.], 13.),
            ("east-rim", [163., 76., 12.], [686., 32., 94.], 17.),
            ("high-rain", [-92., 101., -123.], [-205., 47., -760.], 18.),
        ]);
    }
    let crest_only = std::env::args().any(|a| a == "--crest-only");
    if crest_only || std::env::args().any(|a| a == "--crest-check") {
        if crest_only {
            views.clear();
        }
        for (name, t) in [("treetops", 0.), ("overlook", 0.5), ("glade", 1.)] {
            let (eye, aim, fov) = crest_pose(t);
            views.push((name, eye, aim, fov));
        }
        views.push(("hillside", [12., 53., -253.], [12., 65., -850.], 5.7));
    }
    let air_only = std::env::args().any(|a| a == "--air-only");
    let air_check = air_only || std::env::args().any(|a| a == "--air-check");
    if air_check {
        if air_only {
            views.clear();
        }
        if !views.iter().any(|v| v.0 == "high-rain") {
            let (eye, aim, fov) = range_pose(0.);
            views.push(("high-rain", eye, aim, fov));
        }
        for (name, t) in [
            ("meander", 0.),
            ("golden", GOLDEN_BEND),
            ("ascent", 0.62),
            ("rainfall", 1.),
        ] {
            let (eye, aim, fov) = air_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let belt_only = std::env::args().any(|a| a == "--belt-only");
    let belt_check = belt_only || std::env::args().any(|a| a == "--belt-check");
    if belt_check {
        if belt_only {
            views.clear();
        }
        for (name, t) in [("rim-west", 0.), ("summit", 0.5), ("rim-east", 1.)] {
            let (eye, aim, fov) = belt_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let cloud_only = std::env::args().any(|a| a == "--cloud-only");
    let cloud_check = cloud_only || std::env::args().any(|a| a == "--cloud-check");
    if cloud_check {
        if cloud_only {
            views.clear();
        }
        for (name, t) in [
            ("fair-weather", 0.5),
            ("cloudbank", 0.),
            ("sunbreak", 0.5),
            ("silver-lining", 0.72),
            ("after-rain", 1.),
        ] {
            let (eye, aim, fov) = cloud_pose(t);
            views.push((name, eye, aim, fov));
        }
    }
    let mirror_only = std::env::args().any(|a| a == "--mirror-only");
    let mirror_check = mirror_only || std::env::args().any(|a| a == "--mirror-check");
    let mirror_view = |name: &str| {
        matches!(
            name,
            "river"
                | "sunshower"
                | "bank"
                | "surface"
                | "golden"
                | "waterline"
                | "willows"
                | "pool"
        )
    };
    if mirror_check {
        if mirror_only {
            views.retain(|v| mirror_view(v.0));
        }
        for (name, (eye, aim, fov)) in [
            ("surface", current_pose(0.)),
            ("golden", air_pose(GOLDEN_BEND)),
            ("waterline", mirror_pose(0.)),
            ("willows", mirror_pose(0.5)),
            ("pool", mirror_pose(1.)),
        ] {
            if !views.iter().any(|v| v.0 == name) {
                views.push((name, eye, aim, fov));
            }
        }
    }
    let order_check = std::env::args().any(|a| a == "--sky-order-check");
    let stills_only = std::env::args().any(|a| a == "--stills-only");
    let mut dry_floor = None;
    for (name, eye, aim, fov) in views {
        let mut scene = source.clone();
        let mut position = Vec3::from(eye);
        if matches!(name, "grove" | "woodland") {
            position.y = scene.forest.unwrap().ground(position.x, position.z) + 1.58;
        }
        if matches!(
            name,
            "sunshower"
                | "banks"
                | "stand"
                | "clearing"
                | "waterline"
                | "willows"
                | "pool"
                | "hills-rain"
                | "cloudbank"
                | "sunbreak"
                | "silver-lining"
                | "after-rain"
                | "high-rain"
                | "meander"
                | "golden"
                | "ascent"
                | "rainfall"
                | "drops"
                | "downpour"
                | "showers"
                | "shelter"
                | "glint"
                | "shallows"
                | "channel"
                | "reeds"
                | "outflow"
                | "riffle"
                | "turf"
                | "lip"
                | "spit"
                | "shingle"
        ) {
            sun_shower(&mut scene);
        }
        if rim(name) {
            rim_sun(&mut scene);
        }
        if matches!(name, "litter" | "litter-rain") {
            // Hold the cloud shadow map fixed across the wet/dry pair.
            let f = scene.forest.as_mut().unwrap();
            f.cloud_cover = Some(f.rain_cloud_cover());
            if name == "litter-rain" {
                f.rain = 0.87;
            }
        }
        let mut aim = Vec3::from(aim);
        if name == "grove" {
            aim.y = position.y - 3.8;
        }
        if name == "woodland" {
            aim.y = position.y - 1.8;
        }
        let dir = (aim - position).normalize();
        let camera = FlyCamera {
            position,
            yaw: dir.z.atan2(dir.x),
            pitch: dir.y.asin(),
            fov_y_radians: fov.to_radians(),
            ..Default::default()
        };
        let offset = match name {
            "glint" => 201,
            "sedge-bed" => 510 * 2 - 39,
            "reed-feet" => 540 * 2 - 39,
            "rush-line" => 570 * 2 - 39,
            _ => 0,
        };
        let mut times = [0.0f64; 32];
        if stills_only {
            // Match the final timed pose, including wind, water and rain.
            submit(&mut r, &scene, &camera, (offset + 39) as f64 / 60.);
        } else {
            for i in 0..8 {
                submit(&mut r, &scene, &camera, (offset + i) as f64 / 60.);
            }
            for (i, sample) in times.iter_mut().enumerate() {
                let start = Instant::now();
                submit(&mut r, &scene, &camera, (offset + 8 + i) as f64 / 60.);
                *sample = start.elapsed().as_secs_f64() * 1000.;
            }
        }
        let st = r.forest_stats().unwrap();
        if stills_only {
            println!("{name}: still, {st:?}");
        } else {
            times.sort_by(f64::total_cmp);
            let ms = times.iter().sum::<f64>() / times.len() as f64;
            println!("{name} {ms:.2} ms/frame, p95 {:.2} ms, {st:?}", times[30]);
            profile(&mut r);
        }
        let pixels = target.readback_bytes(&gpu.device, &gpu.queue);
        image::save_buffer(
            out.join(format!("{name}.png")),
            &pixels,
            w,
            h,
            image::ColorType::Rgba8,
        )?;
        if stills_only {
            continue;
        }
        if mirror_check && mirror_view(name) {
            let time = (offset + 39) as f64 / 60.;
            let mut capture = |enabled, camera: &FlyCamera, t| {
                r.set_river_parallax(enabled);
                submit_at(&mut r, &scene, camera, time, t);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let baseline = capture(false, &camera, time);
            let restored = capture(parallax, &camera, time);
            let changed = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(baseline.as_chunks::<4>().0)
                .filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > 3))
                .count();
            let drift = pixels
                .iter()
                .zip(&restored)
                .map(|(p, q)| p.abs_diff(*q))
                .max()
                .unwrap();
            println!("{name}: mirror {changed} pixels, max drift {drift}");
            anyhow::ensure!(drift <= 1, "River mirror did not reset");
            if reflection && parallax {
                anyhow::ensure!(changed > (w * h / 1000) as usize, "No reflected ripples");
                image::save_buffer(
                    out.join(format!("{name}-without-parallax.png")),
                    &baseline,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )?;
                if name == "waterline" {
                    // The shadowed far bank lies along this narrow strip in
                    // the fixed Waterline pose. Count horizontal sky leaks,
                    // allowing isolated highlights, rain and specular points.
                    let mut longest = 0;
                    for row in h * 36 / 100..h * 375 / 1000 {
                        let mut run = 0;
                        for col in w * 52 / 100..w * 61 / 100 {
                            let i = ((row * w + col) * 4) as usize;
                            if pixels[i] > 175 && pixels[i + 1] > 175 && pixels[i + 2] > 160 {
                                run += 1;
                                longest = longest.max(run);
                            } else {
                                run = 0;
                            }
                        }
                    }
                    println!("Waterline: longest bright streak on shaded bank {longest} px");
                    anyhow::ensure!(longest < w / 80, "Sky visible under clipped bank");
                }
                if matches!(name, "waterline" | "surface" | "pool") {
                    let later = capture(true, &camera, time + 0.035);
                    let near = capture(true, &camera, time + 0.00002);
                    let delta = centre_rgb_change(&pixels, &near, w, h);
                    let moving = centre_rgb_change(&pixels, &later, w, h);
                    println!("{name}: mirror time 20 us {delta:.4}, 35 ms {moving:.4}");
                    anyhow::ensure!(
                        delta < 0.15 && delta < moving * 0.1 && moving > 0.2,
                        "Unstable reflected movement"
                    );
                }
            } else {
                anyhow::ensure!(changed == 0, "Mirror active without planar water");
            }
            if reflection && name == "waterline" {
                for enabled in [true, false, true] {
                    r.set_water_planar_reflection(enabled);
                    // Let the timestamp readback ring catch up after the toggle.
                    for _ in 0..5 {
                        submit(&mut r, &scene, &camera, time);
                    }
                    let data = r.render_pass_timing().unwrap();
                    let measured = |name| data.timings.passes.iter().any(|p| p.name == name);
                    anyhow::ensure!(
                        measured("Cairn 3D Scene Pass")
                            && measured("Cairn reflected geometry") == enabled,
                        "Incorrect reflection timing after planar toggle to {enabled}"
                    );
                }
                let reset = target.readback_bytes(&gpu.device, &gpu.queue);
                anyhow::ensure!(
                    reset.iter().zip(&pixels).all(|(a, b)| a.abs_diff(*b) <= 1),
                    "Planar water image did not recover after the timing test"
                );
                println!("Waterline: planar GPU pass present, absent, present, image restored");
            }
        }
        if rain_check
            && particles
            && matches!(
                name,
                "sunshower" | "drops" | "downpour" | "shelter" | "river"
            )
        {
            let time = 39. / 60.;
            let mut capture = |particles, spray, water_time| {
                r.set_rain_particles(particles);
                r.set_river_spray(spray);
                submit_at(&mut r, &scene, &camera, time, water_time);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let delta = |a: &[u8], b: &[u8]| {
                a.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(b.as_chunks::<4>().0)
                    .filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > 2))
                    .count()
            };
            let air_only = capture(true, false, time);
            let off = capture(false, false, time);
            let hits = delta(&pixels, &air_only);
            let air = delta(&air_only, &off);
            image::save_buffer(
                out.join(format!("{name}-no-particles.png")),
                &off,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            if name == "drops" {
                image::save_buffer(
                    out.join("drops-no-spray.png"),
                    &air_only,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )?;
                let a = capture(true, true, time + 0.07);
                let b = capture(true, false, time + 0.07);
                let changing = pixels
                    .iter()
                    .zip(&air_only)
                    .zip(a.iter().zip(&b))
                    .filter(|((p, q), (x, y))| {
                        ((**p as i32 - **q as i32) - (**x as i32 - **y as i32)).abs() > 3
                    })
                    .count();
                println!("Splash movement: {changing} changed channels");
                anyhow::ensure!(hits > 100 && changing > 100, "Missing moving spray");
            }
            let restored = capture(true, true, time);
            let drift = delta(&pixels, &restored);
            println!("{name}: {air} streak pixels, {hits} spray pixels, {drift} after reset");
            anyhow::ensure!(drift == 0, "Rain did not reset");
            if name == "river" {
                anyhow::ensure!(air == 0 && hits == 0, "Dry river drew particles");
            } else {
                anyhow::ensure!(air > 100, "Missing airborne rain");
                if name == "shelter" {
                    anyhow::ensure!(hits == 0, "Spray away from water");
                }
            }
        }
        if current_check && current && current_view(name) {
            let time = (offset + 39) as f64 / 60.;
            let mut capture = |enabled, t| {
                r.set_river_current(enabled);
                submit_at(&mut r, &scene, &camera, time, t);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let old = capture(false, time);
            image::save_buffer(
                out.join(format!("{name}-without-current.png")),
                &old,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            if name == "surface" {
                // Both phase pairs reset when their weight is zero. Compare
                // either side of every wrap with normal nearby travel.
                for boundary in [0.85, 1.4, 1.7, 2.8] {
                    let before = capture(true, boundary - 0.00001);
                    let after = capture(true, boundary + 0.00001);
                    let later = capture(true, boundary + 0.035);
                    let seam = centre_rgb_change(&before, &after, w, h);
                    let motion = centre_rgb_change(&after, &later, w, h);
                    println!("Flow wrap {boundary:.2}: {seam:.4}/255, motion {motion:.3}/255");
                    anyhow::ensure!(
                        seam < 0.15 && motion > 0.4 && seam < motion * 0.1,
                        "Current phase seam"
                    );
                }
            }
            let drift = changed(&pixels, &capture(true, time), 1);
            let delta = changed(&pixels, &old, 3);
            println!("{name}: current affected {delta} pixels, {drift} after reset");
            anyhow::ensure!(delta > 400 && drift == 0, "Current response at {name}");
        }
        if matches!(
            name,
            "slope" | "treeline" | "crest" | "twigs" | "sideleaf" | "underleaf"
        ) {
            let mut other = scene.clone();
            other.sun_direction.x *= -1.;
            other.sun_direction.z *= -1.;
            let mut capture = |s: &Scene, mode| {
                submit_mode(&mut r, s, &camera, 39. / 60., 39. / 60., mode);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let reversed = capture(&other, ShadingMode::Shaded);
            image::save_buffer(
                out.join(format!("{name}-reverse.png")),
                &reversed,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let response = centre_rgb_change(&pixels, &reversed, w, h);
            // Unlit includes the moving solar disc and sky, whereas
            // Normals clears gaps between shoots to black.
            let normals = capture(&scene, ShadingMode::Normals);
            let opposite = capture(&other, ShadingMode::Normals);
            let unlit = capture(&scene, ShadingMode::Unlit);
            let reverse = capture(&other, ShadingMode::Unlit);
            let mut delta = 0u64;
            let mut samples = 0u64;
            for k in (0..normals.len()).step_by(4) {
                if normals[k..k + 3].iter().any(|&v| v > 8) {
                    for j in k..k + 3 {
                        delta += u64::from(unlit[j].abs_diff(reverse[j]));
                        samples += 1;
                    }
                }
            }
            anyhow::ensure!(samples > u64::from(w * h) / 2, "Missing geometry on {name}");
            for (mode, drift) in [
                (
                    ShadingMode::Normals,
                    centre_rgb_change(&normals, &opposite, w, h),
                ),
                (ShadingMode::Unlit, delta as f64 / samples as f64),
            ] {
                println!("{name} {mode:?} drift {drift:.4}");
                anyhow::ensure!(drift < 0.015, "Sun altered {mode:?} on {name}");
            }
            let restored = capture(&scene, ShadingMode::Shaded);
            let drift = centre_rgb_change(&pixels, &restored, w, h);
            println!("{name} sun reversal {response:.3}/255, restored {drift:.4}");
            anyhow::ensure!(
                response > 1. && drift < 0.01,
                "Unexpected solar response on {name}"
            );
        }
        if name == "stand" {
            // Changing density rebuilds the neighbour field, including
            // trees across a cell seam. Reinstating the original scene
            // must restore the same projected crowns and river reflection.
            let mut sparse = scene.clone();
            sparse.forest.as_mut().unwrap().density *= 0.35;
            let mut capture = |s: &Scene| {
                submit(&mut r, s, &camera, 39. / 60.);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let thin = capture(&sparse);
            image::save_buffer(
                out.join("stand-thinned.png"),
                &thin,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let changed = centre_rgb_change(&pixels, &thin, w, h);
            let restored = centre_rgb_change(&pixels, &capture(&scene), w, h);
            println!("Neighbourhood density change {changed:.3}/255, drift {restored:.4}");
            anyhow::ensure!(changed > 1.0 && restored < 0.01, "Unexpected stand reset");
        }
        if transmission_check && transmission_view(name) {
            if name == "crownlight" {
                // With bounce disabled, rotating the sun must not tint
                // the diffuse sky term. Transmission never changes shadow coverage.
                let mut other = scene.clone();
                other.sun_direction.x *= -1.;
                other.sun_direction.z *= -1.;
                r.set_forest_bounce(false);
                let mut diagnostic = |s: &Scene, enabled, mode| {
                    r.set_forest_leaf_transmission(enabled);
                    submit_mode(&mut r, s, &camera, 39. / 60., 39. / 60., mode);
                    target.readback_bytes(&gpu.device, &gpu.queue)
                };
                for (mode, reference, enabled) in [
                    (ShadingMode::SunVisibility, &scene, false),
                    (ShadingMode::IndirectDiffuse, &other, true),
                ] {
                    let a = diagnostic(&scene, true, mode);
                    let b = diagnostic(reference, enabled, mode);
                    let drift = centre_rgb_change(&a, &b, w, h);
                    println!("Crown {mode:?} diagnostic drift {drift:.4}");
                    anyhow::ensure!(drift < 0.01, "Unexpected {mode:?} change");
                }
                r.set_forest_bounce(bounce);
            }
            let mut capture = |enabled| {
                r.set_forest_leaf_transmission(enabled);
                submit(&mut r, &scene, &camera, 39. / 60.);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let old = capture(false);
            image::save_buffer(
                out.join(format!("{name}-without-transmission.png")),
                &old,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let changed = |other: &[u8], limit: u8| {
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(other.as_chunks::<4>().0)
                    .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > limit))
                    .count()
            };
            let delta = changed(&old, 3);
            let drift = changed(&capture(true), 1);
            println!(
                "{name}: directional transmission affected {delta} pixels, {drift} after reset"
            );
            anyhow::ensure!(
                delta > 100 && drift == 0,
                "Unexpected canopy transmission at {name}"
            );
        }
        if dapple_check && leaves && dapple_view(name) {
            let mut capture = |enabled, cascades| {
                r.set_cascade_shadows(cascades);
                r.set_forest_leaf_shadows(enabled);
                submit(&mut r, &scene, &camera, 39. / 60.);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            if name == "dapple" {
                let fallback = capture(false, false);
                assert_eq!(changed(&fallback, &capture(true, false), 1), 0);
            }
            let coarse = capture(false, true);
            image::save_buffer(
                out.join(format!("{name}-coarse.png")),
                &coarse,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let delta = changed(&pixels, &coarse, 3);
            let drift = changed(&pixels, &capture(true, true), 1);
            println!("{name}: leaf shadows affected {delta} pixels, {drift} after reset");
            assert!(
                delta > 100 && drift == 0,
                "Unexpected leaf shadows at {name}"
            );
            if name == "saplings" {
                // Switch shaders in-place around the forest. The first
                // 128 emitters have black radiance but occupy real slots.
                // Only the last page can light the plants.
                let mut lit = scene.clone();
                let base = lit.entities.len();
                let mut high = 0;
                for count in [4, 65, 129, 4, 0] {
                    lit.entities.truncate(base);
                    for i in 0..count {
                        lit.add_empty("Forest test lamp", None);
                        let e = lit.entities.last_mut().unwrap();
                        e.position = position + dir * 1.6 + Vec3::Y * 0.42;
                        e.light = Some(LightComponent {
                            kind: LightKind::Point,
                            color: if i == 128 { [1., 0.36, 0.07] } else { [0.; 3] },
                            range: 4.5,
                            intensity: 18.,
                        });
                    }
                    submit(&mut r, &lit, &camera, 39. / 60.);
                    let frame = target.readback_bytes(&gpu.device, &gpu.queue);
                    let capacity = r.dynamic_light_capacity();
                    high = high.max(count);
                    assert!(capacity >= high);
                    let affected = changed(&pixels, &frame, 3);
                    println!(
                        "Forest lamps {count}, capacity {capacity}, {affected} pixels changed"
                    );
                    if count == 129 {
                        assert!(affected > 1000);
                        image::save_buffer(
                            out.join("saplings-lamp.png"),
                            &frame,
                            w,
                            h,
                            image::ColorType::Rgba8,
                        )?;
                    } else {
                        assert!(affected < 20, "Unexpected light at {count} lamps");
                    }
                }
            }
        }
        if bounce_check && bounce && bounce_view(name) {
            let time = 39. / 60.;
            let mut capture = |s: &Scene, enabled, mode| {
                r.set_forest_bounce(enabled);
                submit_mode(&mut r, s, &camera, time, time, mode);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let off = capture(&scene, false, ShadingMode::Shaded);
            image::save_buffer(
                out.join(format!("{name}-without-bounce.png")),
                &off,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            if name == "woodland" {
                let mode = ShadingMode::IndirectDiffuse;
                let lit = capture(&scene, true, mode);
                image::save_buffer(
                    out.join("woodland-indirect.png"),
                    &lit,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )?;
                let mut cloud = scene.clone();
                cloud.forest.as_mut().unwrap().cloud_cover = Some(0.);
                let clear = capture(&cloud, true, mode);
                cloud.forest.as_mut().unwrap().cloud_cover = Some(0.98);
                let covered = capture(&cloud, true, mode);
                let cloud_response = changed(&clear, &covered, 2);
                println!(
                    "Indirect diffuse: {cloud_response} pixels respond to changing cloud cover"
                );
                anyhow::ensure!(
                    cloud_response > (w * h / 20) as usize,
                    "Indirect light ignores clouds"
                );
                let mut dark = scene.clone();
                dark.sun_color = [0.; 3];
                let night = capture(&dark, true, mode);
                let night_off = capture(&dark, false, mode);
                let day_off = capture(&scene, false, mode);
                let response = changed(&lit, &night, 3);
                let baseline = changed(&day_off, &night_off, 1);
                println!(
                    "Indirect diffuse: {response} pixels respond to sun, {baseline} with bounce disabled"
                );
                anyhow::ensure!(
                    response > (w * h / 20) as usize && baseline < response / 10,
                    "Unexpected woodland indirect sun response"
                );
            }
            let restored = capture(&scene, true, ShadingMode::Shaded);
            let delta = changed(&pixels, &off, 3);
            let drift = changed(&pixels, &restored, 1);
            println!("{name}: bounce affected {delta} pixels, {drift} after reset");
            anyhow::ensure!(
                delta > (w * h / 500) as usize && drift == 0,
                "Unexpected bounce toggle at {name}"
            );
        }
        if matches!(name, "eddy" | "riffle" | "crossing") && wakes {
            let mut capture = |enabled, time| {
                r.set_river_wakes(enabled);
                submit_at(&mut r, &scene, &camera, 39. / 60., time);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let off = capture(false, 39. / 60.);
            let later_off = capture(false, 1.1);
            let later_on = capture(true, 1.1);
            let restored = capture(true, 39. / 60.);
            image::save_buffer(
                out.join(format!("{name}-without.png")),
                &off,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            // Compare signed differences at two times. Subtract the ordinary
            // waves, rain and glints before counting animated wake pixels.
            let mut changed = 0;
            let mut animated = 0;
            let mut drift = 0;
            for i in (0..pixels.len()).step_by(4) {
                let effect = |k| i16::from(pixels[k]) - i16::from(off[k]);
                changed += usize::from((i..i + 3).any(|k| effect(k).abs() > 4));
                animated += usize::from((i..i + 3).any(|k| {
                    (effect(k) - i16::from(later_on[k]) + i16::from(later_off[k])).abs() > 4
                }));
                drift += usize::from((i..i + 3).any(|k| pixels[k].abs_diff(restored[k]) > 1));
            }
            println!(
                "{name}: {} contacts, {} bytes, {changed} affected pixels, {animated} changing, {drift} after reset",
                st.river_contacts, st.river_contact_bytes
            );
            anyhow::ensure!(
                changed > 100 && animated > 100 && drift == 0,
                "river wake regression in {name}"
            );
        }
        if name == "shingle" {
            // Rebuilding the field replaces terrain and waterline contacts.
            // Check both geometry and colour at exactly the same clock.
            let mut probe = scene.clone();
            probe.forest.as_mut().unwrap().seed = 0;
            submit(&mut r, &probe, &camera, 0.65);
            let other = r.forest_stats().unwrap();
            let other_pixels = target.readback_bytes(&gpu.device, &gpu.queue);
            submit(&mut r, &scene, &camera, 0.65);
            let reset = r.forest_stats().unwrap();
            let restored = target.readback_bytes(&gpu.device, &gpu.queue);
            let delta = centre_rgb_change(&pixels, &other_pixels, w, h);
            let drift = pixels
                .iter()
                .zip(restored)
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap();
            println!(
                "Shingle: contacts {} -> {} -> {}, centre delta {delta:.3}, max reset {drift}",
                st.river_contacts, other.river_contacts, reset.river_contacts
            );
            anyhow::ensure!(
                st.river_contacts != other.river_contacts
                    && st.river_contacts == reset.river_contacts
                    && reset.triangles == st.triangles
                    && delta > 3.
                    && drift <= 1,
                "Shingle rebuild regression"
            );
        }
        if name == "glint" {
            // Same footprint, time, textures and reflection plane. Only the
            // marker changes, forcing a switch between water pipelines.
            let mut authored = scene.clone();
            authored.add_empty("Water", None);
            let e = authored.entities.last_mut().unwrap();
            e.tag = "Water".into();
            e.position = Vec3::new(
                cairn_scene::forest::RIVER_AXIS_X,
                cairn_scene::forest::RIVER_LEVEL,
                0.,
            );
            e.scale = Vec3::new(54., 1., 326.);
            let mut capture = |scene: &Scene| {
                submit(&mut r, scene, &camera, 4.);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let pool = capture(&authored);
            let restored = capture(&scene);
            let delta =
                |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 3).count();
            let changed = delta(&pixels, &pool);
            let drift = delta(&pixels, &restored);
            println!("Water marker: {changed} affected channels, {drift} after reset");
            anyhow::ensure!(
                changed > 1000 && drift == 0,
                "Water marker transition regression"
            );
        }
        if matches!(
            name,
            "north-rim" | "east-rim" | "foothills" | "treetops" | "overlook" | "glade" | "hillside"
        ) && scene.forest.unwrap().horizon
        {
            // Isolate only the distant fragments, even when the camera also
            // sees the playable forest. Exclude cloud changes from this check.
            let mut probe = scene.clone();
            probe.forest.as_mut().unwrap().cloud_cover = Some(0.);
            let mut capture = |enabled, dir, mode| {
                probe.forest.as_mut().unwrap().horizon = enabled;
                probe.sun_direction = dir;
                submit_mode(&mut r, &probe, &camera, 0.65, 0.65, mode);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let first = Vec3::new(0.86, -0.43, 0.24).normalize();
            let second = Vec3::new(-0.86, -0.43, -0.24).normalize();
            let normals = ShadingMode::Normals;
            let sun = ShadingMode::SunVisibility;
            let a = capture(true, first, normals);
            let off = capture(false, first, normals);
            let b = capture(true, second, normals);
            let lit = capture(true, first, sun);
            let shaded = capture(true, second, sun);
            let restored = capture(true, first, sun);
            if name == "hillside" {
                // The isolated tree on the right of this fixed slope
                // has an open strip of grass on both sides. A difference
                // elsewhere in the canopy cannot pass this directional test.
                let mut counts = [0_u32; 2];
                let mut wrong = [0_u32; 2];
                let root = w * 1204 / 1920;
                for y in h * 590 / 1080..h * 685 / 1080 {
                    for dx in w * 8 / 1920..w * 175 / 1920 {
                        for (side, x) in [root - dx, root + dx].into_iter().enumerate() {
                            let i = (4 * (y * w + x)) as usize;
                            let delta = i32::from(lit[i]) - i32::from(shaded[i]);
                            let sign = if side == 0 { delta } else { -delta };
                            counts[side] += u32::from(sign > 40);
                            wrong[side] += u32::from(sign < -40);
                        }
                    }
                }
                println!("Hillside: shadow on expected sides {counts:?}, opposite {wrong:?}");
                for (correct, opposite) in counts.into_iter().zip(wrong) {
                    anyhow::ensure!(
                        correct > w * h / 2000 && correct > 3 * opposite,
                        "Hillside shadow failed to follow the sun"
                    );
                }
                for (suffix, mask) in [("west", &lit), ("east", &shaded)] {
                    image::save_buffer(
                        out.join(format!("{name}-{suffix}.png")),
                        mask,
                        w,
                        h,
                        image::ColorType::Rgba8,
                    )?;
                }
            }
            let mut step = |distance| {
                let moved = FlyCamera {
                    position: camera.position + Vec3::X * distance,
                    ..camera
                };
                submit_mode(&mut r, &probe, &moved, 0.65, 0.65, normals);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let nearby = step(0.002);
            let travel = step(0.25);
            let mut change = [0_u64; 2];
            let mut samples = 0;
            let mut response = 0;
            let mut drift = 0;
            for k in (0..a.len()).step_by(4) {
                if (0..3).any(|c| a[k + c].abs_diff(off[k + c]) > 10) {
                    samples += 1;
                    response += usize::from(lit[k].abs_diff(shaded[k]) > 12);
                    for c in k..k + 3 {
                        change[0] += a[c].abs_diff(nearby[c]) as u64;
                        change[1] += a[c].abs_diff(travel[c]) as u64;
                    }
                    drift += usize::from((0..3).any(|c| {
                        a[k + c].abs_diff(b[k + c]) > 1 || lit[k + c].abs_diff(restored[k + c]) > 1
                    }));
                }
            }
            println!(
                "{name}: {samples} horizon pixels, {response} change in shade, {drift} unstable"
            );
            anyhow::ensure!(
                samples > (w * h / 20) as usize && response > samples / 30 && drift == 0,
                "Hillside lighting regression on {name}"
            );
            let [tiny, stride] = change.map(|n| n as f64 / (3. * samples as f64));
            println!("{name}: horizon normals at 2 mm {tiny:.3}/255, at 25 cm {stride:.3}/255");
            anyhow::ensure!(
                tiny < 1.0 && tiny < stride * 0.1,
                "Unstable horizon on {name}"
            );
        }
        if name == "valley" && scene.forest.unwrap().horizon {
            // Same camera, wind, exposure and sky. Only the distant belt changes.
            let mut capture = |enabled| {
                scene.forest.as_mut().unwrap().horizon = enabled;
                submit(&mut r, &scene, &camera, 39. / 60.);
                (
                    r.forest_stats().unwrap(),
                    target.readback_bytes(&gpu.device, &gpu.queue),
                )
            };
            let (off, without) = capture(false);
            let (_, restored) = capture(true);
            image::save_buffer(
                out.join("valley-without.png"),
                &without,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let changed = |a: &[u8], b: &[u8]| {
                a.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(b.as_chunks::<4>().0)
                    .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 3))
                    .count()
            };
            let delta = changed(&pixels, &without);
            let foreground = (w * h * 3) as usize;
            let near = changed(&pixels[foreground..], &without[foreground..]);
            let drift = changed(&pixels, &restored);
            println!(
                "Horizon: {delta} changed pixels, {near} in lower quarter, {drift} after reset"
            );
            anyhow::ensure!(
                delta > (w * h / 100) as usize && near == 0 && drift == 0,
                "Horizon coverage or restoration regression"
            );
            anyhow::ensure!(
                st.trees == off.trees
                    && st.cells == off.cells
                    && st.visible_trees > off.visible_trees
                    && st.outline_trees > 0
                    && off.outline_trees == 0
                    && st.visible_ferns == off.visible_ferns
                    && st.visible_thickets == off.visible_thickets
                    && st.visible_shrubs == off.visible_shrubs
                    && st.grass_patches == off.grass_patches
                    && st.resident_bytes == off.resident_bytes
                    && off.hill_draws == 0
                    && (1..=16).contains(&st.hill_draws)
                    && st.triangles > off.triangles,
                "Horizon changed the foreground draw plan"
            );
        }
        if matches!(name, "hazel" | "hazel-turn" | "hazel-tip") {
            anyhow::ensure!(st.visible_shrubs > 0, "No shrub visible in {name}");
        }
        if name == "far-slope" {
            anyhow::ensure!(
                st.distant_grass_patches > 0 && st.distant_grass_patches < st.grass_patches[0],
                "Missing distant or middle grass"
            );
        }
        if name == "high-grass" {
            anyhow::ensure!(
                st.grass_patches == [0; 5],
                "Distant grass mixed with geometry"
            );
        }
        if matches!(name, "stems" | "terrace") {
            anyhow::ensure!(st.grass_patches[0] > 0, "Empty outer band at {name}");
        }
        if matches!(
            name,
            "birch"
                | "roots"
                | "poplar-bark"
                | "bole"
                | "fork"
                | "bramble"
                | "shoot"
                | "brake"
                | "blossom"
        ) {
            // Hold the cloud and vegetation clocks fixed. Disable drops
            // so that particles alone cannot pass the wet surface check.
            let mut wet = scene.clone();
            let f = wet.forest.as_mut().unwrap();
            f.cloud_cover = Some(f.rain_cloud_cover());
            f.rain = 0.9;
            r.set_rain_particles(false);
            submit(&mut r, &wet, &camera, 39. / 60.);
            let soaked = target.readback_bytes(&gpu.device, &gpu.queue);
            image::save_buffer(
                out.join(format!("{name}-wet.png")),
                &soaked,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            if name == "blossom" {
                // In this pass there is no sky, film tint or rain geometry.
                // Isolate normal changes on leaves at a fixed animation tick.
                let mut normals = |s: &Scene| {
                    submit_mode(&mut r, s, &camera, 0.65, 0.65, ShadingMode::Normals);
                    target.readback_bytes(&gpu.device, &gpu.queue)
                };
                let dry = normals(&scene);
                let drops = normals(&wet);
                let count = changed(&dry, &drops, 8);
                let drift = changed(&dry, &normals(&scene), 1);
                println!("Blossom wet normals: {count} affected pixels, {drift} after reset");
                anyhow::ensure!(
                    count > (w * h / 1000) as usize && drift == 0,
                    "Missing or unstable water beads"
                );
            }
            r.set_rain_particles(particles);
            submit(&mut r, &scene, &camera, 39. / 60.);
            let reset = target.readback_bytes(&gpu.device, &gpu.queue);
            let delta = centre_rgb_change(&pixels, &soaked, w, h);
            let drift = centre_rgb_change(&pixels, &reset, w, h);
            println!("{name}: wet centre change {delta:.3}/255, drift {drift:.3}");
            anyhow::ensure!(
                delta > 1.0 && drift < 0.01,
                "Unexpected wet or reset response in {name}"
            );
        }
        if matches!(name, "bramble" | "shoot" | "brake" | "blossom") {
            anyhow::ensure!(
                st.detailed_brambles > 0 && st.visible_brambles >= st.detailed_brambles,
                "Missing brambles in {name}"
            );
        }
        if matches!(name, "frond" | "fern" | "colony" | "shade" | "hollow") {
            anyhow::ensure!(
                st.detailed_ferns > 0 && st.visible_ferns >= st.detailed_ferns,
                "No detailed fern on {name}"
            );
        }
        if matches!(name, "thicket" | "canes" | "edge") {
            anyhow::ensure!(st.visible_thickets > 0, "Missing woodland growth in {name}");
        }
        if matches!(
            name,
            "poplar"
                | "canopy"
                | "fringe"
                | "underleaf"
                | "twigs"
                | "sideleaf"
                | "aspen"
                | "silver"
                | "crown"
                | "thicket"
                | "canes"
                | "edge"
                | "sward"
                | "tufts"
                | "stems"
                | "crosslight"
                | "far-slope"
                | "hazel"
                | "hazel-turn"
                | "hazel-tip"
                | "panicles"
                | "haying"
                | "rise"
                | "terrace"
                | "high-grass"
                | "bramble"
                | "blossom"
                | "shoot"
                | "brake"
                | "frond"
                | "fern"
                | "colony"
                | "shade"
                | "hollow"
                | "broad-edge"
                | "broad-limbs"
                | "silver-edge"
                | "silver-limbs"
                | "aspen-edge"
                | "aspen-limbs"
                | "rushes"
                | "shelf"
                | "waterside"
                | "reach"
        ) {
            // Same camera, cloud time and exposure. Compare the centre of
            // the stand to still air, then restore the original wind.
            let wind = scene.forest.unwrap().wind;
            let compare = |r: &mut SceneRenderer, scene: &Scene| {
                submit(r, scene, &camera, 39. / 60.);
                let frame = target.readback_bytes(&gpu.device, &gpu.queue);
                (h / 4..3 * h / 4)
                    .map(|row| {
                        let a = ((row * w + w / 4) * 4) as usize;
                        let b = ((row * w + 3 * w / 4) * 4) as usize;
                        frame[a..b]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .zip(pixels[a..b].as_chunks::<4>().0)
                            .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 4))
                            .count()
                    })
                    .sum::<usize>()
            };
            scene.forest.as_mut().unwrap().wind = 0.;
            let moved = compare(&mut r, &scene);
            scene.forest.as_mut().unwrap().wind = wind;
            let drift = compare(&mut r, &scene);
            println!("{name}: {moved} pixels affected by wind, {drift} after reset");
            anyhow::ensure!(
                moved > (w * h / 500) as usize && drift == 0,
                "Unexpected wind response at {name}"
            );
        }
        if name == "litter" {
            dry_floor = Some(pixels.clone());
        }
        if name == "litter-rain" {
            let dry = dry_floor.take().unwrap();
            let wet = changed(&dry, &pixels, 4);
            anyhow::ensure!(
                wet > (w * h / 20) as usize,
                "No visible rain response on the forest floor"
            );
            anyhow::ensure!(r.set_screen_reflections(Default::default()));
            submit(&mut r, &scene, &camera, 39. / 60.);
            let reflected = target.readback_bytes(&gpu.device, &gpu.queue);
            image::save_buffer(
                out.join("litter-ssr.png"),
                &reflected,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let highlights = changed(&pixels, &reflected, 0);
            anyhow::ensure!(r.set_screen_reflections(cairn_render::ssr::SsrSettings {
                enabled: false,
                ..Default::default()
            }));
            let f = scene.forest.as_mut().unwrap();
            f.rain = source.forest.unwrap().rain;
            submit(&mut r, &scene, &camera, 39. / 60.);
            let restored = target.readback_bytes(&gpu.device, &gpu.queue);
            let drift = changed(&dry, &restored, 1);
            println!(
                "Floor: {wet} wet pixels changed, {highlights} changed with SSR, {drift} after reset"
            );
            anyhow::ensure!(drift == 0, "Restoring the dry ground changed the image");
        }
        if order_check && matches!(name, "ridge" | "sunshower" | "woodland" | "fair-weather") {
            use cairn_render::next_49_shader_reload::Change;
            let source = cairn_render::forward_source::sky_source();
            // The project variant deliberately emits a near clip depth. It
            // produces the same radiance, but would cover opaque geometry
            // or disappear if we applied the built-in shader's late draw.
            let custom = source.replace(
                "CaSkyOutput(vec4f(ndc, 1.0, 1.0)",
                "CaSkyOutput(vec4f(ndc, 0.0, 1.0)",
            );
            anyhow::ensure!(custom != source, "Expected the built-in sky triangle");
            for ssr in [false, true] {
                anyhow::ensure!(r.set_screen_reflections(cairn_render::ssr::SsrSettings {
                    enabled: ssr,
                    ..Default::default()
                }));
                let capture = |r: &mut SceneRenderer| {
                    submit(r, &scene, &camera, 0.65);
                    target.readback_bytes(&gpu.device, &gpu.queue)
                };
                let native = capture(&mut r);
                r.reload_sky_wgsl(Ok(custom.clone()))?;
                let early = capture(&mut r);
                anyhow::ensure!(r.reload_sky_wgsl(Ok("invalid WGSL".into())).is_err());
                let retained = capture(&mut r);
                anyhow::ensure!(r.reload_sky_wgsl(Ok(source.clone()))? == Change::Restored);
                let restored = capture(&mut r);
                let drift = |a: &[u8], b: &[u8]| {
                    a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap()
                };
                let order = drift(&native, &early);
                let failed = drift(&early, &retained);
                let reset = drift(&native, &restored);
                println!(
                    "{name}: SSR {ssr}, sky order max {order}, failed edit {failed}, restored {reset}"
                );
                anyhow::ensure!(
                    order <= 1 && failed <= 1 && reset <= 1,
                    "Sky depth or reload regression on {name}"
                );
            }
            anyhow::ensure!(r.set_screen_reflections(cairn_render::ssr::SsrSettings {
                enabled: false,
                ..Default::default()
            }));
        }
        if cloud_check && matches!(name, "sunbreak" | "fair-weather") {
            use cairn_render::next_04_cloud_volume::CloudQuality;
            // Remove foreground rain before moving the viewpoint. Measure only
            // the upper sky, well above the horizon in both views.
            r.set_rain_particles(false);
            let sky = (w * (h / 3) * 4) as usize;
            let mut capture = |quality, time, lift| {
                let mut probe = camera.clone();
                probe.position.y += lift;
                r.set_cloud_quality(quality);
                submit_at(&mut r, &scene, &probe, 0.65, time);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let now = capture(CloudQuality::Medium, 0.65, 0.);
            let compare_sky = |a: &[u8], other: &[u8]| {
                let sum: u64 = a[..sky]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(other.as_chunks::<4>().0)
                    .map(|(a, b)| (0..3).map(|k| u64::from(a[k].abs_diff(b[k]))).sum::<u64>())
                    .sum();
                sum as f64 / (sky / 4 * 3) as f64
            };
            let delta = |other: &[u8]| compare_sky(&now, other);
            let step = delta(&capture(CloudQuality::Medium, 0.65 + 1. / 60., 0.));
            let lift = delta(&capture(CloudQuality::Medium, 0.65, 0.10));
            let wind = delta(&capture(CloudQuality::Medium, 18.65, 0.));
            // At zero, the reduced wind offset wraps from ten periods to zero.
            let before = capture(CloudQuality::Medium, -0.0001, 0.);
            let after = capture(CloudQuality::Medium, 0.0001, 0.);
            let wrap = compare_sky(&before, &after);
            let reference = capture(CloudQuality::Ultra, 0.65, 0.);
            let error = delta(&reference);
            let clear = delta(&capture(CloudQuality::Off, 0.65, 0.));
            let drift = delta(&capture(CloudQuality::Medium, 0.65, 0.));
            r.set_rain_particles(particles);
            println!(
                "{name}: upper sky RGB step {step:.4}, lift {lift:.4}, wrap {wrap:.4}, wind {wind:.3}, Ultra error {error:.3}, clear {clear:.3}, drift {drift:.4}"
            );
            image::save_buffer(
                out.join(format!("{name}-ultra.png")),
                &reference,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            anyhow::ensure!(
                step < 0.2
                    && lift < 0.12
                    && wrap < 0.03
                    && error < 2.5
                    && wind > 1.
                    && wind > 10. * step
                    && clear > 2.
                    && drift < 0.001,
                "Cloud motion or reset regression on {name}"
            );
        }
        if belt_check
            && scene.forest.unwrap().horizon
            && matches!(name, "rim-west" | "summit" | "rim-east")
        {
            let mut probe = scene.clone();
            let mut capture = |distance: f32, horizon: bool| {
                let f = probe.forest.as_mut().unwrap();
                f.horizon = horizon;
                f.view_distance = distance;
                submit(&mut r, &probe, &camera, 0.65);
                (
                    target.readback_bytes(&gpu.device, &gpu.queue),
                    r.forest_stats().unwrap(),
                )
            };
            let (full, full_stats) = capture(500., true);
            let (normal, normal_stats) = capture(430., true);
            let (low, low_stats) = capture(180., true);
            let (recovered, _) = capture(430., true);
            for (file, img) in [("long", &full), ("short", &low)] {
                image::save_buffer(
                    out.join(format!("{name}-{file}.png")),
                    img,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )?;
            }
            let drift = centre_rgb_change(&normal, &recovered, w, h);
            let high = centre_rgb_change(&full, &normal, w, h);
            let short = centre_rgb_change(&full, &low, w, h);
            println!(
                "{name}: centre 500 vs 430 {high:.3}, 500 vs 180 {short:.3}, drift {drift:.4}, trees {:?}, draws {:?}",
                [
                    full_stats.visible_trees,
                    normal_stats.visible_trees,
                    low_stats.visible_trees
                ],
                [full_stats.draws, normal_stats.draws, low_stats.draws]
            );
            anyhow::ensure!(drift < 0.001, "Unstable distance setting on {name}");
            anyhow::ensure!(
                normal_stats.visible_trees == full_stats.visible_trees
                    && low_stats.visible_trees == full_stats.visible_trees
                    && full_stats.outline_trees > 0
                    && full_stats.outline_trees <= normal_stats.outline_trees
                    && normal_stats.outline_trees < low_stats.outline_trees
                    && low_stats.triangles < normal_stats.triangles
                    && full_stats.resident_bytes == low_stats.resident_bytes
                    && high < 2.0
                    && short < 7.0,
                "Hillside coverage or detail regression on {name}"
            );
            if name == "summit" {
                // Find an actual change in cell topology, independent of
                // which side of the tree belt the camera is approaching.
                let (mut lo, mut hi) = (180_f32, 430_f32);
                let mut a = low;
                let mut b = normal;
                let mut count = low_stats.outline_trees;
                let target_count = (count + normal_stats.outline_trees) / 2;
                let mut after = normal_stats.outline_trees;
                while hi - lo > 0.002 {
                    let mid = (lo + hi) * 0.5;
                    let (img, s) = capture(mid, true);
                    if s.outline_trees > target_count {
                        lo = mid;
                        count = s.outline_trees;
                        a = img;
                    } else {
                        hi = mid;
                        after = s.outline_trees;
                        b = img;
                    }
                }
                let delta = a
                    .iter()
                    .zip(&b)
                    .map(|(x, y)| x.abs_diff(*y) as u64)
                    .sum::<u64>() as f64
                    / (3. * w as f64 * h as f64);
                println!(
                    "Silhouette transition at {hi:.4} m: {count} to {after}, full frame {delta:.5}/255"
                );
                anyhow::ensure!(
                    count > after && delta < 0.08,
                    "Abrupt silhouette transition"
                );
                let (_, minimum) = capture(48., true);
                let (_, bare) = capture(48., false);
                let (back, _) = capture(430., true);
                anyhow::ensure!(
                    minimum.outline_trees > 0
                        && bare.outline_trees == 0
                        && bare.visible_trees < minimum.visible_trees
                        && bare.hill_draws == 0
                        && centre_rgb_change(&back, &recovered, w, h) < 0.001,
                    "Backdrop toggle or minimum tree distance regression"
                );
            }
        }
        if air_check
            && name == "high-rain"
            && scene.forest.unwrap().horizon
            && scene.forest.unwrap().mist > 0.
        {
            // Fixed telephoto view. Probe the wooded middle third, below
            // the sky and above the closest trees. The reference motion is
            // horizontal so measure local contrast along the same axis.
            let step = w / 120;
            let mut diff = 0_u64;
            let mut n = 0;
            for y in h / 3..2 * h / 3 {
                for x in w / 6..5 * w / 6 {
                    let i = ((y * w + x) * 4 + 1) as usize;
                    diff += pixels[i].abs_diff(pixels[i + (step * 4) as usize]) as u64;
                    n += 1;
                }
            }
            let contrast = diff as f64 / n as f64;
            let mut capture = |density: f32, lights: bool| {
                let mut probe = scene.clone();
                probe.forest.as_mut().unwrap().mist = density;
                if !lights {
                    probe.sun_color = [0.; 3];
                    probe.sky_color = [0.; 3];
                    probe.ambient_color = [0.; 3];
                }
                submit(&mut r, &probe, &camera, 39. / 60.);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let thick = capture(2., true);
            let black = capture(1., false);
            let off = capture(0., true);
            let almost = capture(0.0001, true);
            let reset = capture(1., true);
            let delta = centre_rgb_change(&pixels, &thick, w, h);
            let dark = centre_rgb_change(&black, &vec![0; black.len()], w, h);
            let transition = centre_rgb_change(&off, &almost, w, h);
            let drift = centre_rgb_change(&pixels, &reset, w, h);
            println!(
                "Aerial light: green contrast {contrast:.3} at {step} px, dense mist {delta:.3}, lights off {dark:.3}, zero step {transition:.3}, drift {drift:.4}"
            );
            anyhow::ensure!(
                contrast > 3. && delta > 3. && dark < 2. && transition < 1. && drift < 0.001,
                "Aerial scattering regression"
            );
        }
        if mist_check && name == "sunshower" {
            let strength = scene.forest.unwrap().mist;
            anyhow::ensure!(strength > 0.0, "Enable mist to check its effect");
            scene.forest.as_mut().unwrap().mist = 0.;
            submit(&mut r, &scene, &camera, 39. / 60.);
            let clear = target.readback_bytes(&gpu.device, &gpu.queue);
            image::save_buffer(
                out.join("sunshower-clear.png"),
                &clear,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            scene.forest.as_mut().unwrap().mist = strength;
            submit(&mut r, &scene, &camera, 39. / 60.);
            let restored = target.readback_bytes(&gpu.device, &gpu.queue);
            let changed = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(clear.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count();
            let drift = pixels
                .iter()
                .zip(&restored)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            println!(
                "Mist toggle: {changed} pixels changed, maximum restored channel drift {drift}"
            );
            anyhow::ensure!(
                changed > (w * h / 20) as usize && drift <= 1,
                "Canopy mist toggle regression"
            );
        }
    }
    if stills_only {
        return Ok(());
    }
    let mut transition =
        |label: &str, aim: Vec3, axis: Vec3, boundaries: &[f32]| -> anyhow::Result<()> {
            for &boundary in boundaries {
                let mut capture = |d: f32| {
                    let camera = FlyCamera {
                        position: aim + axis * d,
                        yaw: (-axis.z).atan2(-axis.x),
                        pitch: (-axis.y).asin(),
                        fov_y_radians: 2. * (1.7_f32 / boundary).atan(),
                        ..Default::default()
                    };
                    submit(&mut r, &source, &camera, 0.65);
                    target.readback_bytes(&gpu.device, &gpu.queue)
                };
                let before = capture(boundary - 0.001);
                let after = capture(boundary + 0.001);
                let mean = centre_rgb_change(&before, &after, w, h);
                println!("{label} at {boundary} m, 2 mm step, mean RGB change {mean:.3}/255");
                anyhow::ensure!(mean < 2.5, "Abrupt {label} change at {boundary} m");
            }
            Ok(())
        };
    if grass_only || std::env::args().any(|a| a == "--grass-check") {
        // A 2 m cell in the open meadow. The centre lies on the shared
        // triangle diagonal and has exactly the height used by patch_runs.
        let aim = Vec3::new(-7., source.forest.unwrap().ground(-7., -11.), -11.);
        let axis = Vec3::new(0.35, 1., 0.13).normalize();
        transition("Grass", aim, axis, &[8., 10.5, 14.5, 31., 56.])?;
        let aim = Vec3::new(71., source.forest.unwrap().ground(71., 1.), 1.);
        transition(
            "Swath",
            aim,
            Vec3::new(-0.49, 0.4, 0.8).normalize(),
            &[56., 114.],
        )?;
    }
    if shrub_check {
        let (_, aim, _) = shrub_pose(&source, 0.);
        transition("Shrub", Vec3::from(aim), Vec3::Z, &[5., 6., 7., 8., 9.])?;
    }
    if rush_check {
        let f = source.forest.unwrap();
        // Locate a dry quarter-metre patch just above the waterline.
        let aim = (-6..6)
            .flat_map(|z| (42..58).map(move |x| (x, z)))
            .filter(|&(x, z)| f.shore_patch(x, z))
            .map(|(x, z)| {
                let (x, z) = (x as f32 + 0.375, z as f32 + 0.375);
                Vec3::new(x, f.ground(x, z), z)
            })
            .find(|p| (0.21..0.39).contains(&(p.y - cairn_scene::forest::RIVER_LEVEL)))
            .ok_or_else(|| anyhow::anyhow!("No exposed bank in sample"))?;
        let axis = Vec3::new(0.25, 1., 0.17).normalize();
        transition("Bank", aim, axis, &[8., 10.5, 14.5, 31., 56.])?;
    }
    for (enabled, species, root) in [
        (fern_check, "fern", fern_root(&source)),
        (bramble_check, "bramble", bramble_root(&source)),
    ] {
        if !enabled {
            continue;
        }
        let axis = Vec3::new(-0.2, 0.74, -1.).normalize();
        for boundary in [4.5, 7.96, 8., 44.] {
            // The outer cutoff follows horizontal distance like the
            // ground imprint. The near mesh uses true eye distance.
            let radial = if boundary == 44. {
                axis.x.hypot(axis.z)
            } else {
                1.
            };
            let capture = |r: &mut SceneRenderer, d: f32| {
                let camera = FlyCamera {
                    position: root + axis * (d / radial),
                    yaw: (-axis.z).atan2(-axis.x),
                    pitch: (-axis.y).asin(),
                    fov_y_radians: 2. * (1.63_f32 * radial / boundary).atan(),
                    ..Default::default()
                };
                submit(r, &source, &camera, 0.65);
                (target.readback_bytes(&gpu.device, &gpu.queue), {
                    let stats = r.forest_stats().unwrap();
                    if species == "fern" {
                        stats.detailed_ferns
                    } else {
                        stats.detailed_brambles
                    }
                })
            };
            let (before, b) = capture(&mut r, boundary - 0.001);
            let (after, a) = capture(&mut r, boundary + 0.001);
            let mean = centre_rgb_change(&before, &after, w, h);
            println!(
                "{species} at {boundary} m, 2 mm step, centre {mean:.3}/255, detailed {} to {}",
                b, a
            );
            anyhow::ensure!(mean < 2.5, "Abrupt {species} change at {boundary} m");
            if boundary == 8. {
                anyhow::ensure!(b > a, "Missing {species} transition");
            }
        }
    }
    if mirror_only
        || cloud_only
        || belt_only
        || air_only
        || range_only
        || crest_only
        || skyline_only
        || fern_only
        || bramble_only
        || shingle_only
        || tree_only
        || rush_only
        || current_only
        || growth_only
        || transmission_only
        || dapple_only
        || wake_only
        || understory_only
        || bounce_only
        || grass_only
        || shrub_only
        || rain_only
        || leaves_only
        || bark_only
        || twigs_only
    {
        return Ok(());
    }
    for (flag, label, title, prefix) in [
        ("--flight", "River", "Moving river view", "flight"),
        ("--air-flight", "Rain ascent", "Moving rain ascent", "air"),
        (
            "--mirror-flight",
            "Mirror flight",
            "Moving mirror flight",
            "mirror",
        ),
    ] {
        if !std::env::args().any(|a| a == flag) {
            continue;
        }
        let mirror = flag == "--mirror-flight";
        let shower = flag == "--air-flight" || mirror;
        // Traverse cell boundaries and detail transitions at a constant
        // simulated speed. Keep timing independent from GPU throughput.
        let mut scene = source.clone();
        if shower {
            sun_shower(&mut scene);
        } else {
            scene.forest.as_mut().unwrap().rain = 0.56;
        }
        let mut times = Vec::new();
        for frame in 0..150 {
            let camera = if shower {
                let t = frame as f32 / 149.;
                shower_camera(t, mirror)
            } else {
                river_camera(frame)
            };
            let start = Instant::now();
            submit(
                &mut r,
                &scene,
                &camera,
                if shower {
                    8. * frame as f64 / 150.
                } else {
                    frame as f64 / 60.
                },
            );
            times.push(start.elapsed().as_secs_f64() * 1000.);
            if profiling && frame % 15 == 14 {
                println!("Flight frame {frame}, {:.2} ms", times.last().unwrap());
                profile(&mut r);
            }
            if [0, 74, 149].contains(&frame) {
                let rgba = target.readback_bytes(&gpu.device, &gpu.queue);
                image::save_buffer(
                    out.join(format!("{prefix}-{frame}.png")),
                    &rgba,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )?;
            }
        }
        motion_peaks(label, &times);
        times.sort_by(f64::total_cmp);
        println!(
            "{title}, 150 frames, avg {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            times.iter().sum::<f64>() / 150.,
            times[142],
            times[149]
        );
    }
    for (flag, name, label) in [
        ("--walk", "walk", "Woodland walk"),
        ("--understory-walk", "understory", "Understory walk"),
        ("--bark-walk", "bark", "Birch arc"),
    ] {
        if !std::env::args().any(|a| a == flag) {
            continue;
        }
        let mut times = Vec::new();
        for frame in -8..120 {
            let t = (frame as f32 / 119.).max(0.);
            let camera = if name == "walk" {
                walk_camera(&source, t, 1.58, 0.23)
            } else if name == "bark" {
                bark_camera(&source, t)?
            } else {
                understory_camera(&source, t)
            };
            let start = Instant::now();
            submit(&mut r, &source, &camera, (frame + 8) as f64 / 30.);
            if frame >= 0 {
                times.push(start.elapsed().as_secs_f64() * 1000.);
            }
            if [0, 60, 119].contains(&frame) {
                let rgba = target.readback_bytes(&gpu.device, &gpu.queue);
                image::save_buffer(
                    out.join(format!("{name}-{frame}.png")),
                    &rgba,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )?;
            }
        }
        if name == "bark" {
            // At 16:9 this camera brings the river's bounding box back
            // into the frustum. Report the cost even if it is below p95.
            println!("Birch arc frame 111 (river re-entry): {:.2} ms", times[111]);
        }
        motion_peaks(label, &times);
        times.sort_by(f64::total_cmp);
        println!(
            "{label}, 120 frames, avg {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            times.iter().sum::<f64>() / 120.,
            times[113],
            times[119]
        );
    }
    let tree_path = std::env::args().any(|a| a == "--tree-sequence");
    let cloud_path = std::env::args().any(|a| a == "--cloud-sequence");
    let belt_path = std::env::args().any(|a| a == "--belt-sequence");
    let air_path = std::env::args().any(|a| a == "--air-sequence");
    let crest_path = std::env::args().any(|a| a == "--crest-sequence");
    let range_path = crest_path || std::env::args().any(|a| a == "--range-sequence");
    let skyline_path = std::env::args().any(|a| a == "--skyline-sequence");
    let blossom_path = std::env::args().any(|a| a == "--blossom-sequence");
    let bramble_path = blossom_path || std::env::args().any(|a| a == "--bramble-sequence");
    let lamp_path = std::env::args().any(|a| a == "--leaf-lamps-sequence");
    let fern_path = lamp_path || std::env::args().any(|a| a == "--fern-sequence");
    let shingle_path = std::env::args().any(|a| a == "--shingle-sequence");
    let rush_path = std::env::args().any(|a| a == "--rush-sequence");
    let current_path = std::env::args().any(|a| a == "--current-sequence");
    let growth_path = std::env::args().any(|a| a == "--growth-sequence");
    let transmission_path = std::env::args().any(|a| a == "--transmission-sequence");
    let shrub_path = std::env::args().any(|a| a == "--shrub-sequence");
    let swath_path = std::env::args().any(|a| a == "--swath-sequence");
    let panicle_path =
        shrub_path || swath_path || std::env::args().any(|a| a == "--panicle-sequence");
    let rain_path = std::env::args().any(|a| a == "--rain-sequence");
    let bole_path = std::env::args().any(|a| a == "--bole-sequence");
    let bark_path = bole_path || std::env::args().any(|a| a == "--bark-sequence");
    let twig_path = std::env::args().any(|a| a == "--twigs-sequence");
    let understory_path = std::env::args().any(|a| a == "--understory-sequence");
    let ground_path = std::env::args().any(|a| a == "--walk-sequence");
    let crown_path = std::env::args().any(|a| a == "--crown-sequence");
    let hills_path = std::env::args().any(|a| a == "--hills-sequence");
    let bank_path = std::env::args().any(|a| a == "--bank-sequence");
    let wake_path = std::env::args().any(|a| a == "--wake-sequence");
    let mirror_path = std::env::args().any(|a| a == "--mirror-sequence");
    if tree_path
        || mirror_path
        || cloud_path
        || belt_path
        || air_path
        || range_path
        || skyline_path
        || fern_path
        || bramble_path
        || shingle_path
        || rush_path
        || current_path
        || growth_path
        || transmission_path
        || panicle_path
        || ground_path
        || bark_path
        || twig_path
        || rain_path
        || understory_path
        || crown_path
        || hills_path
        || bank_path
        || wake_path
        || std::env::args().any(|a| a == "--sequence")
    {
        // Independent of benchmark mode. Keep encoding and IO out of frame timings.
        let frame_dir = out.join("frames");
        std::fs::create_dir_all(&frame_dir)?;
        let mut scene = source.clone();
        if transmission_path {
            rim_sun(&mut scene);
        } else if blossom_path {
            let f = scene.forest.as_mut().unwrap();
            f.cloud_cover = Some(f.rain_cloud_cover());
            f.rain = 0.9;
        } else if !tree_path
            && !belt_path
            && !range_path
            && !skyline_path
            && !fern_path
            && !bramble_path
            && !rush_path
            && !current_path
            && !panicle_path
            && !ground_path
            && !understory_path
            && !crown_path
            && !hills_path
            && !wake_path
            && !bark_path
            && !twig_path
        {
            sun_shower(&mut scene);
        }
        let center = cairn_scene::forest::river_center;
        let original_entities = scene.entities.len();
        for frame in 0..240 {
            let t = frame as f32 / 239.;
            let camera = if tree_path
                || mirror_path
                || cloud_path
                || belt_path
                || air_path
                || range_path
                || skyline_path
                || fern_path
                || bramble_path
                || shingle_path
                || rush_path
                || current_path
                || growth_path
                || transmission_path
                || panicle_path
            {
                let (eye, aim, fov) = if tree_path {
                    let cell = [(4, 0), (-3, 3), (-4, 0)][frame / 80];
                    tree_view(&scene, cell, (frame % 80) as f32 / 79.)?
                } else if mirror_path {
                    mirror_pose(t)
                } else if cloud_path {
                    cloud_pose(t)
                } else if belt_path {
                    belt_pose(t)
                } else if air_path {
                    air_pose(t)
                } else if crest_path {
                    crest_pose(t)
                } else if range_path {
                    range_pose(t)
                } else if skyline_path {
                    skyline_pose(t)
                } else if blossom_path {
                    blossom_pose(&scene, t)
                } else if bramble_path {
                    bramble_pose(&scene, t)
                } else if lamp_path {
                    let u = (1. - (t * std::f32::consts::PI).cos()) * 0.5;
                    fern_pose(&scene, 0.05 + 0.62 * u)
                } else if fern_path {
                    fern_pose(&scene, t)
                } else if shingle_path {
                    shingle_pose(t)
                } else if rush_path {
                    rush_pose(t)
                } else if current_path {
                    current_pose(t)
                } else if growth_path {
                    growth_pose(t)
                } else if transmission_path {
                    transmission_pose(&scene, t)?
                } else if shrub_path {
                    shrub_pose(&scene, t)
                } else if swath_path {
                    swath_pose(&scene, t)
                } else {
                    panicle_pose(&scene, t)
                };
                let position = Vec3::from(eye);
                let dir = (Vec3::from(aim) - position).normalize();
                let view = FlyCamera {
                    position,
                    yaw: dir.z.atan2(dir.x),
                    pitch: dir.y.asin(),
                    fov_y_radians: fov.to_radians(),
                    ..Default::default()
                };
                if lamp_path {
                    scene.entities.truncate(original_entities);
                    leaf_source(
                        &mut scene,
                        &view,
                        Vec3::from(aim),
                        0.81,
                        5,
                        LightKind::Point,
                        -1.32 + t * 2.52,
                    );
                }
                view
            } else if twig_path {
                let (position, aim) = twig_pose(&scene, t)?;
                let dir = (aim - position).normalize();
                FlyCamera {
                    position,
                    yaw: dir.z.atan2(dir.x),
                    pitch: dir.y.asin(),
                    fov_y_radians: 38f32.to_radians(),
                    ..Default::default()
                }
            } else if bole_path {
                bole_camera(&scene, t)?
            } else if bark_path {
                bark_camera(&scene, t)?
            } else if rain_path {
                // Start with impacts, rise slowly from 59 cm to the river
                // panorama. The centreline keeps the camera over open water.
                let u = t * t * (3. - 2. * t);
                let rise = u * u;
                let z = 61. + 6. * u;
                let position = Vec3::new(center(z), -9.41 + 9.91 * rise, z);
                let yaw = -std::f32::consts::FRAC_PI_2 - 0.403 + 0.526 * u;
                FlyCamera {
                    position,
                    yaw,
                    pitch: -0.347 + 0.214 * u - 0.095 * rise,
                    fov_y_radians: (46. + 2. * u).to_radians(),
                    ..Default::default()
                }
            } else if understory_path {
                understory_camera(&scene, t)
            } else if ground_path {
                let lift = t * t * (3. - 2. * t);
                walk_camera(&scene, t, 0.79 + lift * 0.79, 0.42 - 0.19 * lift)
            } else if bank_path || wake_path {
                let (eye, aim, fov) = if wake_path {
                    // Track the exposed boulder from the channel, then
                    // climb out of the shallows looking up the wooded bank.
                    let u = t * t * (3. - 2. * t);
                    let lift = u * u;
                    (
                        [54.1 + 1.6 * u, -8.76 + 1.6 * lift, 2.7 + 4.1 * u],
                        [51.98 + 0.28 * u, -10. + 0.94 * lift, 1.02 - 6.1 * lift],
                        44. + 8. * u,
                    )
                } else {
                    bank_view(t)
                };
                let position = Vec3::from(eye);
                let dir = (Vec3::from(aim) - position).normalize();
                FlyCamera {
                    position,
                    yaw: dir.z.atan2(dir.x),
                    pitch: dir.y.asin(),
                    fov_y_radians: fov.to_radians(),
                    ..Default::default()
                }
            } else if hills_path {
                // A lateral glide keeps all three distances in frame and
                // exposes the parallax between crowns and the far ridges.
                let position = Vec3::new(8. + t * 40., 52. - t * 11., 9. - t * 26.);
                let aim = Vec3::new(-41. + t * 19., 23. - t * 8., -160. - t * 19.);
                let dir = (aim - position).normalize();
                FlyCamera {
                    position,
                    yaw: dir.z.atan2(dir.x),
                    pitch: dir.y.asin(),
                    fov_y_radians: 39_f32.to_radians(),
                    ..Default::default()
                }
            } else if crown_path {
                // Track the lower canopy from the clearing through the
                // 14–8 m transition, easing into the aspen close-up.
                let [x, y, z, height] = scene
                    .forest
                    .unwrap()
                    .tree(-4, 0)
                    .ok_or_else(|| anyhow::anyhow!("No aspen on the western edge"))?;
                let u = t * (2. - t);
                let angle = (1. - t) * 0.34;
                let toward = Vec3::new(x, 0., z).normalize();
                let axis = toward * angle.cos() + toward.cross(Vec3::Y) * angle.sin();
                let mut aim = Vec3::new(x, y + height * (0.41 - 0.15 * u), z);
                let radius = 15.5 * (1. - u) + 0.32 * height * u;
                let mut position = aim - axis * radius - Vec3::Y * (1.75 - 1.1 * u);
                // The clearing sits uphill from this tree. Preserve the
                // pitch when raising the camera to clear the sloped ground.
                let ground = scene.forest.unwrap().ground(position.x, position.z);
                let lift = (ground + 1.68 - position.y).max(0.);
                position.y += lift;
                aim.y += lift;
                anyhow::ensure!(position.y > ground + 1.6, "Low camera at frame {frame}");
                FlyCamera {
                    position,
                    yaw: axis.z.atan2(axis.x),
                    pitch: (aim - position).normalize().y.asin(),
                    fov_y_radians: 50_f32.to_radians(),
                    ..Default::default()
                }
            } else {
                let z = 69. - t * 46.;
                let eye = Vec3::new(center(z), -3.1 - 1.6 * t, z);
                let dir = (Vec3::new(center(z - 40.), -9., z - 40.) - eye).normalize();
                FlyCamera {
                    position: eye,
                    yaw: dir.z.atan2(dir.x),
                    pitch: dir.y.asin(),
                    fov_y_radians: 48_f32.to_radians(),
                    ..Default::default()
                }
            };
            submit(&mut r, &scene, &camera, frame as f64 / 30.);
            let rgba = target.readback_bytes(&gpu.device, &gpu.queue);
            save_frame(&frame_dir, frame, &rgba, w, h)?;
        }
        println!("Saved 240 frames at 30 Hz to {}", frame_dir.display());
    }
    if std::env::args().any(|a| a == "--lod-check") {
        // Frame a tall tree beyond the clearing at a constant projected
        // size. Step one millimetre either side of every transition edge
        // with wind, clouds and exposure evaluated at the same instant.
        let forest = source.forest.unwrap();
        let [x, y, z, height] = (-18..=-6)
            .flat_map(|iz| (-8..=8).filter_map(move |ix| forest.tree(ix, iz)))
            .max_by(|a, b| (a[1] + a[3]).total_cmp(&(b[1] + b[3])))
            .ok_or_else(|| anyhow::anyhow!("No trees north of the clearing for LOD check"))?;
        let aim = Vec3::new(x, y + height * 0.67, z);
        let offset = Vec3::new(0., 0.32, 1.);
        for boundary in [8., 9.5, 11., 12.5, 14., 36., 39., 42., 94., 100., 106.] {
            let mut capture = |distance: f32| {
                let camera = FlyCamera {
                    position: aim + offset * distance,
                    yaw: -std::f32::consts::FRAC_PI_2,
                    pitch: -offset.y.atan(),
                    fov_y_radians: 2. * (height * 0.6 / (boundary * offset.length())).atan(),
                    ..Default::default()
                };
                submit(&mut r, &source, &camera, 0.5);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let before = capture(boundary - 0.001);
            let after = capture(boundary + 0.001);
            image::save_buffer(
                out.join(format!("lod-{boundary}.png")),
                &after,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            let mean = centre_rgb_change(&before, &after, w, h);
            println!("Tree at {boundary} m, 2 mm step, mean RGB change {mean:.3}/255");
            anyhow::ensure!(mean < 2.5, "Abrupt crown change at {boundary} m");
        }
        // The tall tree may be another species. Centre the broad stem at
        // the clearing for both its first shadow tile and camera swaps.
        let [x, y, z, height] = forest.tree(4, 0).unwrap();
        let aim = Vec3::new(x, y + height * 0.26, z);
        let axis = Vec3::new(x, 0., z).normalize();
        for boundary in [5_f32, 7., 8., 9., 11., 14.] {
            // The clearing climbs above the fork on the walk back.
            // Leave room above its taller plants and hold the pitch
            // fixed for both samples of the same horizontal boundary.
            let centre = aim - axis * boundary;
            let rise = (forest.ground(centre.x, centre.z) + 2.2 - aim.y).max(0.23 * boundary);
            let pitch = -(rise / boundary).atan();
            let mut capture = |d: f32| {
                let camera = FlyCamera {
                    position: aim - axis * d + Vec3::Y * (rise * (d / boundary)),
                    yaw: axis.z.atan2(axis.x),
                    pitch,
                    fov_y_radians: 2. * (height * 0.19 / boundary.hypot(rise)).atan(),
                    ..Default::default()
                };
                submit(&mut r, &source, &camera, 0.5);
                target.readback_bytes(&gpu.device, &gpu.queue)
            };
            let before = capture(boundary - 0.001);
            let after = capture(boundary + 0.001);
            let mean = centre_rgb_change(&before, &after, w, h);
            println!("Bole at {boundary} m, 2 mm step, mean RGB change {mean:.3}/255");
            anyhow::ensure!(mean < 2.5, "Abrupt stem change at {boundary} m");
            image::save_buffer(
                out.join(format!("stem-{boundary}.png")),
                &after,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
        }
    }
    // Changing the river rebuilds the terrain. Leave this test after all timers.
    if std::env::args().any(|a| a == "--sky-check") {
        use cairn_render::next_04_cloud_volume::CloudQuality;
        let mut scene = source.clone();
        let f = scene.forest.as_mut().unwrap();
        f.mist = 0.;
        f.wind = 1.;
        f.river = false;
        let mut camera = FlyCamera {
            position: Vec3::new(8., 45., 9.),
            yaw: -1.94,
            pitch: 0.16,
            ..Default::default()
        };
        let capture = |r: &mut SceneRenderer,
                       camera: &FlyCamera,
                       t: f64,
                       name: &str|
         -> anyhow::Result<Vec<u8>> {
            submit_at(r, &scene, camera, 0., t);
            let pixels = target.readback_bytes(&gpu.device, &gpu.queue);
            image::save_buffer(
                out.join(format!("{name}.png")),
                &pixels,
                w,
                h,
                image::ColorType::Rgba8,
            )?;
            Ok(pixels)
        };
        let sky = capture(&mut r, &camera, 0., "sky")?;
        // A longer far plane forces per-pixel integration. Compare the
        // unobstructed upper part of the frame with the same view and clock.
        let original_far = camera.far;
        camera.far = 1800.;
        let full = capture(&mut r, &camera, 0., "sky-full")?;
        camera.far = original_far;
        let n = (w * h / 3) as usize;
        let mut error = 0_u64;
        for (a, b) in sky
            .as_chunks::<4>()
            .0
            .iter()
            .zip(full.as_chunks::<4>().0)
            .take(n)
        {
            for k in 0..3 {
                error += u64::from(a[k].abs_diff(b[k]));
            }
        }
        let mean = error as f64 / (n * 3) as f64;
        println!("Cloud resolve: upper sky mean absolute RGB error {mean:.3}/255");
        anyhow::ensure!(mean < 2.0, "Distant sky deviates from the full integration");
        // Isolate projected light on terrain. All rays hit the ground and
        // geometry animation is frozen while cloud time advances.
        camera.position = Vec3::new(-95., 200., 30.);
        camera.pitch = -1.565;
        camera.fov_y_radians = 65_f32.to_radians();
        let at_zero = capture(&mut r, &camera, 0., "ground")?;
        let moved = capture(&mut r, &camera, 137., "ground-later")?;
        r.set_cloud_quality(CloudQuality::Off);
        let clear = capture(&mut r, &camera, 0., "ground-clear")?;
        r.set_cloud_quality(CloudQuality::Medium);
        let restored = capture(&mut r, &camera, 0., "ground-restored")?;
        let changed =
            |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 3).count();
        let shadowed = changed(&at_zero, &clear);
        let windy = changed(&moved, &at_zero);
        let drift = changed(&at_zero, &restored);
        println!("Clouds: {shadowed} affected channels, {windy} with wind, {drift} after reset");
        anyhow::ensure!(
            shadowed.max(changed(&moved, &clear)) > 1000 && windy > 1000 && drift == 0,
            "Cloud projection regression"
        );
    }
    // Pixel regression: only light 129 reaches the test block.
    let mut scene = Scene::default_demo();
    scene.entities.clear();
    scene.sun_color = [0.; 3];
    scene.ambient_color = [0.; 3];
    scene.add_cube("Receiver", Vec3::new(0., 0., -2.));
    let camera = FlyCamera {
        position: Vec3::ZERO,
        pitch: 0.,
        ..Default::default()
    };
    let mut samples = Vec::new();
    for count in [4, 65, 129, 4] {
        scene.entities.truncate(1);
        for i in 0..count {
            scene.add_empty("Lamp", None);
            let e = scene.entities.last_mut().unwrap();
            e.position = Vec3::new(0., 0., -1.);
            e.light = Some(LightComponent {
                kind: LightKind::Point,
                color: [1., 0., 0.],
                range: 2.,
                intensity: if i == 128 { 8. } else { 0.00001 },
            });
        }
        submit(&mut r, &scene, &camera, 0.);
        let pixels = target.readback_bytes(&gpu.device, &gpu.queue);
        let red = pixels[((h / 2 * w + w / 2) * 4) as usize];
        println!(
            "lights {count}, capacity {}, center R {red}",
            r.dynamic_light_capacity()
        );
        assert!(r.dynamic_light_capacity() >= count);
        samples.push(red);
    }
    assert!(samples[2] > samples[1].saturating_add(32));
    assert_eq!(samples[0], samples[3]);
    Ok(())
}
