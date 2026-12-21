//! AI perception, stealth cover, squad coordination, behavior state, flee zone, and alert beacon components.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Epsilon for guarding vector normalization and near-zero comparisons.
const EPS: f32 = 1e-6;

/// Safe horizontal/3D unit direction helper returning `None` for degenerate vectors.
fn try_normalize(v: Vec3) -> Option<Vec3> {
    let len_sq = v.length_squared();
    if len_sq > EPS && len_sq.is_finite() {
        Some(v / len_sq.sqrt())
    } else {
        None
    }
}

/// Sanitize a non-negative finite float.
fn clamp_non_neg(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Sanitize a float into `[0.0, 1.0]`.
fn clamp_unit(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

// ============================================================================
// 1. PerceptionSensorComponent
// ============================================================================

/// Vision and hearing perception sensor component for AI agents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerceptionSensorComponent {
    /// Maximum forward line-of-sight detection distance in world units.
    pub sight_range: f32,
    /// Half-angle of the primary forward vision cone in degrees (`0.0..=180.0`).
    pub sight_half_angle_deg: f32,
    /// Omni-directional close-range awareness radius in world units.
    pub peripheral_range: f32,
    /// Maximum audible sound detection distance in world units.
    pub hearing_range: f32,
    /// Minimum attenuated sound intensity required to register a hearing stimulus (`0.0..=1.0`).
    pub hearing_threshold: f32,
    /// Awareness accumulation rate per second when stimulated.
    pub awareness_gain_rate: f32,
    /// Awareness decay rate per second when no stimulus is detected.
    pub awareness_decay_rate: f32,
    /// Current normalized awareness level (`0.0` unaware .. `1.0` fully aware).
    pub awareness: f32,
    /// Awareness threshold at which the agent is considered alerted (`0.0..=1.0`).
    pub alert_threshold: f32,
    /// Duration in seconds to retain `last_known_target_pos` after losing contact.
    pub memory_duration: f32,
    /// Elapsed seconds since the most recent visual or auditory stimulus.
    pub time_since_last_stimulus: f32,
    /// Last world-space position where a target or stimulus was perceived.
    pub last_known_target_pos: Option<Vec3>,
    /// Entity ID of the currently perceived target, if any.
    pub detected_target_id: Option<u64>,
    /// Whether this sensor is actively processing stimuli.
    pub enabled: bool,
}

impl Default for PerceptionSensorComponent {
    fn default() -> Self {
        Self {
            sight_range: 20.0,
            sight_half_angle_deg: 60.0,
            peripheral_range: 6.0,
            hearing_range: 15.0,
            hearing_threshold: 0.25,
            awareness_gain_rate: 0.8,
            awareness_decay_rate: 0.2,
            awareness: 0.0,
            alert_threshold: 0.8,
            memory_duration: 8.0,
            time_since_last_stimulus: 0.0,
            last_known_target_pos: None,
            detected_target_id: None,
            enabled: true,
        }
    }
}

impl PerceptionSensorComponent {
    /// Creates a new sensor configured with the given sight range, cone half-angle (degrees), and hearing range.
    pub fn new(sight_range: f32, sight_half_angle_deg: f32, hearing_range: f32) -> Self {
        Self {
            sight_range: clamp_non_neg(sight_range),
            sight_half_angle_deg: sight_half_angle_deg.clamp(0.0, 180.0),
            hearing_range: clamp_non_neg(hearing_range),
            ..Self::default()
        }
    }

    /// Returns whether `target_pos` falls within the sight cone or peripheral radius.
    ///
    /// `visibility` scales effective sight range (`0.0` invisible .. `1.0` fully exposed).
    pub fn can_see(&self, origin: Vec3, forward: Vec3, target_pos: Vec3, visibility: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let vis = clamp_unit(visibility);
        if vis <= 0.0 {
            return false;
        }
        let to_target = target_pos - origin;
        let dist_sq = to_target.length_squared();
        if dist_sq <= EPS {
            return true;
        }
        let dist = dist_sq.sqrt();
        if dist <= self.peripheral_range * vis {
            return true;
        }
        if dist > self.sight_range * vis {
            return false;
        }
        let Some(fwd) = try_normalize(forward) else {
            return false;
        };
        let dir = to_target / dist;
        let cos_threshold = self
            .sight_half_angle_deg
            .clamp(0.0, 180.0)
            .to_radians()
            .cos();
        fwd.dot(dir) >= cos_threshold
    }

    /// Returns whether a sound at `sound_pos` with `loudness` (`0.0..=1.0`) is audible after linear falloff.
    pub fn can_hear(&self, origin: Vec3, sound_pos: Vec3, loudness: f32) -> bool {
        if !self.enabled || self.hearing_range <= EPS {
            return false;
        }
        let dist = origin.distance(sound_pos);
        if dist > self.hearing_range {
            return false;
        }
        let attenuation = 1.0 - (dist / self.hearing_range);
        clamp_unit(loudness) * attenuation >= clamp_unit(self.hearing_threshold)
    }

    /// Applies a visual detection stimulus for `target_id` at `target_pos`.
    pub fn register_visual(&mut self, target_id: u64, target_pos: Vec3, visibility: f32, dt: f32) {
        if !self.enabled {
            return;
        }
        let delta =
            clamp_non_neg(dt) * clamp_non_neg(self.awareness_gain_rate) * clamp_unit(visibility);
        self.awareness = clamp_unit(self.awareness + delta);
        self.time_since_last_stimulus = 0.0;
        self.last_known_target_pos = Some(target_pos);
        self.detected_target_id = Some(target_id);
    }

    /// Applies an auditory stimulus at `sound_pos` scaled by `intensity`.
    pub fn register_sound(&mut self, sound_pos: Vec3, intensity: f32) {
        if !self.enabled {
            return;
        }
        let gain = clamp_unit(intensity) * 0.5;
        self.awareness = clamp_unit(self.awareness + gain);
        self.time_since_last_stimulus = 0.0;
        self.last_known_target_pos = Some(sound_pos);
    }

    /// Advances awareness decay and target memory timers by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.enabled {
            return;
        }
        let dt = clamp_non_neg(dt);
        self.time_since_last_stimulus += dt;
        if self.time_since_last_stimulus > 0.0 {
            let decay = clamp_non_neg(self.awareness_decay_rate) * dt;
            self.awareness = clamp_unit(self.awareness - decay);
        }
        if self.time_since_last_stimulus >= clamp_non_neg(self.memory_duration) {
            self.last_known_target_pos = None;
            self.detected_target_id = None;
        }
    }

    /// Returns `true` when current awareness meets or exceeds `alert_threshold`.
    pub fn is_alert(&self) -> bool {
        self.awareness >= clamp_unit(self.alert_threshold)
    }

    /// Returns `true` when the sensor still remembers a stimulus position.
    pub fn has_memory(&self) -> bool {
        self.last_known_target_pos.is_some()
            && self.time_since_last_stimulus < clamp_non_neg(self.memory_duration)
    }

    /// Clears the active target, remembered position, and resets awareness to `0.0`.
    pub fn clear_target(&mut self) {
        self.awareness = 0.0;
        self.time_since_last_stimulus = 0.0;
        self.last_known_target_pos = None;
        self.detected_target_id = None;
    }

    /// Returns awareness normalized to `[0.0, 1.0]`.
    pub fn awareness_ratio(&self) -> f32 {
        clamp_unit(self.awareness)
    }
}

// ============================================================================
// 2. StealthCoverComponent
// ============================================================================

/// Category of stealth or tactical cover surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CoverType {
    /// Waist-high barrier requiring crouch to stay concealed.
    #[default]
    Low,
    /// Full-height wall or pillar concealing standing agents.
    High,
    /// Bushes, tall grass, or foliage providing soft visual concealment.
    Foliage,
    /// Darkened area reducing visual detection distance.
    Shadow,
    /// Temporary smoke or fog cloud obscuring line of sight.
    Smoke,
}

/// Concealment and tactical cover node component.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StealthCoverComponent {
    /// Kind of cover provided by this node.
    pub cover_type: CoverType,
    /// Base visual concealment factor (`0.0` none .. `1.0` full concealment).
    pub concealment: f32,
    /// Directional arc in degrees protected around `cover_normal` (`0.0..=360.0`).
    pub protection_arc_deg: f32,
    /// Outward normal pointing toward the threat side that this cover shields against.
    pub cover_normal: Vec3,
    /// Usable radius around the cover anchor in world units.
    pub radius: f32,
    /// Maximum number of agents that can occupy this cover simultaneously.
    pub max_occupants: u32,
    /// Entity IDs of agents currently using this cover.
    pub occupants: Vec<u64>,
    /// Whether incoming damage can degrade this cover.
    pub destructible: bool,
    /// Remaining structural integrity (`0.0` destroyed .. `1.0` intact).
    pub integrity: f32,
    /// Whether this cover node is currently enabled.
    pub enabled: bool,
}

impl Default for StealthCoverComponent {
    fn default() -> Self {
        Self {
            cover_type: CoverType::Low,
            concealment: 0.65,
            protection_arc_deg: 120.0,
            cover_normal: Vec3::Z,
            radius: 1.5,
            max_occupants: 2,
            occupants: Vec::new(),
            destructible: false,
            integrity: 1.0,
            enabled: true,
        }
    }
}

impl StealthCoverComponent {
    /// Creates a new cover component of the specified type, concealment, and radius.
    pub fn new(cover_type: CoverType, concealment: f32, radius: f32) -> Self {
        let arc = match cover_type {
            CoverType::Foliage | CoverType::Shadow | CoverType::Smoke => 360.0,
            CoverType::Low | CoverType::High => 120.0,
        };
        Self {
            cover_type,
            concealment: clamp_unit(concealment),
            protection_arc_deg: arc,
            radius: clamp_non_neg(radius),
            ..Self::default()
        }
    }

    /// Returns `true` if the cover is enabled and not destroyed.
    pub fn is_usable(&self) -> bool {
        self.enabled && (!self.destructible || self.integrity > 0.0)
    }

    /// Returns `true` if another agent can occupy this cover.
    pub fn has_capacity(&self) -> bool {
        (self.occupants.len() as u32) < self.max_occupants
    }

    /// Returns `true` if `point` is within the cover's usable radius of `cover_pos`.
    pub fn is_in_range(&self, cover_pos: Vec3, point: Vec3) -> bool {
        cover_pos.distance_squared(point) <= self.radius * self.radius
    }

    /// Returns `true` if this cover shields against a threat located at `threat_pos`.
    pub fn is_protected_from(&self, cover_pos: Vec3, threat_pos: Vec3) -> bool {
        if !self.is_usable() {
            return false;
        }
        if self.protection_arc_deg >= 360.0 {
            return true;
        }
        let Some(normal) = try_normalize(self.cover_normal) else {
            return false;
        };
        let Some(to_threat) = try_normalize(threat_pos - cover_pos) else {
            return false;
        };
        let half_rad = (self.protection_arc_deg.clamp(0.0, 360.0) * 0.5).to_radians();
        normal.dot(to_threat) >= half_rad.cos()
    }

    /// Returns effective concealment scaled by integrity when usable, otherwise `0.0`.
    pub fn effective_concealment(&self) -> f32 {
        if !self.is_usable() {
            return 0.0;
        }
        clamp_unit(self.concealment)
            * if self.destructible {
                clamp_unit(self.integrity)
            } else {
                1.0
            }
    }

    /// Registers an occupying entity if capacity allows and it is not already present.
    pub fn add_occupant(&mut self, entity_id: u64) -> bool {
        if !self.is_usable() || self.occupants.contains(&entity_id) || !self.has_capacity() {
            return false;
        }
        self.occupants.push(entity_id);
        true
    }

    /// Removes an occupying entity, returning `true` if it was present.
    pub fn remove_occupant(&mut self, entity_id: u64) -> bool {
        if let Some(idx) = self.occupants.iter().position(|&id| id == entity_id) {
            self.occupants.swap_remove(idx);
            true
        } else {
            false
        }
    }

    /// Returns the number of agents currently occupying this cover.
    pub fn occupant_count(&self) -> usize {
        self.occupants.len()
    }

    /// Applies normalized damage (`0.0..=1.0`) to destructible cover.
    pub fn apply_damage(&mut self, amount: f32) {
        if !self.destructible {
            return;
        }
        self.integrity = clamp_unit(self.integrity - clamp_non_neg(amount));
        if self.integrity <= 0.0 {
            self.occupants.clear();
        }
    }

    /// Restores integrity by `amount` (`0.0..=1.0`).
    pub fn repair(&mut self, amount: f32) {
        self.integrity = clamp_unit(self.integrity + clamp_non_neg(amount));
    }
}

// ============================================================================
// 3. SquadLeaderComponent
// ============================================================================

/// Tactical formation pattern used to assign relative slots to squad members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SquadFormation {
    /// Side-by-side horizontal line perpendicular to forward.
    Line,
    /// V-shaped wedge trailing behind the leader.
    #[default]
    Wedge,
    /// Single-file column trailing directly behind the leader.
    Column,
    /// Evenly spaced ring around the leader.
    Circle,
    /// Loose staggered spread around the leader.
    Scatter,
}

/// High-level tactical order issued by a squad leader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SquadOrder {
    /// Maintain current positions and watch sector.
    #[default]
    Hold,
    /// Advance toward the rally point.
    Advance,
    /// Fall back and reform around the leader.
    Regroup,
    /// Maneuver laterally around the focus target.
    Flank,
    /// Disengage and withdraw.
    Retreat,
    /// Actively attack the focus target.
    Engage,
}

/// Squad leader component managing roster membership, formations, morale, and orders.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SquadLeaderComponent {
    /// Unique identifier for the squad.
    pub squad_id: u64,
    /// Active formation layout.
    pub formation: SquadFormation,
    /// Current tactical order broadcast to squad members.
    pub order: SquadOrder,
    /// Spacing distance between formation slots in world units.
    pub spacing: f32,
    /// Maximum number of subordinate members allowed in the squad.
    pub max_members: usize,
    /// Preferred maximum distance from leader to subordinates.
    pub cohesion_radius: f32,
    /// Entity IDs of subordinate squad members.
    pub members: Vec<u64>,
    /// Optional world-space rally or objective position.
    pub rally_point: Option<Vec3>,
    /// Optional entity ID the squad is focusing on.
    pub focus_target_id: Option<u64>,
    /// Normalized squad morale (`0.0` broken .. `1.0` resolute).
    pub morale: f32,
    /// Whether squad coordination is active.
    pub enabled: bool,
}

impl Default for SquadLeaderComponent {
    fn default() -> Self {
        Self {
            squad_id: 1,
            formation: SquadFormation::Wedge,
            order: SquadOrder::Hold,
            spacing: 2.5,
            max_members: 6,
            cohesion_radius: 18.0,
            members: Vec::new(),
            rally_point: None,
            focus_target_id: None,
            morale: 1.0,
            enabled: true,
        }
    }
}

impl SquadLeaderComponent {
    /// Creates a new squad leader with the given squad ID, formation, and member cap.
    pub fn new(squad_id: u64, formation: SquadFormation, max_members: usize) -> Self {
        Self {
            squad_id,
            formation,
            max_members,
            ..Self::default()
        }
    }

    /// Adds a subordinate member if the squad has room and the ID is not already present.
    pub fn add_member(&mut self, entity_id: u64) -> bool {
        if self.members.contains(&entity_id) || self.is_full() {
            return false;
        }
        self.members.push(entity_id);
        true
    }

    /// Removes a subordinate member, returning `true` if found.
    pub fn remove_member(&mut self, entity_id: u64) -> bool {
        if let Some(idx) = self.members.iter().position(|&id| id == entity_id) {
            self.members.remove(idx);
            true
        } else {
            false
        }
    }

    /// Returns `true` if `entity_id` belongs to this squad.
    pub fn contains_member(&self, entity_id: u64) -> bool {
        self.members.contains(&entity_id)
    }

    /// Returns the number of subordinate members.
    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    /// Returns `true` if the squad has reached `max_members`.
    pub fn is_full(&self) -> bool {
        self.members.len() >= self.max_members
    }

    /// Issues a new tactical order with an optional rally point.
    pub fn issue_order(&mut self, order: SquadOrder, rally_point: Option<Vec3>) {
        self.order = order;
        self.rally_point = rally_point;
    }

    /// Sets the squad's focus target entity.
    pub fn set_focus_target(&mut self, target_id: u64) {
        self.focus_target_id = Some(target_id);
    }

    /// Clears the squad's focus target entity.
    pub fn clear_focus_target(&mut self) {
        self.focus_target_id = None;
    }

    /// Adjusts squad morale by `delta` and clamps into `[0.0, 1.0]`.
    pub fn adjust_morale(&mut self, delta: f32) {
        if delta.is_finite() {
            self.morale = clamp_unit(self.morale + delta);
        }
    }

    /// Returns `true` when morale has fallen below the break threshold (`0.2`).
    pub fn is_broken(&self) -> bool {
        self.morale < 0.2
    }

    /// Computes a local-space formation slot offset (`+X` right, `+Z` forward) for `slot_index`.
    pub fn formation_slot_offset(&self, slot_index: usize) -> Vec3 {
        let s = clamp_non_neg(self.spacing);
        let rank = (slot_index / 2 + 1) as f32;
        let side = if slot_index.is_multiple_of(2) {
            -1.0
        } else {
            1.0
        };
        match self.formation {
            SquadFormation::Line => Vec3::new(side * rank * s, 0.0, 0.0),
            SquadFormation::Wedge => Vec3::new(side * rank * s, 0.0, -rank * s),
            SquadFormation::Column => Vec3::new(0.0, 0.0, -(slot_index as f32 + 1.0) * s),
            SquadFormation::Circle => {
                let count = self.members.len().max(1) as f32;
                let angle = (slot_index as f32 / count) * std::f32::consts::TAU;
                Vec3::new(angle.sin() * s, 0.0, angle.cos() * s)
            }
            SquadFormation::Scatter => {
                let row = ((slot_index + 1) as f32) * s * 0.75;
                let lateral = side * ((slot_index % 3 + 1) as f32) * s * 0.65;
                Vec3::new(lateral, 0.0, -row)
            }
        }
    }
}

// ============================================================================
// 4. BehaviorStateComponent
// ============================================================================

/// High-level AI behavioral state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AiBehaviorState {
    /// Standing by with no active task.
    #[default]
    Idle,
    /// Following a patrol route or routine.
    Patrol,
    /// Moving to inspect a stimulus or anomaly.
    Investigate,
    /// Heightened alertness prior to confirming a threat.
    Suspicious,
    /// Actively engaging a hostile target.
    Combat,
    /// Retreating from danger.
    Flee,
    /// Temporarily incapacitated.
    Stunned,
    /// Terminal dead state.
    Dead,
}

/// Per-state reentry cooldown entry.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StateCooldown {
    /// State under cooldown.
    pub state: AiBehaviorState,
    /// Remaining cooldown seconds.
    pub remaining: f32,
}

/// High-level AI state machine component tracking transitions, timers, locks, and cooldowns.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BehaviorStateComponent {
    /// Currently active behavioral state.
    pub current_state: AiBehaviorState,
    /// Most recent previous behavioral state, if any.
    pub previous_state: Option<AiBehaviorState>,
    /// Elapsed seconds spent in `current_state`.
    pub time_in_state: f32,
    /// Minimum dwell time required before voluntary transitions are allowed.
    pub min_state_duration: f32,
    /// Total number of completed state transitions.
    pub transition_count: u64,
    /// When `true`, prevents voluntary transitions (but allows `force_state`).
    pub locked: bool,
    /// Active per-state reentry cooldown timers.
    pub cooldowns: Vec<StateCooldown>,
    /// Optional priority override value for arbitration systems.
    pub priority_override: Option<u8>,
    /// Whether this state machine is enabled.
    pub enabled: bool,
}

impl Default for BehaviorStateComponent {
    fn default() -> Self {
        Self {
            current_state: AiBehaviorState::Idle,
            previous_state: None,
            time_in_state: 0.0,
            min_state_duration: 0.0,
            transition_count: 0,
            locked: false,
            cooldowns: Vec::new(),
            priority_override: None,
            enabled: true,
        }
    }
}

impl BehaviorStateComponent {
    /// Creates a new behavior state component starting in `initial_state`.
    pub fn new(initial_state: AiBehaviorState) -> Self {
        Self {
            current_state: initial_state,
            ..Self::default()
        }
    }

    /// Returns `true` if a voluntary transition to `next` is currently permitted.
    pub fn can_transition_to(&self, next: AiBehaviorState) -> bool {
        if !self.enabled || self.current_state == next || self.is_terminal() || self.locked {
            return false;
        }
        if self.time_in_state < clamp_non_neg(self.min_state_duration) {
            return false;
        }
        !self.is_on_cooldown(next)
    }

    /// Attempts a voluntary transition to `next`, returning `true` if the state changed.
    pub fn transition_to(&mut self, next: AiBehaviorState) -> bool {
        if !self.can_transition_to(next) {
            return false;
        }
        self.apply_state_change(next);
        true
    }

    /// Immediately transitions to `next`, bypassing locks, dwell time, and cooldowns.
    ///
    /// Dead agents cannot transition out of `AiBehaviorState::Dead`.
    pub fn force_state(&mut self, next: AiBehaviorState) -> bool {
        if self.is_terminal() || self.current_state == next {
            return false;
        }
        self.apply_state_change(next);
        true
    }

    /// Attempts to revert to `previous_state` if one exists and is permitted.
    pub fn revert_state(&mut self) -> bool {
        let Some(prev) = self.previous_state else {
            return false;
        };
        self.transition_to(prev)
    }

    /// Sets or updates a reentry cooldown for `state`.
    pub fn set_cooldown(&mut self, state: AiBehaviorState, duration: f32) {
        let duration = clamp_non_neg(duration);
        if let Some(entry) = self.cooldowns.iter_mut().find(|c| c.state == state) {
            entry.remaining = duration;
        } else if duration > 0.0 {
            self.cooldowns.push(StateCooldown {
                state,
                remaining: duration,
            });
        }
    }

    /// Returns remaining cooldown seconds for `state` (`0.0` if ready).
    pub fn cooldown_remaining(&self, state: AiBehaviorState) -> f32 {
        self.cooldowns
            .iter()
            .find(|c| c.state == state)
            .map_or(0.0, |c| clamp_non_neg(c.remaining))
    }

    /// Returns `true` if `state` still has active cooldown time.
    pub fn is_on_cooldown(&self, state: AiBehaviorState) -> bool {
        self.cooldown_remaining(state) > 0.0
    }

    /// Advances state dwell timer and active cooldowns by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.enabled {
            return;
        }
        let dt = clamp_non_neg(dt);
        self.time_in_state += dt;
        for entry in &mut self.cooldowns {
            entry.remaining = clamp_non_neg(entry.remaining - dt);
        }
        self.cooldowns.retain(|entry| entry.remaining > 0.0);
    }

    /// Returns `true` if the agent is actively alert or fighting.
    pub fn is_active_threat(&self) -> bool {
        matches!(
            self.current_state,
            AiBehaviorState::Combat | AiBehaviorState::Suspicious | AiBehaviorState::Investigate
        )
    }

    /// Returns `true` if the agent is in a terminal state (`Dead`).
    pub fn is_terminal(&self) -> bool {
        self.current_state == AiBehaviorState::Dead
    }

    fn apply_state_change(&mut self, next: AiBehaviorState) {
        self.previous_state = Some(self.current_state);
        self.current_state = next;
        self.time_in_state = 0.0;
        self.transition_count += 1;
    }
}

// ============================================================================
// 5. FleeZoneComponent
// ============================================================================

/// Purpose of a flee/repulsion spatial volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FleeZoneKind {
    /// Dangerous area (fire, grenade, collapse) agents flee away from.
    #[default]
    Hazard,
    /// Soft repulsion area agents prefer to steer around.
    Repulsor,
    /// Designated retreat destination agents flee toward.
    SafeHaven,
}

/// Spatial volume that repels fleeing agents or attracts them toward safety.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleeZoneComponent {
    /// Whether the zone repels or attracts agents.
    pub zone_kind: FleeZoneKind,
    /// Influence radius in world units.
    pub radius: f32,
    /// Distance falloff exponent (`>= 0.0`, higher values concentrate urgency near the center).
    pub falloff_power: f32,
    /// Base urgency magnitude (`0.0..=1.0`).
    pub urgency: f32,
    /// Maximum number of agents affected simultaneously (`0` means unlimited).
    pub max_affected_agents: u32,
    /// Current number of agents registered inside this zone.
    pub active_agents: u32,
    /// Optional lifetime remaining in seconds (`None` means permanent).
    pub duration_remaining: Option<f32>,
    /// Whether this flee zone is enabled.
    pub enabled: bool,
}

impl Default for FleeZoneComponent {
    fn default() -> Self {
        Self {
            zone_kind: FleeZoneKind::Hazard,
            radius: 10.0,
            falloff_power: 1.5,
            urgency: 0.8,
            max_affected_agents: 0,
            active_agents: 0,
            duration_remaining: None,
            enabled: true,
        }
    }
}

impl FleeZoneComponent {
    /// Creates a new flee zone with the given kind, radius, and urgency.
    pub fn new(zone_kind: FleeZoneKind, radius: f32, urgency: f32) -> Self {
        Self {
            zone_kind,
            radius: clamp_non_neg(radius),
            urgency: clamp_unit(urgency),
            ..Self::default()
        }
    }

    /// Returns `true` if the zone is enabled and has not expired.
    pub fn is_active(&self) -> bool {
        self.enabled && !self.is_expired()
    }

    /// Returns `true` if a temporary zone has run out of remaining duration.
    pub fn is_expired(&self) -> bool {
        self.duration_remaining.is_some_and(|t| t <= 0.0)
    }

    /// Returns `true` if `point` lies within `radius` of `zone_pos`.
    pub fn contains_point(&self, zone_pos: Vec3, point: Vec3) -> bool {
        self.is_active() && zone_pos.distance_squared(point) <= self.radius * self.radius
    }

    /// Computes normalized falloff weight (`0.0..=1.0`) for `point` relative to `zone_pos`.
    pub fn distance_weight(&self, zone_pos: Vec3, point: Vec3) -> f32 {
        if !self.is_active() || self.radius <= EPS {
            return 0.0;
        }
        let dist = zone_pos.distance(point);
        if dist >= self.radius {
            return 0.0;
        }
        let linear = 1.0 - (dist / self.radius);
        clamp_unit(linear.powf(clamp_non_neg(self.falloff_power))) * clamp_unit(self.urgency)
    }

    /// Computes the weighted steering vector for an agent at `agent_pos`.
    ///
    /// Points away from `zone_pos` for `Hazard`/`Repulsor`, and toward `zone_pos` for `SafeHaven`.
    pub fn flee_vector(&self, zone_pos: Vec3, agent_pos: Vec3) -> Vec3 {
        let weight = self.distance_weight(zone_pos, agent_pos);
        if weight <= 0.0 {
            return Vec3::ZERO;
        }
        let raw = match self.zone_kind {
            FleeZoneKind::Hazard | FleeZoneKind::Repulsor => agent_pos - zone_pos,
            FleeZoneKind::SafeHaven => zone_pos - agent_pos,
        };
        try_normalize(raw).map_or(Vec3::ZERO, |dir| dir * weight)
    }

    /// Registers an agent entering the zone, respecting `max_affected_agents` when non-zero.
    pub fn register_agent(&mut self) -> bool {
        if !self.is_active() {
            return false;
        }
        if self.max_affected_agents > 0 && self.active_agents >= self.max_affected_agents {
            return false;
        }
        self.active_agents += 1;
        true
    }

    /// Unregisters an agent leaving the zone.
    pub fn unregister_agent(&mut self) {
        self.active_agents = self.active_agents.saturating_sub(1);
    }

    /// Advances the optional lifetime countdown by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.enabled {
            return;
        }
        if let Some(remaining) = &mut self.duration_remaining {
            *remaining = clamp_non_neg(*remaining - clamp_non_neg(dt));
            if *remaining <= 0.0 {
                self.active_agents = 0;
            }
        }
    }
}

// ============================================================================
// 6. AlertBeaconComponent
// ============================================================================

/// Severity tier of an alert beacon broadcast.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum AlertLevel {
    /// No active alert.
    #[default]
    None,
    /// Low-severity investigation ping.
    Caution,
    /// Confirmed hostile presence.
    High,
    /// Full area lockdown and reinforcement request.
    Lockdown,
}

/// Broadcast alarm beacon component that periodically alerts nearby AI agents.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertBeaconComponent {
    /// Identifier of this beacon.
    pub beacon_id: u64,
    /// Current alert severity level.
    pub alert_level: AlertLevel,
    /// World-space radius over which pulses notify nearby agents.
    pub broadcast_radius: f32,
    /// Minimum cooldown seconds required between separate trigger activations.
    pub cooldown: f32,
    /// Remaining cooldown time in seconds.
    pub cooldown_remaining: f32,
    /// Active broadcast duration per trigger in seconds.
    pub active_duration: f32,
    /// Remaining active broadcast time in seconds.
    pub active_remaining: f32,
    /// Maximum number of times this beacon may be triggered (`0` means unlimited).
    pub max_triggers: u32,
    /// Number of times this beacon has been triggered so far.
    pub trigger_count: u32,
    /// Interval in seconds between repeated broadcast pulses while active.
    pub pulse_interval: f32,
    /// Elapsed seconds accumulated toward the next broadcast pulse.
    pub pulse_timer: f32,
    /// World-space position associated with the most recent trigger.
    pub last_alert_pos: Option<Vec3>,
    /// Entity ID that triggered the beacon, if known.
    pub source_entity_id: Option<u64>,
    /// Whether this beacon is enabled.
    pub enabled: bool,
}

impl Default for AlertBeaconComponent {
    fn default() -> Self {
        Self {
            beacon_id: 1,
            alert_level: AlertLevel::None,
            broadcast_radius: 35.0,
            cooldown: 10.0,
            cooldown_remaining: 0.0,
            active_duration: 15.0,
            active_remaining: 0.0,
            max_triggers: 0,
            trigger_count: 0,
            pulse_interval: 1.5,
            pulse_timer: 0.0,
            last_alert_pos: None,
            source_entity_id: None,
            enabled: true,
        }
    }
}

impl AlertBeaconComponent {
    /// Creates a new alert beacon with the given ID, broadcast radius, and cooldown.
    pub fn new(beacon_id: u64, broadcast_radius: f32, cooldown: f32) -> Self {
        Self {
            beacon_id,
            broadcast_radius: clamp_non_neg(broadcast_radius),
            cooldown: clamp_non_neg(cooldown),
            ..Self::default()
        }
    }

    /// Returns `true` if the beacon can be triggered right now.
    pub fn can_trigger(&self) -> bool {
        if !self.enabled || self.cooldown_remaining > 0.0 {
            return false;
        }
        self.max_triggers == 0 || self.trigger_count < self.max_triggers
    }

    /// Triggers the beacon at `alert_pos` with `level`, returning `true` if activated.
    pub fn trigger(
        &mut self,
        level: AlertLevel,
        alert_pos: Vec3,
        source_entity_id: Option<u64>,
    ) -> bool {
        if !self.can_trigger() || level == AlertLevel::None {
            return false;
        }
        self.alert_level = level;
        self.active_remaining = clamp_non_neg(self.active_duration);
        self.cooldown_remaining = clamp_non_neg(self.cooldown);
        self.pulse_timer = 0.0;
        self.trigger_count += 1;
        self.last_alert_pos = Some(alert_pos);
        self.source_entity_id = source_entity_id;
        true
    }

    /// Escalates the alert level if `level` is strictly higher than the current level while broadcasting.
    pub fn escalate(&mut self, level: AlertLevel) -> bool {
        if !self.is_broadcasting() || level <= self.alert_level {
            return false;
        }
        self.alert_level = level;
        self.active_remaining = clamp_non_neg(self.active_duration);
        true
    }

    /// Resets active broadcast state and cooldown timers (preserving `trigger_count`).
    pub fn reset(&mut self) {
        self.alert_level = AlertLevel::None;
        self.active_remaining = 0.0;
        self.cooldown_remaining = 0.0;
        self.pulse_timer = 0.0;
        self.last_alert_pos = None;
        self.source_entity_id = None;
    }

    /// Advances beacon timers by `dt` seconds. Returns `true` if a broadcast pulse fired.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let dt = clamp_non_neg(dt);
        if self.cooldown_remaining > 0.0 {
            self.cooldown_remaining = clamp_non_neg(self.cooldown_remaining - dt);
        }
        if self.active_remaining <= 0.0 {
            return false;
        }
        self.active_remaining = clamp_non_neg(self.active_remaining - dt);
        let mut pulsed = false;
        if self.pulse_interval > EPS {
            self.pulse_timer += dt;
            if self.pulse_timer >= self.pulse_interval {
                self.pulse_timer %= self.pulse_interval;
                pulsed = true;
            }
        }
        if self.active_remaining <= 0.0 {
            self.alert_level = AlertLevel::None;
            self.pulse_timer = 0.0;
        }
        pulsed
    }

    /// Returns `true` while the beacon is actively broadcasting an alert.
    pub fn is_broadcasting(&self) -> bool {
        self.enabled && self.active_remaining > 0.0 && self.alert_level != AlertLevel::None
    }

    /// Returns `true` if `listener_pos` is within `broadcast_radius` of `beacon_pos`.
    pub fn is_in_range(&self, beacon_pos: Vec3, listener_pos: Vec3) -> bool {
        self.is_broadcasting()
            && beacon_pos.distance_squared(listener_pos)
                <= self.broadcast_radius * self.broadcast_radius
    }

    /// Returns remaining activations, or `None` when `max_triggers` is unlimited (`0`).
    pub fn remaining_triggers(&self) -> Option<u32> {
        if self.max_triggers == 0 {
            None
        } else {
            Some(self.max_triggers.saturating_sub(self.trigger_count))
        }
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perception_sensor_vision_hearing_memory_and_serde() {
        let mut sensor = PerceptionSensorComponent::new(20.0, 45.0, 10.0);
        let origin = Vec3::ZERO;
        let forward = Vec3::Z;

        assert!(sensor.can_see(origin, forward, Vec3::new(0.0, 0.0, 15.0), 1.0));
        assert!(!sensor.can_see(origin, forward, Vec3::new(0.0, 0.0, 25.0), 1.0));
        assert!(!sensor.can_see(origin, forward, Vec3::new(15.0, 0.0, 0.0), 1.0));
        assert!(sensor.can_see(origin, forward, Vec3::new(3.0, 0.0, -2.0), 1.0)); // peripheral
        assert!(!sensor.can_see(origin, forward, Vec3::new(0.0, 0.0, 10.0), 0.0));

        assert!(sensor.can_hear(origin, Vec3::new(5.0, 0.0, 0.0), 1.0));
        assert!(!sensor.can_hear(origin, Vec3::new(12.0, 0.0, 0.0), 1.0));
        assert!(!sensor.can_hear(origin, Vec3::new(8.0, 0.0, 0.0), 0.5));

        sensor.register_visual(42, Vec3::new(0.0, 0.0, 8.0), 1.0, 1.2);
        assert!(sensor.is_alert());
        assert!(sensor.has_memory());
        assert_eq!(sensor.detected_target_id, Some(42));

        sensor.register_sound(Vec3::new(1.0, 0.0, 4.0), 0.6);
        assert_eq!(sensor.time_since_last_stimulus, 0.0);

        let json = serde_json::to_string(&sensor).expect("serialize PerceptionSensorComponent");
        let restored: PerceptionSensorComponent =
            serde_json::from_str(&json).expect("deserialize PerceptionSensorComponent");
        assert_eq!(restored.detected_target_id, Some(42));

        sensor.tick(10.0);
        assert!(!sensor.has_memory());
        assert_eq!(sensor.detected_target_id, None);
    }

    #[test]
    fn stealth_cover_protection_occupancy_damage_and_serde() {
        let mut cover = StealthCoverComponent::new(CoverType::Low, 0.8, 2.0);
        cover.destructible = true;
        cover.cover_normal = Vec3::Z;
        let pos = Vec3::ZERO;

        assert!(cover.is_usable());
        assert!(cover.is_in_range(pos, Vec3::new(1.5, 0.0, 0.0)));
        assert!(!cover.is_in_range(pos, Vec3::new(3.0, 0.0, 0.0)));
        assert!(cover.is_protected_from(pos, Vec3::new(0.0, 0.0, 10.0)));
        assert!(!cover.is_protected_from(pos, Vec3::new(0.0, 0.0, -10.0)));

        assert!(cover.add_occupant(1));
        assert!(cover.add_occupant(2));
        assert!(!cover.add_occupant(3)); // at max_occupants
        assert!(!cover.add_occupant(1)); // duplicate
        assert_eq!(cover.occupant_count(), 2);
        assert!(cover.remove_occupant(1));
        assert_eq!(cover.occupant_count(), 1);

        cover.apply_damage(0.5);
        assert!((cover.effective_concealment() - 0.4).abs() < 1e-4);

        let json = serde_json::to_string(&cover).expect("serialize StealthCoverComponent");
        let restored: StealthCoverComponent =
            serde_json::from_str(&json).expect("deserialize StealthCoverComponent");
        assert_eq!(restored.cover_type, CoverType::Low);
        assert_eq!(restored.occupant_count(), 1);

        cover.apply_damage(1.0);
        assert!(!cover.is_usable());
        assert_eq!(cover.occupant_count(), 0);
        assert_eq!(cover.effective_concealment(), 0.0);
        cover.repair(0.6);
        assert!(cover.is_usable());
    }

    #[test]
    fn squad_leader_roster_orders_morale_and_serde() {
        let mut leader = SquadLeaderComponent::new(7, SquadFormation::Wedge, 3);
        assert!(leader.add_member(10));
        assert!(leader.add_member(11));
        assert!(!leader.add_member(10));
        assert!(leader.add_member(12));
        assert!(!leader.add_member(13));
        assert!(leader.is_full());
        assert!(leader.contains_member(11));

        leader.issue_order(SquadOrder::Flank, Some(Vec3::new(10.0, 0.0, 5.0)));
        leader.set_focus_target(99);
        assert_eq!(leader.order, SquadOrder::Flank);
        assert_eq!(leader.focus_target_id, Some(99));

        let offset0 = leader.formation_slot_offset(0);
        let offset1 = leader.formation_slot_offset(1);
        assert!(offset0.x < 0.0 && offset1.x > 0.0);
        assert!(offset0.z < 0.0 && offset1.z < 0.0);

        leader.adjust_morale(-0.85);
        assert!(leader.is_broken());
        leader.clear_focus_target();
        assert_eq!(leader.focus_target_id, None);
        assert!(leader.remove_member(11));
        assert_eq!(leader.member_count(), 2);

        let json = serde_json::to_string(&leader).expect("serialize SquadLeaderComponent");
        let restored: SquadLeaderComponent =
            serde_json::from_str(&json).expect("deserialize SquadLeaderComponent");
        assert_eq!(restored.squad_id, 7);
        assert_eq!(restored.formation, SquadFormation::Wedge);
        assert_eq!(restored.members, vec![10, 12]);
    }

    #[test]
    fn behavior_state_transitions_cooldowns_locks_and_serde() {
        let mut fsm = BehaviorStateComponent::new(AiBehaviorState::Idle);
        fsm.min_state_duration = 1.0;

        assert!(!fsm.transition_to(AiBehaviorState::Patrol)); // min duration not elapsed
        fsm.tick(1.0);
        assert!(fsm.transition_to(AiBehaviorState::Patrol));
        assert_eq!(fsm.previous_state, Some(AiBehaviorState::Idle));
        assert_eq!(fsm.transition_count, 1);

        fsm.set_cooldown(AiBehaviorState::Combat, 3.0);
        fsm.tick(1.5);
        assert!(fsm.is_on_cooldown(AiBehaviorState::Combat));
        assert!(!fsm.transition_to(AiBehaviorState::Combat));

        fsm.tick(2.0);
        assert!(!fsm.is_on_cooldown(AiBehaviorState::Combat));
        assert!(fsm.transition_to(AiBehaviorState::Combat));
        assert!(fsm.is_active_threat());

        fsm.locked = true;
        assert!(!fsm.transition_to(AiBehaviorState::Idle));
        assert!(fsm.force_state(AiBehaviorState::Dead));
        assert!(fsm.is_terminal());
        assert!(!fsm.force_state(AiBehaviorState::Idle));

        let json = serde_json::to_string(&fsm).expect("serialize BehaviorStateComponent");
        let restored: BehaviorStateComponent =
            serde_json::from_str(&json).expect("deserialize BehaviorStateComponent");
        assert_eq!(restored.current_state, AiBehaviorState::Dead);
        assert_eq!(restored.transition_count, 3);
    }

    #[test]
    fn flee_zone_vectors_capacity_expiry_and_serde() {
        let mut hazard = FleeZoneComponent::new(FleeZoneKind::Hazard, 10.0, 1.0);
        let center = Vec3::ZERO;
        let agent = Vec3::new(5.0, 0.0, 0.0);

        assert!(hazard.contains_point(center, agent));
        let flee_dir = hazard.flee_vector(center, agent);
        assert!(flee_dir.x > 0.0);
        assert!(hazard.distance_weight(center, Vec3::new(12.0, 0.0, 0.0)) == 0.0);

        let haven = FleeZoneComponent::new(FleeZoneKind::SafeHaven, 10.0, 1.0);
        let seek_dir = haven.flee_vector(center, agent);
        assert!(seek_dir.x < 0.0);

        hazard.max_affected_agents = 1;
        assert!(hazard.register_agent());
        assert!(!hazard.register_agent());
        hazard.unregister_agent();
        assert_eq!(hazard.active_agents, 0);

        hazard.duration_remaining = Some(2.0);
        let json = serde_json::to_string(&hazard).expect("serialize FleeZoneComponent");
        let restored: FleeZoneComponent =
            serde_json::from_str(&json).expect("deserialize FleeZoneComponent");
        assert_eq!(restored.zone_kind, FleeZoneKind::Hazard);

        hazard.tick(2.5);
        assert!(hazard.is_expired());
        assert!(!hazard.is_active());
    }

    #[test]
    fn alert_beacon_trigger_pulses_escalation_and_serde() {
        let mut beacon = AlertBeaconComponent::new(3, 30.0, 5.0);
        beacon.active_duration = 4.0;
        beacon.pulse_interval = 1.5;
        beacon.max_triggers = 2;

        assert!(beacon.can_trigger());
        assert_eq!(beacon.remaining_triggers(), Some(2));
        assert!(beacon.trigger(AlertLevel::Caution, Vec3::new(2.0, 0.0, 3.0), Some(55)));
        assert!(beacon.is_broadcasting());
        assert!(!beacon.can_trigger()); // cooldown active
        assert_eq!(beacon.remaining_triggers(), Some(1));
        assert!(beacon.is_in_range(Vec3::ZERO, Vec3::new(20.0, 0.0, 0.0)));
        assert!(!beacon.is_in_range(Vec3::ZERO, Vec3::new(40.0, 0.0, 0.0)));

        assert!(beacon.escalate(AlertLevel::Lockdown));
        assert!(!beacon.escalate(AlertLevel::High));
        assert_eq!(beacon.alert_level, AlertLevel::Lockdown);

        assert!(!beacon.tick(1.0));
        assert!(beacon.tick(0.6)); // crosses pulse_interval (1.5)

        let json = serde_json::to_string(&beacon).expect("serialize AlertBeaconComponent");
        let restored: AlertBeaconComponent =
            serde_json::from_str(&json).expect("deserialize AlertBeaconComponent");
        assert_eq!(restored.beacon_id, 3);
        assert_eq!(restored.alert_level, AlertLevel::Lockdown);

        beacon.tick(5.0);
        assert!(!beacon.is_broadcasting());
        assert!(beacon.can_trigger());

        beacon.reset();
        assert_eq!(beacon.alert_level, AlertLevel::None);
        assert_eq!(beacon.trigger_count, 1);
    }
}
