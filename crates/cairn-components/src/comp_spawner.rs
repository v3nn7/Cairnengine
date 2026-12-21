//! Deterministic wave-based entity spawner component.
//!
//! [`SpawnerComponent`] manages ordered spawn waves, a maximum active-entity
//! cap, per-spawn and inter-wave cooldowns, and a self-contained SplitMix64
//! PRNG for deterministic radial (annulus) scatter placement in the XZ plane.

use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Default SplitMix64 seed used by [`SpawnerComponent::default`].
const DEFAULT_SEED: u64 = 0x517C_C1B7_2722_0A95;

/// Repetition behavior after all waves in a [`SpawnerComponent`] finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpawnerMode {
    /// Complete once all waves have finished spawning.
    #[default]
    Once,
    /// Wrap back to wave 0 after the final wave completes.
    Loop,
}

/// A single prefab entry inside a [`SpawnWave`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnEntry {
    /// Identifier of the prefab or entity archetype to spawn.
    pub prefab_id: String,
    /// Number of instances to spawn for this entry.
    pub count: u32,
    /// Per-spawn interval override in seconds. When `<= 0.0`, the spawner's
    /// base `cooldown_seconds` is used.
    pub interval: f32,
    /// Relative selection weight for external/custom wave tooling.
    pub weight: f32,
}

impl Default for SpawnEntry {
    fn default() -> Self {
        Self {
            prefab_id: String::new(),
            count: 1,
            interval: 0.0,
            weight: 1.0,
        }
    }
}

impl SpawnEntry {
    /// Creates a new spawn entry with default interval (`0.0`) and weight (`1.0`).
    pub fn new(prefab_id: impl Into<String>, count: u32) -> Self {
        Self {
            prefab_id: prefab_id.into(),
            count,
            interval: 0.0,
            weight: 1.0,
        }
    }

    /// Overrides the per-spawn interval for this entry (clamped to `>= 0.0`).
    pub fn with_interval(mut self, interval: f32) -> Self {
        self.interval = sanitize_non_negative(interval);
        self
    }

    /// Overrides the relative weight for this entry (clamped to `>= 0.0`).
    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = sanitize_non_negative(weight);
        self
    }
}

/// A named wave consisting of one or more [`SpawnEntry`] items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnWave {
    /// Human-readable wave label.
    pub name: String,
    /// Entries spawned sequentially within this wave.
    pub entries: Vec<SpawnEntry>,
    /// Delay in seconds before advancing to the next wave after this one finishes.
    pub delay_after_wave: f32,
}

impl Default for SpawnWave {
    fn default() -> Self {
        Self {
            name: String::from("Wave"),
            entries: Vec::new(),
            delay_after_wave: 0.0,
        }
    }
}

impl SpawnWave {
    /// Creates a new wave with the given label and entries.
    pub fn new(name: impl Into<String>, entries: Vec<SpawnEntry>) -> Self {
        Self {
            name: name.into(),
            entries,
            delay_after_wave: 0.0,
        }
    }

    /// Sets the delay in seconds after this wave completes (clamped to `>= 0.0`).
    pub fn with_delay_after(mut self, delay_seconds: f32) -> Self {
        self.delay_after_wave = sanitize_non_negative(delay_seconds);
        self
    }

    /// Returns the total number of entities scheduled in this wave.
    pub fn total_count(&self) -> u64 {
        self.entries.iter().map(|e| u64::from(e.count)).sum()
    }
}

/// Spawn command emitted by [`SpawnerComponent::tick`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpawnEvent {
    /// Prefab or archetype identifier to instantiate.
    pub prefab_id: String,
    /// Deterministic local XZ radial offset relative to the spawner origin.
    pub offset: Vec3,
    /// World-space spawn position (`origin + offset`).
    pub world_position: Vec3,
    /// Deterministic yaw angle in radians derived from the radial direction.
    pub yaw_radians: f32,
    /// Index of the wave that produced this spawn.
    pub wave_index: usize,
    /// Index of the entry within the wave that produced this spawn.
    pub entry_index: usize,
    /// Monotonically increasing sequence number for this spawner (starting at 1).
    pub spawn_sequence: u64,
}

/// Wave-based entity spawner component with cap, cooldown, and deterministic scatter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpawnerComponent {
    /// Whether this spawner actively advances cooldowns and emits spawn events.
    pub enabled: bool,
    /// Completion behavior after the final wave.
    pub mode: SpawnerMode,
    /// World-space origin around which entities are scattered.
    pub origin: Vec3,
    /// Ordered list of spawn waves.
    pub waves: Vec<SpawnWave>,
    /// Maximum number of concurrently active entities permitted (`0` blocks spawning).
    pub max_active: u32,
    /// Current number of active entities tracked by this spawner.
    pub active_count: u32,
    /// Base cooldown in seconds between consecutive spawns when an entry has no interval override.
    pub cooldown_seconds: f32,
    /// Remaining cooldown time in seconds until the next spawn may occur.
    pub cooldown_remaining: f32,
    /// Minimum radial scatter distance in the XZ plane.
    pub scatter_min_radius: f32,
    /// Maximum radial scatter distance in the XZ plane.
    pub scatter_max_radius: f32,
    /// Initial seed restored by [`Self::reset`].
    pub rng_seed: u64,
    /// Current SplitMix64 internal state (serialized for deterministic save/load).
    pub rng_state: u64,
    /// Index of the currently active wave.
    pub current_wave: usize,
    /// Index of the currently active entry inside `current_wave`.
    pub current_entry: usize,
    /// Number of entities already spawned from the current entry.
    pub spawned_in_entry: u32,
    /// Total number of entities emitted since creation or the last [`Self::reset`].
    pub total_spawned: u64,
    /// True when [`SpawnerMode::Once`] has finished all waves.
    pub completed: bool,
}

impl Default for SpawnerComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: SpawnerMode::Once,
            origin: Vec3::ZERO,
            waves: Vec::new(),
            max_active: 10,
            active_count: 0,
            cooldown_seconds: 1.0,
            cooldown_remaining: 0.0,
            scatter_min_radius: 0.0,
            scatter_max_radius: 3.0,
            rng_seed: DEFAULT_SEED,
            rng_state: DEFAULT_SEED,
            current_wave: 0,
            current_entry: 0,
            spawned_in_entry: 0,
            total_spawned: 0,
            completed: false,
        }
    }
}

impl SpawnerComponent {
    /// Creates a new spawner with the given waves, active cap, base cooldown,
    /// outer scatter radius, and deterministic RNG seed.
    pub fn new(
        waves: Vec<SpawnWave>,
        max_active: u32,
        cooldown_seconds: f32,
        scatter_max_radius: f32,
        seed: u64,
    ) -> Self {
        Self {
            waves,
            max_active,
            cooldown_seconds: sanitize_non_negative(cooldown_seconds),
            scatter_min_radius: 0.0,
            scatter_max_radius: sanitize_non_negative(scatter_max_radius),
            rng_seed: seed,
            rng_state: seed,
            ..Self::default()
        }
    }

    /// Sets the world-space origin of the spawner.
    pub fn with_origin(mut self, origin: Vec3) -> Self {
        self.origin = origin;
        self
    }

    /// Sets the inner and outer scatter radii (sanitizing negatives and swapping if reversed).
    pub fn with_scatter_annulus(mut self, min_radius: f32, max_radius: f32) -> Self {
        let a = sanitize_non_negative(min_radius);
        let b = sanitize_non_negative(max_radius);
        self.scatter_min_radius = a.min(b);
        self.scatter_max_radius = a.max(b);
        self
    }

    /// Sets the wave repetition mode.
    pub fn with_mode(mut self, mode: SpawnerMode) -> Self {
        self.mode = mode;
        self
    }

    /// Enables or disables the spawner.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Sets the initial cooldown remaining before the first spawn.
    pub fn with_initial_delay(mut self, delay_seconds: f32) -> Self {
        self.cooldown_remaining = sanitize_non_negative(delay_seconds);
        self
    }

    /// Appends a wave to the spawner and clears `completed` if it was previously finished.
    pub fn add_wave(&mut self, wave: SpawnWave) {
        self.waves.push(wave);
        if self.completed {
            self.completed = false;
        }
    }

    /// Returns how many additional active entities may be spawned before hitting `max_active`.
    pub fn remaining_capacity(&self) -> u32 {
        self.max_active.saturating_sub(self.active_count)
    }

    /// Returns true if the spawner is enabled, incomplete, has waves, and is below `max_active`.
    pub fn can_spawn(&self) -> bool {
        self.enabled
            && !self.completed
            && !self.waves.is_empty()
            && self.active_count < self.max_active
    }

    /// Returns true if all waves have finished (only reachable in [`SpawnerMode::Once`]).
    pub fn is_completed(&self) -> bool {
        self.completed
    }

    /// Decrements `active_count` by `count`, saturating at zero.
    pub fn notify_despawn(&mut self, count: u32) {
        self.active_count = self.active_count.saturating_sub(count);
    }

    /// Sets `active_count` explicitly (for syncing with an external world/ECS).
    pub fn set_active_count(&mut self, count: u32) {
        self.active_count = count;
    }

    /// Replaces the RNG seed and resets the current RNG state to match.
    pub fn reseed(&mut self, seed: u64) {
        self.rng_seed = seed;
        self.rng_state = seed;
    }

    /// Resets wave progress, cooldown, active count, spawn counter, and RNG state.
    pub fn reset(&mut self) {
        self.active_count = 0;
        self.cooldown_remaining = 0.0;
        self.current_wave = 0;
        self.current_entry = 0;
        self.spawned_in_entry = 0;
        self.total_spawned = 0;
        self.completed = false;
        self.rng_state = self.rng_seed;
    }

    /// Returns the total number of entities defined across all waves.
    pub fn total_planned_spawns(&self) -> u64 {
        self.waves.iter().map(SpawnWave::total_count).sum()
    }

    /// Returns the number of entities remaining in the current wave.
    pub fn remaining_in_current_wave(&self) -> u32 {
        let Some(wave) = self.waves.get(self.current_wave) else {
            return 0;
        };
        let mut remaining: u32 = 0;
        for (idx, entry) in wave.entries.iter().enumerate() {
            if idx < self.current_entry {
                continue;
            }
            if idx == self.current_entry {
                remaining =
                    remaining.saturating_add(entry.count.saturating_sub(self.spawned_in_entry));
            } else {
                remaining = remaining.saturating_add(entry.count);
            }
        }
        remaining
    }

    /// Produces the next deterministic uniform `f32` in `[0.0, 1.0)`.
    pub fn next_unit_f32(&mut self) -> f32 {
        let bits = splitmix64_next(&mut self.rng_state) >> 40;
        (bits as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Samples a deterministic, area-uniform point in the XZ scatter annulus.
    pub fn sample_radial_offset(&mut self) -> Vec3 {
        let r_min = sanitize_non_negative(self.scatter_min_radius);
        let r_max = sanitize_non_negative(self.scatter_max_radius).max(r_min);
        if r_max <= 0.0 {
            return Vec3::ZERO;
        }

        let u = self.next_unit_f32();
        let v = self.next_unit_f32();
        let r_min_sq = r_min * r_min;
        let r_max_sq = r_max * r_max;
        let radius = (r_min_sq + u * (r_max_sq - r_min_sq)).sqrt();
        let angle = v * TAU;
        Vec3::new(radius * angle.cos(), 0.0, radius * angle.sin())
    }

    /// Samples a deterministic, area-uniform 2D offset in the scatter annulus.
    pub fn sample_radial_offset_2d(&mut self) -> Vec2 {
        let v = self.sample_radial_offset();
        Vec2::new(v.x, v.z)
    }

    /// Advances the spawner by `dt` seconds and returns any emitted [`SpawnEvent`]s.
    ///
    /// - Negative or non-finite `dt` values are ignored safely.
    /// - While blocked by `max_active`, cooldown decays down to `0.0` so spawning
    ///   resumes immediately when capacity opens up.
    /// - Empty waves and zero-count entries are skipped without stalling.
    /// - Zero-cooldown looping configurations terminate safely after one pass per tick.
    pub fn tick(&mut self, dt: f32) -> Vec<SpawnEvent> {
        let mut events = Vec::new();
        if !self.enabled || self.completed || self.waves.is_empty() {
            return events;
        }

        let safe_dt = sanitize_non_negative(dt);
        self.cooldown_remaining -= safe_dt;
        if self.cooldown_remaining > 0.0 {
            return events;
        }

        // Track whether we already wrapped through all waves with no delay in this tick,
        // preventing an infinite loop for zero-cooldown Loop spawners.
        let mut wraps_this_tick: usize = 0;

        loop {
            if self.active_count >= self.max_active || self.completed {
                self.cooldown_remaining = 0.0;
                break;
            }

            if !self.advance_to_next_spawnable_entry() {
                break;
            }

            let wave_index = self.current_wave;
            let entry_index = self.current_entry;
            let (prefab_id, entry_interval, entry_count) = {
                let entry = &self.waves[wave_index].entries[entry_index];
                (
                    entry.prefab_id.clone(),
                    sanitize_non_negative(entry.interval),
                    entry.count,
                )
            };

            let offset = self.sample_radial_offset();
            let world_position = self.origin + offset;
            let yaw_radians = if offset.length_squared() > 0.0 {
                offset.z.atan2(offset.x)
            } else {
                0.0
            };

            self.active_count = self.active_count.saturating_add(1);
            self.total_spawned = self.total_spawned.saturating_add(1);
            self.spawned_in_entry = self.spawned_in_entry.saturating_add(1);

            events.push(SpawnEvent {
                prefab_id,
                offset,
                world_position,
                yaw_radians,
                wave_index,
                entry_index,
                spawn_sequence: self.total_spawned,
            });

            let mut next_delay = if entry_interval > 0.0 {
                entry_interval
            } else {
                sanitize_non_negative(self.cooldown_seconds)
            };

            let mut wrapped = false;
            if self.spawned_in_entry >= entry_count {
                self.spawned_in_entry = 0;
                self.current_entry += 1;

                if self.current_entry >= self.waves[wave_index].entries.len() {
                    let wave_delay = sanitize_non_negative(self.waves[wave_index].delay_after_wave);
                    self.current_entry = 0;
                    self.current_wave += 1;

                    if self.current_wave >= self.waves.len() {
                        match self.mode {
                            SpawnerMode::Once => {
                                self.completed = true;
                                self.cooldown_remaining = 0.0;
                                break;
                            }
                            SpawnerMode::Loop => {
                                self.current_wave = 0;
                                next_delay = wave_delay;
                                wrapped = true;
                                wraps_this_tick += 1;
                            }
                        }
                    } else if wave_delay > 0.0 {
                        next_delay = wave_delay;
                    }
                }
            }

            if next_delay > 0.0 {
                // Carry over any unused elapsed time within this tick so large dt steps
                // fire multiple spawns accurately.
                self.cooldown_remaining += next_delay;
                if self.cooldown_remaining > 0.0 {
                    break;
                }
            } else {
                self.cooldown_remaining = 0.0;
                if wrapped && wraps_this_tick >= 1 {
                    break;
                }
            }
        }

        events
    }

    /// Advances cursors past empty waves or zero-count entries.
    /// Returns `false` if no spawnable entry exists (or all waves completed).
    fn advance_to_next_spawnable_entry(&mut self) -> bool {
        let wave_len = self.waves.len();
        if wave_len == 0 {
            self.completed = true;
            return false;
        }

        let mut visited_waves = 0usize;
        while visited_waves <= wave_len {
            if self.current_wave >= wave_len {
                match self.mode {
                    SpawnerMode::Once => {
                        self.completed = true;
                        return false;
                    }
                    SpawnerMode::Loop => {
                        self.current_wave = 0;
                        self.current_entry = 0;
                        self.spawned_in_entry = 0;
                        visited_waves += 1;
                        continue;
                    }
                }
            }

            let entries = &self.waves[self.current_wave].entries;
            while self.current_entry < entries.len() {
                if entries[self.current_entry].count > self.spawned_in_entry {
                    return true;
                }
                self.current_entry += 1;
                self.spawned_in_entry = 0;
            }

            self.current_entry = 0;
            self.spawned_in_entry = 0;
            self.current_wave += 1;
            visited_waves += 1;
        }

        // Every wave was empty or contained only zero-count entries.
        if self.mode == SpawnerMode::Once {
            self.completed = true;
        } else {
            self.current_wave = 0;
            self.current_entry = 0;
            self.spawned_in_entry = 0;
        }
        false
    }
}

/// Clamps non-finite or negative values to `0.0`.
#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Advances a SplitMix64 state and returns the next 64-bit pseudorandom output.
#[inline]
fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_waves() -> Vec<SpawnWave> {
        vec![
            SpawnWave::new(
                "Wave 1",
                vec![SpawnEntry::new("goblin", 2), SpawnEntry::new("archer", 1)],
            )
            .with_delay_after(2.0),
            SpawnWave::new("Wave 2", vec![SpawnEntry::new("ogre", 2)]),
        ]
    }

    #[test]
    fn default_is_sensible() {
        let s = SpawnerComponent::default();
        assert!(s.enabled);
        assert_eq!(s.mode, SpawnerMode::Once);
        assert_eq!(s.origin, Vec3::ZERO);
        assert!(s.waves.is_empty());
        assert_eq!(s.max_active, 10);
        assert_eq!(s.active_count, 0);
        assert_eq!(s.total_spawned, 0);
        assert!(!s.completed);
    }

    #[test]
    fn deterministic_scatter_same_seed_matches() {
        let mut a = SpawnerComponent::new(sample_waves(), 10, 0.5, 5.0, 42)
            .with_scatter_annulus(1.5, 4.5)
            .with_origin(Vec3::new(10.0, 2.0, -3.0));
        let mut b = a.clone();

        let ea = a.tick(10.0);
        let eb = b.tick(10.0);
        assert_eq!(ea, eb);
        assert_eq!(ea.len(), 5);
        assert!(a.is_completed());
    }

    #[test]
    fn different_seeds_produce_different_scatter() {
        let mut a = SpawnerComponent::new(sample_waves(), 10, 0.5, 5.0, 1);
        let mut b = SpawnerComponent::new(sample_waves(), 10, 0.5, 5.0, 2);

        let ea = a.tick(0.0);
        let eb = b.tick(0.0);
        assert_eq!(ea.len(), 1);
        assert_eq!(eb.len(), 1);
        assert_ne!(ea[0].offset, eb[0].offset);
    }

    #[test]
    fn scatter_stays_within_annulus_bounds() {
        let mut s = SpawnerComponent::default().with_scatter_annulus(2.0, 5.0);
        for _ in 0..500 {
            let offset = s.sample_radial_offset();
            let dist = offset.length();
            assert!((offset.y).abs() < 1e-6);
            assert!(dist >= 2.0 - 1e-4, "dist too small: {dist}");
            assert!(dist <= 5.0 + 1e-4, "dist too large: {dist}");
        }
    }

    #[test]
    fn scatter_annulus_swaps_reversed_radii_and_handles_zero() {
        let mut swapped = SpawnerComponent::default().with_scatter_annulus(6.0, 2.0);
        assert_eq!(swapped.scatter_min_radius, 2.0);
        assert_eq!(swapped.scatter_max_radius, 6.0);
        let d = swapped.sample_radial_offset().length();
        assert!((2.0 - 1e-4..=6.0 + 1e-4).contains(&d));

        let mut zero = SpawnerComponent::default().with_scatter_annulus(-3.0, -1.0);
        assert_eq!(zero.sample_radial_offset(), Vec3::ZERO);
    }

    #[test]
    fn max_active_cap_blocks_and_despawn_resumes() {
        let mut s = SpawnerComponent::new(sample_waves(), 2, 0.5, 3.0, 7);

        let first = s.tick(0.0);
        assert_eq!(first.len(), 1);
        let second = s.tick(0.5);
        assert_eq!(second.len(), 1);
        assert_eq!(s.active_count, 2);
        assert_eq!(s.remaining_capacity(), 0);

        // Blocked while at max_active, even with large dt.
        let blocked = s.tick(5.0);
        assert!(blocked.is_empty());
        assert_eq!(s.cooldown_remaining, 0.0);

        // Despawn frees a slot and next tick spawns immediately.
        s.notify_despawn(1);
        assert_eq!(s.active_count, 1);
        let resumed = s.tick(0.0);
        assert_eq!(resumed.len(), 1);
        assert_eq!(resumed[0].prefab_id, "archer");

        // Saturating despawn never underflows.
        s.notify_despawn(99);
        assert_eq!(s.active_count, 0);
    }

    #[test]
    fn zero_max_active_never_spawns() {
        let mut s = SpawnerComponent::new(sample_waves(), 0, 0.5, 3.0, 7);
        assert!(!s.can_spawn());
        assert!(s.tick(10.0).is_empty());
        assert_eq!(s.total_spawned, 0);
    }

    #[test]
    fn wave_delay_and_entry_interval_are_respected() {
        let waves = vec![
            SpawnWave::new(
                "W1",
                vec![
                    SpawnEntry::new("fast", 2).with_interval(0.25),
                    SpawnEntry::new("slow", 1),
                ],
            )
            .with_delay_after(3.0),
            SpawnWave::new("W2", vec![SpawnEntry::new("boss", 1)]),
        ];
        let mut s = SpawnerComponent::new(waves, 10, 1.0, 2.0, 99);

        assert_eq!(s.tick(0.0)[0].prefab_id, "fast");
        assert!(s.tick(0.2).is_empty());
        assert_eq!(s.tick(0.05)[0].prefab_id, "fast");
        // Second fast entry finished; still had interval 0.25 before switching to slow.
        assert!(s.tick(0.2).is_empty());
        assert_eq!(s.tick(0.05)[0].prefab_id, "slow");
        // Wave 1 completed -> delay_after_wave (3.0) applies.
        assert!(s.tick(2.9).is_empty());
        let boss = s.tick(0.1);
        assert_eq!(boss.len(), 1);
        assert_eq!(boss[0].prefab_id, "boss");
        assert_eq!(boss[0].wave_index, 1);
        assert!(s.is_completed());
        assert!(s.tick(10.0).is_empty());
    }

    #[test]
    fn loop_mode_wraps_and_zero_cooldown_terminates() {
        let waves = vec![SpawnWave::new("Instant", vec![SpawnEntry::new("imp", 2)])];
        let mut s = SpawnerComponent::new(waves, 100, 0.0, 2.0, 11).with_mode(SpawnerMode::Loop);

        let batch = s.tick(0.016);
        assert_eq!(batch.len(), 2);
        assert!(!s.is_completed());
        assert_eq!(s.current_wave, 0);
        assert_eq!(s.current_entry, 0);
        assert_eq!(s.spawned_in_entry, 0);
    }

    #[test]
    fn empty_and_zero_count_waves_are_skipped_safely() {
        let waves = vec![
            SpawnWave::new("Empty", vec![]),
            SpawnWave::new("Zero", vec![SpawnEntry::new("none", 0)]),
            SpawnWave::new("Real", vec![SpawnEntry::new("slime", 1)]),
        ];
        let mut s = SpawnerComponent::new(waves, 5, 1.0, 1.0, 5);
        let events = s.tick(0.0);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].prefab_id, "slime");
        assert_eq!(events[0].wave_index, 2);
        assert!(s.is_completed());

        // All-empty looping spawner does not hang.
        let mut empty_loop = SpawnerComponent::new(
            vec![SpawnWave::new("Empty", vec![SpawnEntry::new("x", 0)])],
            5,
            0.0,
            1.0,
            5,
        )
        .with_mode(SpawnerMode::Loop);
        assert!(empty_loop.tick(1.0).is_empty());
    }

    #[test]
    fn negative_and_nan_dt_are_ignored() {
        let mut s = SpawnerComponent::new(sample_waves(), 5, 1.0, 2.0, 3).with_initial_delay(1.0);
        assert!(s.tick(-2.0).is_empty());
        assert!(s.tick(f32::NAN).is_empty());
        assert!(s.tick(f32::INFINITY).is_empty());
        assert!((s.cooldown_remaining - 1.0).abs() < 1e-6);
    }

    #[test]
    fn disabled_spawner_does_not_advance() {
        let mut s = SpawnerComponent::new(sample_waves(), 5, 1.0, 2.0, 3)
            .with_initial_delay(0.5)
            .with_enabled(false);
        assert!(s.tick(10.0).is_empty());
        assert!((s.cooldown_remaining - 0.5).abs() < 1e-6);
        assert_eq!(s.total_spawned, 0);
    }

    #[test]
    fn reset_replays_identical_sequence() {
        let mut s = SpawnerComponent::new(sample_waves(), 10, 0.5, 4.0, 12345);
        let run1 = s.tick(10.0);
        assert!(s.is_completed());

        s.reset();
        assert!(!s.is_completed());
        assert_eq!(s.active_count, 0);
        assert_eq!(s.total_spawned, 0);
        let run2 = s.tick(10.0);
        assert_eq!(run1, run2);
    }

    #[test]
    fn serde_round_trip_preserves_determinism() {
        let mut s =
            SpawnerComponent::new(sample_waves(), 10, 0.5, 4.0, 777).with_scatter_annulus(1.0, 4.0);
        let _ = s.tick(0.5);

        let json = serde_json::to_string(&s).expect("serialize spawner");
        let mut restored: SpawnerComponent =
            serde_json::from_str(&json).expect("deserialize spawner");

        let e1 = s.tick(5.0);
        let e2 = restored.tick(5.0);
        assert_eq!(e1, e2);
    }

    #[test]
    fn remaining_and_total_planned_spawns() {
        let mut s = SpawnerComponent::new(sample_waves(), 10, 0.5, 2.0, 9);
        assert_eq!(s.total_planned_spawns(), 5);
        assert_eq!(s.remaining_in_current_wave(), 3);

        let _ = s.tick(0.0);
        assert_eq!(s.remaining_in_current_wave(), 2);
    }
}
