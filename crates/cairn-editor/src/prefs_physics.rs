//! Unity-style Project Physics Settings (`PhysicsPrefs`) for the Cairn editor.
//!
//! Stores project-wide simulation defaults—gravity, fixed-timestep frequency,
//! solver budgets, default surface properties, named collision layers, and a
//! symmetric collision matrix—with `serde(default)` forward/backward compatibility.

use serde::{Deserialize, Serialize};

/// Default gravity vector in meters per second squared (Y-up).
pub const DEFAULT_GRAVITY: [f32; 3] = [0.0, -9.81, 0.0];
/// Minimum supported gravity component magnitude (m/s^2).
pub const MIN_GRAVITY: f32 = -1000.0;
/// Maximum supported gravity component magnitude (m/s^2).
pub const MAX_GRAVITY: f32 = 1000.0;

/// Default fixed physics tick frequency in Hz.
pub const DEFAULT_FIXED_TIMESTEP_HZ: u32 = 60;
/// Minimum allowed fixed physics tick frequency in Hz.
pub const MIN_FIXED_TIMESTEP_HZ: u32 = 1;
/// Maximum allowed fixed physics tick frequency in Hz.
pub const MAX_FIXED_TIMESTEP_HZ: u32 = 1000;

/// Minimum allowed physics substeps per frame.
pub const MIN_MAX_SUBSTEPS: u32 = 1;
/// Maximum allowed physics substeps per frame.
pub const MAX_MAX_SUBSTEPS: u32 = 64;

/// Minimum allowed constraint solver iterations.
pub const MIN_SOLVER_ITERATIONS: u32 = 1;
/// Maximum allowed constraint solver iterations.
pub const MAX_SOLVER_ITERATIONS: u32 = 128;

/// Maximum configurable physics worker threads (`0` means automatic).
pub const MAX_PARALLEL_THREADS: usize = 256;

/// Maximum allowed linear/angular sleep threshold.
pub const MAX_SLEEP_THRESHOLD: f32 = 10.0;

/// Maximum number of collision layers supported in the layer matrix.
pub const MAX_COLLISION_LAYERS: usize = 32;

/// Default Unity-style collision layer names.
pub const DEFAULT_LAYER_NAMES: [&str; 8] = [
    "Default",
    "Static",
    "Player",
    "Enemy",
    "Projectile",
    "Trigger",
    "Water",
    "UI",
];

/// Serializable project-wide physics preferences matching Unity's Project Settings -> Physics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsPrefs {
    /// Constant world-space gravitational acceleration `[x, y, z]` in m/s^2.
    pub gravity: [f32; 3],
    /// Fixed simulation step rate in Hertz (e.g., `60` => `1/60` s per step).
    pub fixed_timestep_hz: u32,
    /// Maximum fixed substeps executed per rendered frame to prevent spiral-of-death.
    pub max_substeps: u32,
    /// Number of velocity/constraint solver iterations per fixed substep.
    pub solver_iterations: u32,
    /// Worker thread count for parallel physics islands (`0` = automatic).
    pub parallel_threads: usize,
    /// Default Coulomb friction coefficient in `[0.0, 1.0]`.
    pub default_friction: f32,
    /// Default restitution (bounciness) coefficient in `[0.0, 1.0]`.
    pub default_restitution: f32,
    /// Minimum energy/speed threshold below which bodies may enter sleep.
    pub sleep_threshold: f32,
    /// Human-readable names for each collision layer index.
    pub layer_names: Vec<String>,
    /// Flattened `N x N` symmetric collision enablement matrix where `N = layer_names.len()`.
    pub collision_matrix: Vec<bool>,
}

impl Default for PhysicsPrefs {
    fn default() -> Self {
        let layer_names: Vec<String> = DEFAULT_LAYER_NAMES
            .iter()
            .map(|&name| name.to_owned())
            .collect();
        let layer_count = layer_names.len();
        Self {
            gravity: DEFAULT_GRAVITY,
            fixed_timestep_hz: DEFAULT_FIXED_TIMESTEP_HZ,
            max_substeps: 8,
            solver_iterations: 6,
            parallel_threads: 0,
            default_friction: 0.6,
            default_restitution: 0.0,
            sleep_threshold: 0.005,
            layer_names,
            collision_matrix: vec![true; layer_count * layer_count],
        }
    }
}

impl PhysicsPrefs {
    /// Create a new [`PhysicsPrefs`] populated with default values.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Restore all fields to their [`Default`] values.
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }

    /// Return the number of configured collision layers.
    #[must_use]
    pub fn layer_count(&self) -> usize {
        self.layer_names.len()
    }

    /// Look up a collision layer index by exact name.
    #[must_use]
    pub fn layer_index(&self, name: &str) -> Option<usize> {
        self.layer_names.iter().position(|layer| layer == name)
    }

    /// Return `true` if layers `a` and `b` are configured to collide.
    ///
    /// Returns `false` if either index is out of bounds or the matrix entry is missing.
    #[must_use]
    pub fn can_collide(&self, a: usize, b: usize) -> bool {
        let n = self.layer_names.len();
        if a >= n || b >= n {
            return false;
        }
        let Some(ab) = a.checked_mul(n).and_then(|row| row.checked_add(b)) else {
            return false;
        };
        let Some(ba) = b.checked_mul(n).and_then(|row| row.checked_add(a)) else {
            return false;
        };
        self.collision_matrix.get(ab).copied().unwrap_or(false)
            && self.collision_matrix.get(ba).copied().unwrap_or(false)
    }

    /// Enable or disable collision between layers `a` and `b` symmetrically.
    ///
    /// Out-of-bounds layer indices are ignored. If the matrix length does not match
    /// `layer_names.len().pow(2)`, it is resized before updating.
    pub fn set_layer_collision(&mut self, a: usize, b: usize, enabled: bool) {
        let n = self.layer_names.len();
        if a >= n || b >= n {
            return;
        }
        let Some(expected_len) = n.checked_mul(n) else {
            return;
        };
        if self.collision_matrix.len() != expected_len {
            self.collision_matrix.resize(expected_len, true);
        }
        self.collision_matrix[a * n + b] = enabled;
        self.collision_matrix[b * n + a] = enabled;
    }

    /// Compute the fixed simulation delta time in seconds (`1.0 / fixed_timestep_hz`).
    ///
    /// Falls back to `1.0 / DEFAULT_FIXED_TIMESTEP_HZ` if `fixed_timestep_hz == 0`.
    #[must_use]
    pub fn fixed_dt(&self) -> f32 {
        let hz = if self.fixed_timestep_hz == 0 {
            DEFAULT_FIXED_TIMESTEP_HZ
        } else {
            self.fixed_timestep_hz
        };
        1.0 / hz as f32
    }

    /// Sanitize all numeric ranges, layer names, and collision matrix dimensions/symmetry.
    pub fn validate(&mut self) {
        let defaults = Self::default();

        for (component, fallback) in self.gravity.iter_mut().zip(defaults.gravity) {
            *component = sanitize_f32(*component, MIN_GRAVITY, MAX_GRAVITY, fallback);
        }

        self.fixed_timestep_hz = self
            .fixed_timestep_hz
            .clamp(MIN_FIXED_TIMESTEP_HZ, MAX_FIXED_TIMESTEP_HZ);
        self.max_substeps = self.max_substeps.clamp(MIN_MAX_SUBSTEPS, MAX_MAX_SUBSTEPS);
        self.solver_iterations = self
            .solver_iterations
            .clamp(MIN_SOLVER_ITERATIONS, MAX_SOLVER_ITERATIONS);
        self.parallel_threads = self.parallel_threads.min(MAX_PARALLEL_THREADS);

        self.default_friction =
            sanitize_f32(self.default_friction, 0.0, 1.0, defaults.default_friction);
        self.default_restitution = sanitize_f32(
            self.default_restitution,
            0.0,
            1.0,
            defaults.default_restitution,
        );
        self.sleep_threshold = sanitize_f32(
            self.sleep_threshold,
            0.0,
            MAX_SLEEP_THRESHOLD,
            defaults.sleep_threshold,
        );

        if self.layer_names.is_empty() {
            self.layer_names = defaults.layer_names;
        } else if self.layer_names.len() > MAX_COLLISION_LAYERS {
            self.layer_names.truncate(MAX_COLLISION_LAYERS);
        }

        for (idx, name) in self.layer_names.iter_mut().enumerate() {
            if name.trim().is_empty() {
                *name = format!("Layer {idx}");
            }
        }

        let n = self.layer_names.len();
        let expected_len = n * n;
        if self.collision_matrix.len() != expected_len {
            self.collision_matrix.resize(expected_len, true);
        }

        for a in 0..n {
            for b in (a + 1)..n {
                let combined = self.collision_matrix[a * n + b] && self.collision_matrix[b * n + a];
                self.collision_matrix[a * n + b] = combined;
                self.collision_matrix[b * n + a] = combined;
            }
        }
    }
}

fn sanitize_f32(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_has_eight_layers_and_valid_simulation_settings() {
        let prefs = PhysicsPrefs::default();

        assert_eq!(prefs.gravity, [0.0, -9.81, 0.0]);
        assert_eq!(prefs.fixed_timestep_hz, 60);
        assert_eq!(prefs.max_substeps, 8);
        assert_eq!(prefs.solver_iterations, 6);
        assert_eq!(prefs.parallel_threads, 0);
        assert!((prefs.default_friction - 0.6).abs() < 1e-6);
        assert!((prefs.default_restitution - 0.0).abs() < 1e-6);
        assert!((prefs.sleep_threshold - 0.005).abs() < 1e-6);

        assert_eq!(
            prefs.layer_names,
            vec![
                "Default",
                "Static",
                "Player",
                "Enemy",
                "Projectile",
                "Trigger",
                "Water",
                "UI",
            ]
        );
        assert_eq!(prefs.layer_count(), 8);
        assert_eq!(prefs.collision_matrix.len(), 64);
        assert!(prefs.collision_matrix.iter().all(|&enabled| enabled));

        for a in 0..prefs.layer_count() {
            for b in 0..prefs.layer_count() {
                assert!(prefs.can_collide(a, b));
            }
        }
    }

    #[test]
    fn set_layer_collision_updates_symmetrically_and_handles_oob() {
        let mut prefs = PhysicsPrefs::default();
        let player = prefs.layer_index("Player").expect("Player layer exists");
        let projectile = prefs
            .layer_index("Projectile")
            .expect("Projectile layer exists");
        let ui = prefs.layer_index("UI").expect("UI layer exists");

        prefs.set_layer_collision(player, projectile, false);
        assert!(!prefs.can_collide(player, projectile));
        assert!(!prefs.can_collide(projectile, player));

        // Self-collision toggle works independently.
        prefs.set_layer_collision(ui, ui, false);
        assert!(!prefs.can_collide(ui, ui));

        // Re-enabling restores collision in both directions.
        prefs.set_layer_collision(projectile, player, true);
        assert!(prefs.can_collide(player, projectile));
        assert!(prefs.can_collide(projectile, player));

        // Out-of-bounds indices are safe no-ops / false.
        prefs.set_layer_collision(99, 0, false);
        prefs.set_layer_collision(0, 99, false);
        assert!(!prefs.can_collide(99, 0));
        assert!(!prefs.can_collide(0, 99));
        assert!(!prefs.can_collide(99, 99));
    }

    #[test]
    fn fixed_dt_computes_seconds_per_step_and_guards_zero() {
        let mut prefs = PhysicsPrefs::default();
        assert!((prefs.fixed_dt() - (1.0 / 60.0)).abs() < 1e-6);

        prefs.fixed_timestep_hz = 120;
        assert!((prefs.fixed_dt() - (1.0 / 120.0)).abs() < 1e-6);

        prefs.fixed_timestep_hz = 0;
        assert!((prefs.fixed_dt() - (1.0 / 60.0)).abs() < 1e-6);
    }

    #[test]
    fn validate_sanitizes_numbers_layers_and_matrix_symmetry() {
        let mut prefs = PhysicsPrefs {
            gravity: [f32::NAN, -5000.0, f32::INFINITY],
            fixed_timestep_hz: 0,
            max_substeps: 0,
            solver_iterations: 999,
            parallel_threads: 1024,
            default_friction: -0.5,
            default_restitution: f32::NAN,
            sleep_threshold: 50.0,
            layer_names: vec!["Default".to_owned(), "  ".to_owned(), "Enemy".to_owned()],
            collision_matrix: vec![true, false, true, true, true, true], // truncated & asymmetric
        };

        prefs.validate();

        assert_eq!(prefs.gravity, [0.0, MIN_GRAVITY, 0.0]);
        assert_eq!(prefs.fixed_timestep_hz, MIN_FIXED_TIMESTEP_HZ);
        assert_eq!(prefs.max_substeps, MIN_MAX_SUBSTEPS);
        assert_eq!(prefs.solver_iterations, MAX_SOLVER_ITERATIONS);
        assert_eq!(prefs.parallel_threads, MAX_PARALLEL_THREADS);
        assert_eq!(prefs.default_friction, 0.0);
        assert_eq!(prefs.default_restitution, 0.0);
        assert_eq!(prefs.sleep_threshold, MAX_SLEEP_THRESHOLD);
        assert_eq!(prefs.layer_names, vec!["Default", "Layer 1", "Enemy"]);
        assert_eq!(prefs.collision_matrix.len(), 9);
        assert!(!prefs.can_collide(0, 1));
        assert!(!prefs.can_collide(1, 0));
    }

    #[test]
    fn validate_restores_default_layers_when_empty_and_truncates_excess() {
        let mut empty_layers = PhysicsPrefs {
            layer_names: Vec::new(),
            collision_matrix: Vec::new(),
            ..PhysicsPrefs::default()
        };
        empty_layers.validate();
        assert_eq!(empty_layers.layer_count(), 8);
        assert_eq!(empty_layers.collision_matrix.len(), 64);

        let mut too_many = PhysicsPrefs {
            layer_names: (0..40).map(|i| format!("L{i}")).collect(),
            collision_matrix: Vec::new(),
            ..PhysicsPrefs::default()
        };
        too_many.validate();
        assert_eq!(too_many.layer_count(), MAX_COLLISION_LAYERS);
        assert_eq!(
            too_many.collision_matrix.len(),
            MAX_COLLISION_LAYERS * MAX_COLLISION_LAYERS
        );
    }

    #[test]
    fn serde_roundtrip_and_partial_deserialization_use_defaults() {
        let mut prefs = PhysicsPrefs {
            gravity: [0.0, -15.0, 0.0],
            ..Default::default()
        };
        prefs.set_layer_collision(2, 5, false);

        let json = serde_json::to_string(&prefs).expect("serialize PhysicsPrefs");
        let decoded: PhysicsPrefs = serde_json::from_str(&json).expect("deserialize PhysicsPrefs");
        assert_eq!(decoded, prefs);

        let partial: PhysicsPrefs =
            serde_json::from_str(r#"{"gravity":[0.0,-20.0,0.0],"solver_iterations":10}"#)
                .expect("deserialize partial PhysicsPrefs");
        assert_eq!(partial.gravity, [0.0, -20.0, 0.0]);
        assert_eq!(partial.solver_iterations, 10);
        assert_eq!(partial.fixed_timestep_hz, DEFAULT_FIXED_TIMESTEP_HZ);
        assert_eq!(partial.layer_count(), 8);
        assert_eq!(partial.collision_matrix.len(), 64);
    }
}
