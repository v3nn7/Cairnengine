// Shared by the sky and opaque geometry. Metres, +Y up, linear RGB.
// All names are prefixed so this can be concatenated with the material module.
override CA_MIST_BASE_M: f32 = 0.0;
override CA_MIST_HEIGHT_M: f32 = 13.0;
override CA_MIST_EXTINCTION: f32 = 0.0024;
override CA_MIST_RANGE_M: f32 = 1800.0;

const CA_RAYLEIGH = vec3f(5.8e-6, 13.5e-6, 33.1e-6);
const CA_AEROSOL = 1.6e-5;
const CA_HEIGHTS = vec2f(8000.0, 1200.0);
const CA_SUN_RADIUS = 0.00465;

struct CaAir {
    eye_y: f32,
    to_sun: vec3f,
    sun: vec3f,
    sky_light: vec3f,
    fill: vec3f,
    // Share of the ground mist that the scene keeps.
    mist: f32,
}

struct CaTransfer {
    transmittance: vec3f,
    inscatter: vec3f,
}

fn ca_unit(v: vec3f) -> vec3f {
    let sq = dot(v, v);
    return select(vec3f(0.0, -1.0, 0.0), v * inverseSqrt(max(sq, 1e-12)), sq > 1e-12);
}

// Approximate spherical air mass. Approaches H / mu at elevation and
// sqrt(pi * EarthRadius * H / 2) at grazing incidence. No horizon pole.
fn ca_columns(up: f32, height: f32) -> vec2f {
    let mu = clamp(up, 0.0, 1.0);
    let curvature = CA_HEIGHTS * (8.0 / (3.14159265 * 6360000.0));
    let path = (2.0 * CA_HEIGHTS) / (mu + sqrt(mu * mu + curvature));
    return path * exp(-max(height, 0.0) / CA_HEIGHTS);
}

fn ca_air(eye_y: f32, light_dir: vec3f, sun_rgb: vec3f, sky_rgb: vec3f, ambient: vec3f) -> CaAir {
    let s = ca_unit(-light_dir);
    let solar = max(sun_rgb, vec3f(0.0)) * smoothstep(-0.055, 0.05, s.y);
    // Cairn's sun already carries the ground-level tint. Only partly retain
    // that tint for the upper air, which sees the sun through a shorter path.
    let white = vec3f(dot(solar, vec3f(0.2126, 0.7152, 0.0722)));
    let sun_path = ca_columns(s.y, eye_y);
    let sun_tau = CA_RAYLEIGH * sun_path.x + CA_AEROSOL * sun_path.y;
    let upper = mix(white, solar, 0.35) * exp(-0.5 * sun_tau);
    let fill = max(0.75 * ambient + 0.8 * sky_rgb, vec3f(0.0));
    return CaAir(eye_y, s, solar, upper, fill, 1.0);
}

// Normalized Henyey-Greenstein. Positive g concentrates light toward the sun.
fn ca_hg(mu: f32, g: f32) -> f32 {
    let d = max(1.0 + g * g - 2.0 * g * mu, 1e-4);
    return (0.07957747 * (1.0 - g * g)) * inverseSqrt(d) / d;
}

// Mean of exp(-max(y - base, 0) / H) over a straight segment. Sort heights
// so even steep descending rays evaluate only nonpositive exponentials.
fn ca_mean_mist(y0: f32, y1: f32) -> f32 {
    let inv_h = 1.0 / max(CA_MIST_HEIGHT_M, 0.01);
    let low = (min(y0, y1) - CA_MIST_BASE_M) * inv_h;
    let high = (max(y0, y1) - CA_MIST_BASE_M) * inv_h;
    let x = max(high, 0.0) - max(low, 0.0);
    let phi = select((1.0 - exp(-x)) / max(x, 1e-6),
                     1.0 - 0.5 * x + x * x / 6.0, x < 0.005);
    let above = exp(-max(low, 0.0)) * phi;
    let below_fraction = clamp(-low / max(high - low, 1e-6), 0.0, 1.0);
    return mix(above, 1.0, below_fraction);
}

// Dry air behind a shallow layer of droplets. Each layer uses the analytic
// constant-source solution L_out = T * L_in + (1 - T) * source.
fn ca_transport(air: CaAir, ray: vec3f, distance_m: f32, visibility: f32, sky: bool) -> CaTransfer {
    let mu = clamp(dot(ray, air.to_sun), -1.0, 1.0);
    let visible = clamp(visibility, 0.0, 1.0);
    let extent = max(0.0, distance_m);
    // For local surfaces use densities at the segment midpoint. The full
    // atmospheric column is only needed on a miss, far beyond scene scale.
    var columns: vec2f;
    if (sky) {
        columns = ca_columns(ray.y, air.eye_y);
    } else {
        let mid_y = max(air.eye_y + 0.5 * ray.y * extent, 0.0);
        columns = extent * exp(-mid_y / CA_HEIGHTS);
    }
    let r = CA_RAYLEIGH * columns.x;
    let a = CA_AEROSOL * columns.y;
    let tau = r + a;
    let transmission = exp(-tau);
    let phase_r = 0.0596831 * (1.0 + mu * mu);
    let phase_a = ca_hg(mu, 0.76);
    let phase = (r * phase_r + 0.90 * a * phase_a) / max(tau, vec3f(1e-9));
    // Exposure calibration for Cairn's unit directional light, plus a diffuse
    // sky approximation for higher scattering orders.
    let dry_source = air.fill + 3.6 * air.sky_light * phase * visible;
    var haze = (1.0 - transmission) * dry_source;
    if (sky) {
        let ground = air.fill * vec3f(0.28, 0.31, 0.24);
        haze = mix(haze, ground, smoothstep(0.0, 0.22, -ray.y));
    }

    let d = min(extent, max(CA_MIST_RANGE_M, 0.0));
    let mist_tau = air.mist * max(CA_MIST_EXTINCTION, 0.0) * d * ca_mean_mist(air.eye_y, air.eye_y + ray.y * d);
    let mist_t = exp(-mist_tau);
    let mist_source = 0.97 * (air.fill + visible * air.sun * ca_hg(mu, 0.62));
    return CaTransfer(transmission * mist_t, haze * mist_t + (1.0 - mist_t) * mist_source);
}

fn ca_composite(path: CaTransfer, radiance: vec3f) -> vec3f {
    return path.inscatter + path.transmittance * radiance;
}

// Linear sky radiance, including the solar disc. ray and to_sun point away
// from the camera. pixel_angle is a one-pixel footprint in radians.
fn ca_sky(air: CaAir, ray: vec3f, pixel_angle: f32) -> vec3f {
    // Below the horizon the unseen ground terminates the local mist layer.
    let depth = max(air.eye_y - CA_MIST_BASE_M, 0.0) + max(CA_MIST_HEIGHT_M, 0.01);
    let range_m = min(max(CA_MIST_RANGE_M, 0.0), depth / max(-ray.y, 1e-6));
    let path = ca_transport(air, ray, range_m, 1.0, true);
    let radius = CA_SUN_RADIUS;
    let delta = length(ray - air.to_sun);
    let aa = max(0.5 * pixel_angle, 1e-5);
    let coverage = 1.0 - smoothstep(radius - aa, radius + aa, delta);
    let limb = 0.45 + 0.55 * sqrt(max(1.0 - delta * delta / (radius * radius), 0.0));
    let disc = 28.0 * coverage * limb * smoothstep(-aa, aa, ray.y);
    return ca_composite(path, air.sun * disc);
}
