//! Optional compute kernels written in Blood (<https://blood-lang.org>).
//!
//! `scripts/build-blood.ps1` (or `.sh`) compiles `crates/cairn-blood/blood` into
//! `cairn_blood.dll` / `libcairn_blood.so` / `libcairn_blood.dylib`. When that
//! library sits next to the running executable, [`kernels`] returns it and the
//! engine uses it. Without it, on an unsupported CPU, or when a call is refused,
//! callers run their own Rust code, so Blood is never required to build or play.
//!
//! Set `CAIRN_BLOOD=off` to ignore the library, or `CAIRN_BLOOD=require` to panic
//! when it cannot be used, so that parity tests cannot pass by skipping.

use std::path::PathBuf;
use std::sync::OnceLock;

use libloading::Library;

/// Must equal `cairn_blood_abi_version` in `blood/abi.blood`.
const ABI_VERSION: i32 = 1;

/// Extra particles the fluid kernel may read past the end of each block.
const FLUID_PADDING: usize = 8;

type AbiVersion = unsafe extern "C" fn() -> i32;
type TerrainHeights = unsafe extern "C" fn(u64, i32, i32, u32, *mut i32, usize) -> i32;
type HalveRgba8 = unsafe extern "C" fn(
    *const u8,
    usize,
    u32,
    u32,
    *const f32,
    usize,
    *const f32,
    usize,
    *const u8,
    usize,
    *mut u8,
    usize,
) -> i32;
type NormalMap =
    unsafe extern "C" fn(*const f32, usize, u32, u32, u32, f32, f32, *mut u8, usize) -> i32;
type SphSolve = unsafe extern "C" fn(
    *const f32,
    usize,
    *const f32,
    usize,
    *mut f32,
    usize,
    *mut f32,
    usize,
    *mut u32,
    usize,
) -> i32;

/// Lookup tables that let the mipmap kernel share the caller's sRGB curve.
#[derive(Debug, Clone)]
pub struct SrgbTables {
    decode: Vec<f32>,
    limits: Vec<f32>,
    guess: Vec<u8>,
}

impl SrgbTables {
    const BUCKETS: usize = 4096;

    /// Tabulates `decode` (byte to linear light) and `encode` (linear light in
    /// `0..=1` to byte). `encode` must not decrease.
    #[must_use]
    pub fn new(decode: impl Fn(u8) -> f32, encode: impl Fn(f32) -> u8) -> Self {
        // Smallest float encoding to at least `byte`. Non-negative floats sort
        // like their bit patterns, so bisecting the bits visits every value.
        let limit = |byte: u8| {
            let (mut low, mut high) = (0_u32, 1.0_f32.to_bits());
            while low < high {
                let middle = low + (high - low) / 2;
                if encode(f32::from_bits(middle)) >= byte {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            f32::from_bits(low)
        };
        Self {
            decode: (0..=255).map(decode).collect(),
            limits: (0..=255).map(limit).collect(),
            guess: (0..=Self::BUCKETS)
                .map(|bucket| encode(bucket as f32 / Self::BUCKETS as f32))
                .collect(),
        }
    }
}

/// Constants of one smoothed-particle fluid step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidParams {
    pub smoothing_radius: f32,
    pub particle_mass: f32,
    pub rest_density: f32,
    pub gas_constant: f32,
    pub viscosity: f32,
    pub gravity: [f32; 3],
    pub poly6: f32,
    pub spiky_gradient: f32,
    pub viscosity_laplacian: f32,
}

/// Functions of a loaded Blood library. Each returns `false` or `None` when the
/// library refuses the input; the caller then has to compute the result itself.
pub struct Kernels {
    terrain_heights: TerrainHeights,
    halve_rgba8: HalveRgba8,
    normal_map: NormalMap,
    sph_solve: SphSolve,
}

/// The Blood library beside the executable, loaded on first use.
#[must_use]
pub fn kernels() -> Option<&'static Kernels> {
    static KERNELS: OnceLock<Option<Kernels>> = OnceLock::new();
    KERNELS
        .get_or_init(|| {
            let mode = std::env::var("CAIRN_BLOOD").unwrap_or_default();
            if mode == "off" {
                return None;
            }
            let kernels = Kernels::load();
            assert!(
                mode != "require" || kernels.is_some(),
                "CAIRN_BLOOD=require, but {:?} cannot be used",
                library_path()
            );
            kernels
        })
        .as_ref()
}

/// Absolute path the library is loaded from. Only the program's own directory
/// is considered, never the working directory or a search path.
#[must_use]
pub fn library_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?;
    // Cargo puts tests and examples below the engine binaries: in `deps` or
    // `examples`, or since 1.100 in `build/<crate>/<hash>/out`.
    if dir.ends_with("deps") || dir.ends_with("examples") {
        dir = dir.parent()?;
    } else if dir.ends_with("out")
        && let Some(build) = dir.ancestors().nth(3)
        && build.ends_with("build")
    {
        dir = build.parent()?;
    }
    Some(dir.join(libloading::library_filename("cairn_blood")))
}

/// Blood targets x86-64-v3 by default; calling it on an older CPU would crash.
fn cpu_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
            && std::arch::is_x86_feature_detected!("f16c")
            && std::arch::is_x86_feature_detected!("bmi1")
            && std::arch::is_x86_feature_detected!("bmi2")
            && std::arch::is_x86_feature_detected!("lzcnt")
            && std::arch::is_x86_feature_detected!("movbe")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        cfg!(all(target_arch = "aarch64", target_os = "macos"))
    }
}

impl Kernels {
    fn load() -> Option<Self> {
        let path = library_path().filter(|path| path.is_file())?;
        if !cpu_supported() {
            return None;
        }
        // SAFETY: the library ships with the engine, comes from its own directory
        // and runs no code on load beyond the Blood runtime's initialization.
        let library = unsafe { Library::new(path) }.ok()?;
        // SAFETY: matching ABI versions guarantee these signatures; the version
        // function itself never changes. The pointers stay valid because the
        // library is leaked below.
        let kernels = unsafe {
            let version = *library
                .get::<AbiVersion>(b"cairn_blood_abi_version\0")
                .ok()?;
            if version() != ABI_VERSION {
                return None;
            }
            Self {
                terrain_heights: *library.get(b"cairn_blood_terrain_heights\0").ok()?,
                halve_rgba8: *library.get(b"cairn_blood_halve_rgba8\0").ok()?,
                normal_map: *library.get(b"cairn_blood_normal_map\0").ok()?,
                sph_solve: *library.get(b"cairn_blood_sph_solve\0").ok()?,
            }
        };
        std::mem::forget(library);
        Some(kernels)
    }

    /// Writes voxel terrain heights for columns `origin[0]..` by `origin[1]..`,
    /// `width` columns per row.
    #[must_use]
    pub fn terrain_heights(
        &self,
        seed: u64,
        origin: [i32; 2],
        width: u32,
        out: &mut [i32],
    ) -> bool {
        // SAFETY: `out` is an exclusive slice passed with its length.
        1 == unsafe {
            (self.terrain_heights)(
                seed,
                origin[0],
                origin[1],
                width,
                out.as_mut_ptr(),
                out.len(),
            )
        }
    }

    /// Next mip level of an RGBA8 image with even sides. Without `srgb` the
    /// color channels are averaged as stored.
    #[must_use]
    pub fn halve_rgba8(
        &self,
        source: &[u8],
        size: [u32; 2],
        srgb: Option<&SrgbTables>,
    ) -> Option<Vec<u8>> {
        let mut out = vec![0; source.len() / 4];
        let (decode, limits, guess): (&[f32], &[f32], &[u8]) = match srgb {
            Some(tables) => (&tables.decode, &tables.limits, &tables.guess),
            None => (&[], &[], &[]),
        };
        // SAFETY: every slice is passed with its length; `out` is a new buffer.
        let status = unsafe {
            (self.halve_rgba8)(
                source.as_ptr(),
                source.len(),
                size[0],
                size[1],
                decode.as_ptr(),
                decode.len(),
                limits.as_ptr(),
                limits.len(),
                guess.as_ptr(),
                guess.len(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        (status == 1).then_some(out)
    }

    /// RGBA8 tangent-space normals of a height map, from a Sobel or `scharr`
    /// filter. `slope` holds the signed X and Y scales.
    #[must_use]
    pub fn normal_map(
        &self,
        heights: &[f32],
        width: u32,
        scharr: bool,
        repeat: bool,
        slope: [f32; 2],
    ) -> Option<Vec<u8>> {
        let mut out = vec![0; heights.len().checked_mul(4)?];
        // SAFETY: both slices are passed with their lengths and do not overlap.
        let status = unsafe {
            (self.normal_map)(
                heights.as_ptr(),
                heights.len(),
                width,
                u32::from(scharr),
                u32::from(repeat),
                slope[0],
                slope[1],
                out.as_mut_ptr(),
                out.len(),
            )
        };
        (status == 1).then_some(out)
    }

    /// Solves density, pressure and forces of a fluid.
    ///
    /// `state` holds six blocks of n values: position x, y, z and velocity x, y,
    /// z. The result holds five: density, pressure and force x, y, z.
    #[must_use]
    pub fn sph_solve(&self, params: &FluidParams, state: &[f32]) -> Option<Vec<f32>> {
        let count = state.len() / 6;
        let params = [
            params.smoothing_radius,
            params.particle_mass,
            params.rest_density,
            params.gas_constant,
            params.viscosity,
            params.gravity[0],
            params.gravity[1],
            params.gravity[2],
            params.poly6,
            params.spiky_gradient,
            params.viscosity_laplacian,
        ];
        let mut out = vec![0.0; 5 * count];
        let mut work = vec![0.0; 8 * (count + FLUID_PADDING)];
        // Two entries per particle, then room for about two grid cells each.
        let mut index = vec![0; 4 * count + 65];
        // SAFETY: every slice is passed with its length and none overlap.
        let status = unsafe {
            (self.sph_solve)(
                params.as_ptr(),
                params.len(),
                state.as_ptr(),
                state.len(),
                out.as_mut_ptr(),
                out.len(),
                work.as_mut_ptr(),
                work.len(),
                index.as_mut_ptr(),
                index.len(),
            )
        };
        (status == 1).then_some(out)
    }
}
