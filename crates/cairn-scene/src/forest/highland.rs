//! Open highland: a hillside meadow above a wooded gorge, a rock wall on the far side
//! and rolling hills with clearings up to the horizon. Forward is -Z.
//!
//! One continuous height function covers both the playable square and the distant scenery.
//! The renderer places the rows of its backdrop along [`scarp`], so the wall stays sharp.
use super::{HALF_SIZE, noise};

/// Lowest ground in the gorge. Crown heights are stored from -96 m upwards.
const FLOOR: f32 = -84.;
const EDGE: f32 = HALF_SIZE as f32;

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Value noise in `[0, 1]` with the given wavelength in metres.
pub fn field(x: f32, z: f32, scale: f32, seed: u32) -> f32 {
    let (gx, gz) = (x / scale, z / scale);
    let (ix, iz) = (gx.floor() as i32, gz.floor() as i32);
    let (u, v) = (smooth(gx - ix as f32), smooth(gz - iz as f32));
    let row = |j| {
        let a = noise(ix, iz + j, seed);
        a + (noise(ix + 1, iz + j, seed) - a) * u
    };
    let a = row(0);
    a + (row(1) - a) * v
}

/// Angle from the forward axis, positive to the right.
fn bearing(x: f32, z: f32) -> f32 {
    x.atan2(-z)
}

/// One across the rock wall, zero where the slope is an ordinary hillside.
fn wall(angle: f32) -> f32 {
    smooth((angle + 0.56) / 0.14) * smooth((0.50 - angle) / 0.13)
}

/// The gorge is wider than its wall, so the forest closes around both ends.
fn gorge(angle: f32) -> f32 {
    smooth((angle + 1.25) / 0.42) * smooth((1.15 - angle) / 0.42)
}

/// Foot and top of the far slope along the ray through `(x, z)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scarp {
    pub foot: f32,
    pub top: f32,
    /// Share of exposed rock on this ray.
    pub rock: f32,
}

pub fn scarp(seed: u32, x: f32, z: f32) -> Scarp {
    let angle = bearing(x, z);
    let length = x.hypot(z).max(0.001);
    let (dx, dz) = (x / length, z / length);
    let rim = EDGE / dx.abs().max(dz.abs());
    let rock = wall(angle);
    // Buttresses and gullies. Sample on a circle, so the wall closes without a seam.
    let n = |scale, salt| field(dx * 520., dz * 520., scale, seed ^ salt) - 0.5;
    let wobble = 74. * n(150., 901) + 30. * n(47., 902) + 13. * n(17., 903) + 5. * n(7., 904);
    let middle = (rim + 92.).max(520.) + wobble.max(-62.);
    let half = (12. + 62. * (1. - rock)).min((middle - rim) * 0.62);
    Scarp {
        foot: middle - half,
        top: middle + half,
        rock,
    }
}

/// Distance ahead at which the meadow breaks into the gorge.
fn brink(x: f32) -> f32 {
    let left = smooth((20. - x) / 90.);
    82. + 46. * left + 0.12 * (-x).clamp(0., 260.) + 9. * (x * 0.043 + 1.3).sin()
}

/// Meadow, gorge and the land behind the viewer, without the far slope.
pub fn lowland(seed: u32, x: f32, z: f32) -> f32 {
    let ahead = -z;
    let n = |scale, salt| field(x, z, scale, seed ^ salt) - 0.5;
    let f = ahead.max(0.);
    let slope = -0.132 * f - 0.00044 * f.min(190.).powi(2) + 0.045 * (-ahead).clamp(0., 150.);
    let sideways = 0.045 * x.clamp(-220., 0.) + 15. * smooth((x - 14.) / 110.);
    let dip = -4.2 * (-((x - 30.) / 26.).powi(2)).exp() * smooth(f / 55.);
    let rolling = 11. * n(104., 11) * smooth(x.hypot(z) / 90.) + 1.5 * n(31., 12) + 0.3 * n(7., 13);
    let open = slope + sideways + dip + rolling;
    let depth = gorge(bearing(x, z)) * smooth((ahead - brink(x)) / 165.);
    let bottom = FLOOR + 13. * n(140., 21) + 5. * n(44., 22);
    (open + (bottom - open) * depth).max(FLOOR - 9.)
}

/// Hills beyond the gorge, and on every side past the far slope.
pub fn upland(seed: u32, x: f32, z: f32) -> f32 {
    let r = x.hypot(z);
    let n = |scale, salt| field(x, z, scale, seed ^ salt) - 0.5;
    let out = (r - 520.).max(0.);
    // Wavelengths and heights grow with range, which keeps the slopes alike.
    let warp = r + 170. * n(430., 31) + 80. * n(170., 32);
    let swell = 0.5 + 0.5 * (9.5 * (warp / 620.).max(0.1).ln() - 1.1).sin();
    let hill = |angle: f32, range: f32, spread: f32, height: f32| {
        let (cx, cz) = (range * angle.sin(), -range * angle.cos());
        let d2 = ((x - cx).powi(2) + (z - cz).powi(2)) / (spread * spread);
        height * (-d2).exp()
    };
    -36. + 0.026 * out
        + swell * (9. + 0.019 * out)
        + 0.085 * out.min(1500.) * n(620., 33)
        + (18. + 0.02 * out) * n(230., 34)
        + 9. * n(70., 35)
        // Notches and towers along the brink, fading into the hills.
        + (26. * n(85., 36) + 11. * n(24., 37)) * (1. - smooth(out / 150.))
        + hill(-0.50, 830., 210., 40.)
        + hill(0.15, 1780., 520., 46.)
        + hill(0.62, 1150., 330., 34.)
}

/// Ground height anywhere, without trees.
pub fn height(seed: u32, x: f32, z: f32) -> f32 {
    let r = x.hypot(z);
    // The far slope always starts outside the playable square.
    if x.abs().max(z.abs()) <= EDGE {
        return lowland(seed, x, z);
    }
    let s = scarp(seed, x, z);
    if r <= s.foot {
        lowland(seed, x, z)
    } else if r >= s.top {
        upland(seed, x, z)
    } else {
        climb(seed, x / r, z / r, s, (r - s.foot) / (s.top - s.foot))
    }
}

/// Height on the far slope at `t` from its foot to its top along a unit direction.
pub fn climb(seed: u32, dx: f32, dz: f32, s: Scarp, t: f32) -> f32 {
    let low = lowland(seed, dx * s.foot, dz * s.foot);
    let high = upland(seed, dx * s.top, dz * s.top);
    // Rock rises at once and keeps a few ledges. Hillsides ease in and out.
    let ledges = t + 0.035 * (t * 19. + 6. * field(dx * 520., dz * 520., 60., seed ^ 77)).sin();
    let rock = ledges * (1. - t) * t * 4. + t * (1. - (1. - t) * t * 4.);
    low + (high - low) * (smooth(t) * (1. - s.rock) + rock * s.rock)
}

/// Woodland cover in `[0, 1]`. Open ground is meadow.
pub fn cover(seed: u32, x: f32, z: f32) -> f32 {
    let r = x.hypot(z);
    let n = |scale, salt| field(x, z, scale, seed ^ salt) - 0.5;
    let ragged = 15. * n(37., 41) + 6. * n(11., 42);
    if x.abs().max(z.abs()) <= EDGE {
        let ahead = -z;
        // The stand on the right, the wooded gorge and a few groves behind the viewer.
        let right = smooth((x - 21. + 0.02 * ahead.max(0.) + 0.62 * ragged) / 17.)
            * smooth((ahead - 12. + 0.4 * ragged) / 16.);
        let below = gorge(bearing(x, z)) * smooth((ahead - brink(x) - 13. + ragged) / 16.);
        let groves = smooth((n(96., 43) + 0.0011 * (r - 210.)) * 9.) * smooth((r - 70.) / 50.);
        let groves = groves * (1. - smooth((ahead + 25.) / 40.));
        return right.max(below).max(groves);
    }
    let s = scarp(seed, x, z);
    // Bare rock, with trees keeping a few steps back from the brink.
    let bare = s.rock * smooth((r - s.foot + 4.) / 5.) * smooth((s.top + 5. - r) / 5.);
    // Long pastures follow the contours.
    let angle = bearing(x, z);
    let along = angle * 640.;
    let patch = field(along, r * 1.5 + 0.35 * along, 175., seed ^ 51) + 0.16 * n(48., 52);
    let far = smooth((r - s.top - 25.) / 60.);
    (1. - far * (1. - smooth((patch - 0.40) * 15.))) * (1. - bare)
}
