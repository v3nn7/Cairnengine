//! **Cairn Engine Rust Scripting SDK** (`cairn-sdk`).
//!
//! Zero-dependency SDK providing the C-ABI types, math helpers, input masks,
//! and macros needed to write hot-reloadable Rust `cdylib` scripts inside
//! Cairn Editor's **`Code`** tab.
//!
//! # Example
//! ```no_run
//! use cairn_sdk::prelude::*;
//!
//! #[unsafe(no_mangle)]
//! pub extern "C" fn cairn_on_start(entity_id: u64) {
//!     let _ = entity_id;
//! }
//!
//! #[unsafe(no_mangle)]
//! pub extern "C" fn cairn_on_update(ctx: ScriptTickContext) -> ScriptTransformDelta {
//!     let mut delta = ScriptTransformDelta::default();
//!     delta.rotate_deg(Vec3::new(0.0, ctx.dt * 45.0, 0.0));
//!     delta
//! }
//! ```

use std::ops::{Add, Mul, Sub};

/// Bumped whenever the C-ABI layout between engine and script `cdylib` modules changes.
/// Must match `cairn_script_core::scripting::CAIRN_SCRIPT_ABI_VERSION`.
pub const CAIRN_SCRIPT_ABI_VERSION: u32 = 1;

// Input key bitmask constants for `InputState::keys_down`.
pub const KEY_W: u64 = 1 << 0;
pub const KEY_A: u64 = 1 << 1;
pub const KEY_S: u64 = 1 << 2;
pub const KEY_D: u64 = 1 << 3;
pub const KEY_Q: u64 = 1 << 4;
pub const KEY_E: u64 = 1 << 5;
pub const KEY_SPACE: u64 = 1 << 6;
pub const KEY_SHIFT: u64 = 1 << 7;
pub const KEY_CTRL: u64 = 1 << 8;
pub const KEY_UP: u64 = 1 << 9;
pub const KEY_DOWN: u64 = 1 << 10;
pub const KEY_LEFT: u64 = 1 << 11;
pub const KEY_RIGHT: u64 = 1 << 12;
pub const KEY_F: u64 = 1 << 13;

/// Lightweight C-ABI-compatible 3D vector.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const ONE: Self = Self {
        x: 1.0,
        y: 1.0,
        z: 1.0,
    };
    pub const X: Self = Self {
        x: 1.0,
        y: 0.0,
        z: 0.0,
    };
    pub const Y: Self = Self {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    pub const Z: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub const fn splat(v: f32) -> Self {
        Self { x: v, y: v, z: v }
    }

    #[inline]
    pub fn from_array(a: [f32; 3]) -> Self {
        Self {
            x: a[0],
            y: a[1],
            z: a[2],
        }
    }

    #[inline]
    pub fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    #[inline]
    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    #[inline]
    pub fn cross(self, rhs: Self) -> Self {
        Self {
            x: self.y * rhs.z - self.z * rhs.y,
            y: self.z * rhs.x - self.x * rhs.z,
            z: self.x * rhs.y - self.y * rhs.x,
        }
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline]
    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-6 {
            self * (1.0 / len)
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        self + (other - self) * t
    }
}

impl Add for Vec3 {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

impl From<[f32; 3]> for Vec3 {
    #[inline]
    fn from(a: [f32; 3]) -> Self {
        Self::from_array(a)
    }
}

impl From<Vec3> for [f32; 3] {
    #[inline]
    fn from(v: Vec3) -> Self {
        v.to_array()
    }
}

/// C-ABI input snapshot (keyboard bitmask + mouse delta) for scripts.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct InputState {
    pub keys_down: u64,
    pub mouse_delta: [f32; 2],
}

impl InputState {
    #[inline]
    pub const fn is_key_down(&self, key_mask: u64) -> bool {
        (self.keys_down & key_mask) != 0
    }

    /// Returns normalized `(right, forward)` movement axes from WASD or Arrow keys.
    #[inline]
    pub fn move_axis_xz(&self) -> (f32, f32) {
        let mut x = 0.0_f32;
        let mut z = 0.0_f32;
        if self.is_key_down(KEY_D) || self.is_key_down(KEY_RIGHT) {
            x += 1.0;
        }
        if self.is_key_down(KEY_A) || self.is_key_down(KEY_LEFT) {
            x -= 1.0;
        }
        if self.is_key_down(KEY_W) || self.is_key_down(KEY_UP) {
            z += 1.0;
        }
        if self.is_key_down(KEY_S) || self.is_key_down(KEY_DOWN) {
            z -= 1.0;
        }
        (x, z)
    }
}

/// C-ABI snapshot passed to native script modules on each update tick.
/// Layout matches `cairn_script_core::scripting::ScriptTickContext` exactly.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptTickContext {
    pub abi_version: u32,
    pub entity_id: u64,
    pub dt: f32,
    pub elapsed: f32,
    pub position: [f32; 3],
    pub rotation_deg: [f32; 3],
    pub scale: [f32; 3],
}

impl ScriptTickContext {
    #[inline]
    pub fn is_compatible(&self) -> bool {
        self.abi_version == CAIRN_SCRIPT_ABI_VERSION
    }

    #[inline]
    pub fn pos(&self) -> Vec3 {
        Vec3::from_array(self.position)
    }

    #[inline]
    pub fn rot_deg(&self) -> Vec3 {
        Vec3::from_array(self.rotation_deg)
    }

    #[inline]
    pub fn scale_vec(&self) -> Vec3 {
        Vec3::from_array(self.scale)
    }
}

/// C-ABI output returned by native script modules to mutate entity transform cleanly.
/// Layout matches `cairn_script_core::scripting::ScriptTransformDelta` exactly.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ScriptTransformDelta {
    pub position_offset: [f32; 3],
    pub rotation_offset_deg: [f32; 3],
    pub scale_mul: [f32; 3],
}

impl Default for ScriptTransformDelta {
    fn default() -> Self {
        Self {
            position_offset: [0.0; 3],
            rotation_offset_deg: [0.0; 3],
            scale_mul: [1.0; 3],
        }
    }
}

impl ScriptTransformDelta {
    /// Adds a world-space translation offset.
    #[inline]
    pub fn translate(&mut self, offset: Vec3) -> &mut Self {
        self.position_offset[0] += offset.x;
        self.position_offset[1] += offset.y;
        self.position_offset[2] += offset.z;
        self
    }

    /// Adds a Euler rotation offset in degrees.
    #[inline]
    pub fn rotate_deg(&mut self, deg: Vec3) -> &mut Self {
        self.rotation_offset_deg[0] += deg.x;
        self.rotation_offset_deg[1] += deg.y;
        self.rotation_offset_deg[2] += deg.z;
        self
    }

    /// Multiplies the entity's scale per axis.
    #[inline]
    pub fn scale_by(&mut self, factor: Vec3) -> &mut Self {
        self.scale_mul[0] *= factor.x;
        self.scale_mul[1] *= factor.y;
        self.scale_mul[2] *= factor.z;
        self
    }

    /// Convenience bobbing/floating oscillation helper along the Y axis.
    #[inline]
    pub fn bob_y(&mut self, elapsed: f32, dt: f32, speed: f32, amplitude: f32) -> &mut Self {
        self.position_offset[1] += (elapsed * speed).cos() * speed * amplitude * dt;
        self
    }
}

/// Function pointer table exported by a compiled Rust `cdylib` script module.
#[repr(C)]
pub struct ScriptVTable {
    pub abi_version: u32,
    pub on_start: Option<extern "C" fn(entity_id: u64)>,
    pub on_update: Option<extern "C" fn(ctx: ScriptTickContext) -> ScriptTransformDelta>,
    pub on_destroy: Option<extern "C" fn(entity_id: u64)>,
}

impl ScriptVTable {
    #[inline]
    pub fn is_compatible(&self) -> bool {
        self.abi_version == CAIRN_SCRIPT_ABI_VERSION
    }
}

/// Convenience macro to export a Cairn Engine script module's C-ABI entry points.
#[macro_export]
macro_rules! export_script {
    (start: $start:expr, update: $update:expr $(, destroy: $destroy:expr)? $(,)?) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn cairn_script_abi_version() -> u32 {
            $crate::CAIRN_SCRIPT_ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cairn_on_start(entity_id: u64) {
            let f: fn(u64) = $start;
            f(entity_id);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cairn_on_update(
            ctx: $crate::ScriptTickContext,
        ) -> $crate::ScriptTransformDelta {
            let f: fn($crate::ScriptTickContext) -> $crate::ScriptTransformDelta = $update;
            f(ctx)
        }

        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn cairn_on_destroy(entity_id: u64) {
                let f: fn(u64) = $destroy;
                f(entity_id);
            }
        )?
    };
}

/// Ergonomic wildcard import for Cairn scripts: `use cairn_sdk::prelude::*;`.
pub mod prelude {
    pub use crate::{
        CAIRN_SCRIPT_ABI_VERSION, InputState, KEY_A, KEY_CTRL, KEY_D, KEY_DOWN, KEY_E, KEY_F,
        KEY_LEFT, KEY_Q, KEY_RIGHT, KEY_S, KEY_SHIFT, KEY_SPACE, KEY_UP, KEY_W, ScriptTickContext,
        ScriptTransformDelta, ScriptVTable, Vec3, export_script,
    };
}

#[cfg(test)]
mod tests {
    use super::prelude::*;

    #[test]
    fn vec3_operations_and_conversions() {
        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(4.0, -1.0, 2.0);
        assert_eq!((a + b).to_array(), [5.0, 1.0, 5.0]);
        assert_eq!((a - b).to_array(), [-3.0, 3.0, 1.0]);
        assert!((a.dot(b) - 8.0).abs() < 1e-6);
        assert_eq!(Vec3::X.cross(Vec3::Y), Vec3::Z);
        assert!((Vec3::new(3.0, 4.0, 0.0).length() - 5.0).abs() < 1e-6);
        assert!((Vec3::new(0.0, 5.0, 0.0).normalized().y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn transform_delta_builders_and_input_axes() {
        let mut delta = ScriptTransformDelta::default();
        delta
            .translate(Vec3::new(1.0, 2.0, 3.0))
            .rotate_deg(Vec3::new(0.0, 90.0, 0.0))
            .scale_by(Vec3::splat(2.0));
        assert_eq!(delta.position_offset, [1.0, 2.0, 3.0]);
        assert_eq!(delta.rotation_offset_deg, [0.0, 90.0, 0.0]);
        assert_eq!(delta.scale_mul, [2.0, 2.0, 2.0]);

        let input = InputState {
            keys_down: KEY_W | KEY_D,
            mouse_delta: [0.0, 0.0],
        };
        assert!(input.is_key_down(KEY_W));
        assert!(!input.is_key_down(KEY_S));
        assert_eq!(input.move_axis_xz(), (1.0, 1.0));
    }

    #[test]
    fn tick_context_layout_matches_abi_version() {
        let ctx = ScriptTickContext {
            abi_version: CAIRN_SCRIPT_ABI_VERSION,
            entity_id: 42,
            dt: 0.016,
            elapsed: 1.5,
            position: [1.0, 2.0, 3.0],
            rotation_deg: [0.0, 45.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        };
        assert!(ctx.is_compatible());
        assert_eq!(ctx.pos(), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(ctx.rot_deg(), Vec3::new(0.0, 45.0, 0.0));
    }
}
