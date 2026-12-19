//! Network identity and replication metadata component.
//!
//! Tracks a replicated entity's stable network ID, owning peer, authority
//! flags, sync interval accumulator, and dirty component bitmask.

use serde::{Deserialize, Serialize};

/// Sentinel value indicating an unassigned network identity.
pub const UNASSIGNED_NET_ID: u64 = 0;

/// Default replication sync interval in seconds (20 Hz).
pub const DEFAULT_SYNC_INTERVAL: f32 = 1.0 / 20.0;

/// Empty dirty bitmask.
pub const DIRTY_NONE: u64 = 0;

/// Bitmask covering every component slot.
pub const DIRTY_ALL: u64 = u64::MAX;

/// Common built-in dirty bit: transform changed.
pub const DIRTY_TRANSFORM: u64 = 1 << 0;

/// Common built-in dirty bit: velocity or motion state changed.
pub const DIRTY_VELOCITY: u64 = 1 << 1;

/// Common built-in dirty bit: animation state changed.
pub const DIRTY_ANIMATION: u64 = 1 << 2;

/// Common built-in dirty bit: health or vitality state changed.
pub const DIRTY_HEALTH: u64 = 1 << 3;

/// Common built-in dirty bit: inventory or equipment changed.
pub const DIRTY_INVENTORY: u64 = 1 << 4;

/// Common built-in dirty bit: visibility or lifecycle flags changed.
pub const DIRTY_VISIBILITY: u64 = 1 << 5;

/// First bit reserved for game-specific replicated component slots.
pub const DIRTY_CUSTOM_BASE_BIT: u32 = 16;

/// Bitmask describing which kinds of authority a peer holds over an entity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AuthorityFlags(u8);

impl AuthorityFlags {
    /// No authority flags set.
    pub const NONE: Self = Self(0);
    /// Authority to mutate authoritative simulation state.
    pub const STATE: Self = Self(1 << 0);
    /// Authority to submit player or controller input.
    pub const INPUT: Self = Self(1 << 1);
    /// Authority to drive transform / physics replication.
    pub const TRANSFORM: Self = Self(1 << 2);
    /// Authority to spawn or despawn the entity.
    pub const SPAWN: Self = Self(1 << 3);
    /// All built-in authority flags combined.
    pub const ALL: Self = Self(Self::STATE.0 | Self::INPUT.0 | Self::TRANSFORM.0 | Self::SPAWN.0);

    /// Creates flags from raw bits, preserving only valid flag bits.
    #[inline]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns the raw underlying bit representation.
    #[inline]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns `true` when no authority flags are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` when every bit in `other` is present in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` when any bit in `other` is present in `self`.
    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Inserts all bits from `other`.
    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Removes all bits present in `other`.
    #[inline]
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// Enables or disables all bits in `other`.
    #[inline]
    pub fn set(&mut self, other: Self, enabled: bool) {
        if enabled {
            self.insert(other);
        } else {
            self.remove(other);
        }
    }

    /// Returns the bitwise union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// ECS component identifying an entity across the network and tracking
/// replication scheduling state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NetworkIdentityComponent {
    /// Stable network-wide identifier (`0` means unassigned).
    pub net_id: u64,
    /// Optional identifier of the peer that owns this entity.
    pub owner_peer_id: Option<u64>,
    /// Authority flags controlling mutation, input, transform, and lifecycle rights.
    pub authority: AuthorityFlags,
    /// Minimum seconds between replication snapshots (`<= 0.0` syncs every tick).
    pub sync_interval: f32,
    /// Elapsed seconds accumulated since the last sync trigger.
    pub sync_accumulator: f32,
    /// Bitmask of component slots modified since the last consumed sync.
    pub dirty_mask: u64,
}

impl Default for NetworkIdentityComponent {
    fn default() -> Self {
        Self {
            net_id: UNASSIGNED_NET_ID,
            owner_peer_id: None,
            authority: AuthorityFlags::NONE,
            sync_interval: DEFAULT_SYNC_INTERVAL,
            sync_accumulator: 0.0,
            dirty_mask: DIRTY_NONE,
        }
    }
}

impl NetworkIdentityComponent {
    /// Creates a new component with the given network ID and default settings.
    #[inline]
    pub fn new(net_id: u64) -> Self {
        Self {
            net_id,
            ..Self::default()
        }
    }

    /// Creates a new component owned by `owner_peer_id` with the given authority flags.
    #[inline]
    pub fn with_owner(net_id: u64, owner_peer_id: u64, authority: AuthorityFlags) -> Self {
        Self {
            net_id,
            owner_peer_id: Some(owner_peer_id),
            authority,
            ..Self::default()
        }
    }

    /// Creates a server-authoritative component with full authority and no owning client peer.
    #[inline]
    pub fn server_owned(net_id: u64) -> Self {
        Self {
            net_id,
            owner_peer_id: None,
            authority: AuthorityFlags::ALL,
            ..Self::default()
        }
    }

    /// Returns `true` if a non-zero network ID has been assigned.
    #[inline]
    pub const fn is_assigned(&self) -> bool {
        self.net_id != UNASSIGNED_NET_ID
    }

    /// Assigns a network ID.
    #[inline]
    pub fn assign_id(&mut self, net_id: u64) {
        self.net_id = net_id;
    }

    /// Returns `true` if `peer_id` matches the entity's current owner.
    #[inline]
    pub const fn is_owned_by(&self, peer_id: u64) -> bool {
        matches!(self.owner_peer_id, Some(owner) if owner == peer_id)
    }

    /// Returns `true` if this component holds all flags in `required`.
    #[inline]
    pub const fn has_authority(&self, required: AuthorityFlags) -> bool {
        self.authority.contains(required)
    }

    /// Transfers ownership and updates authority flags.
    ///
    /// Marks [`DIRTY_VISIBILITY`] so peers observe the ownership change.
    pub fn transfer_ownership(
        &mut self,
        new_owner: Option<u64>,
        new_authority: AuthorityFlags,
    ) {
        if self.owner_peer_id != new_owner || self.authority != new_authority {
            self.owner_peer_id = new_owner;
            self.authority = new_authority;
            self.mark_dirty(DIRTY_VISIBILITY);
        }
    }

    /// Sets the sync interval in seconds, clamping negative or non-finite values to `0.0`.
    pub fn set_sync_interval(&mut self, interval_secs: f32) {
        self.sync_interval = if interval_secs.is_finite() && interval_secs > 0.0 {
            interval_secs
        } else {
            0.0
        };
        if self.sync_interval == 0.0 {
            self.sync_accumulator = 0.0;
        }
    }

    /// Sets the sync rate in hertz. Non-positive or non-finite rates switch to per-tick sync.
    pub fn set_sync_rate_hz(&mut self, hz: f32) {
        if hz.is_finite() && hz > 0.0 {
            self.set_sync_interval(1.0 / hz);
        } else {
            self.set_sync_interval(0.0);
        }
    }

    /// Advances the sync accumulator by `dt` seconds and returns `true` when a sync window elapses.
    ///
    /// Negative or non-finite `dt` values are ignored. When `sync_interval <= 0.0`,
    /// this returns `true` immediately for any valid `dt >= 0.0`.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !dt.is_finite() || dt < 0.0 {
            return false;
        }

        if !self.sync_interval.is_finite() || self.sync_interval <= 0.0 {
            self.sync_accumulator = 0.0;
            return true;
        }

        self.sync_accumulator += dt;
        if self.sync_accumulator >= self.sync_interval {
            // Preserve phase remainder without spinning over large frame spikes.
            self.sync_accumulator %= self.sync_interval;
            true
        } else {
            false
        }
    }

    /// Advances the accumulator by `dt` and, if a sync window elapsed while dirty bits are set,
    /// returns and clears the dirty bitmask.
    pub fn consume_sync(&mut self, dt: f32) -> Option<u64> {
        let ready = self.tick(dt);
        if ready && self.is_dirty() {
            Some(self.take_dirty())
        } else {
            None
        }
    }

    /// Returns the remaining seconds until the next sync trigger.
    pub fn time_until_next_sync(&self) -> f32 {
        if !self.sync_interval.is_finite() || self.sync_interval <= 0.0 {
            return 0.0;
        }
        (self.sync_interval - self.sync_accumulator).max(0.0)
    }

    /// Resets the sync accumulator to zero.
    #[inline]
    pub fn reset_sync_accumulator(&mut self) {
        self.sync_accumulator = 0.0;
    }

    /// Marks every bit present in `mask` as dirty.
    #[inline]
    pub fn mark_dirty(&mut self, mask: u64) {
        self.dirty_mask |= mask;
    }

    /// Marks a single component slot bit (`0..64`) as dirty. Out-of-range indices are ignored.
    #[inline]
    pub fn mark_dirty_bit(&mut self, bit: u32) {
        if let Some(mask) = 1u64.checked_shl(bit) {
            self.dirty_mask |= mask;
        }
    }

    /// Clears all bits present in `mask`.
    #[inline]
    pub fn clear_dirty(&mut self, mask: u64) {
        self.dirty_mask &= !mask;
    }

    /// Clears the entire dirty bitmask.
    #[inline]
    pub fn clear_all_dirty(&mut self) {
        self.dirty_mask = DIRTY_NONE;
    }

    /// Returns the current dirty bitmask and resets it to [`DIRTY_NONE`].
    #[inline]
    pub fn take_dirty(&mut self) -> u64 {
        let mask = self.dirty_mask;
        self.dirty_mask = DIRTY_NONE;
        mask
    }

    /// Returns `true` if any component slot is marked dirty.
    #[inline]
    pub const fn is_dirty(&self) -> bool {
        self.dirty_mask != DIRTY_NONE
    }

    /// Returns `true` if all bits in `mask` are marked dirty.
    #[inline]
    pub const fn is_mask_dirty(&self, mask: u64) -> bool {
        mask != DIRTY_NONE && (self.dirty_mask & mask) == mask
    }

    /// Returns `true` if the given bit index (`0..64`) is marked dirty.
    #[inline]
    pub const fn is_bit_dirty(&self, bit: u32) -> bool {
        match 1u64.checked_shl(bit) {
            Some(mask) => (self.dirty_mask & mask) != 0,
            None => false,
        }
    }

    /// Returns the number of dirty component slot bits currently set.
    #[inline]
    pub const fn dirty_count(&self) -> u32 {
        self.dirty_mask.count_ones()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values_are_sensible() {
        let comp = NetworkIdentityComponent::default();
        assert_eq!(comp.net_id, UNASSIGNED_NET_ID);
        assert!(!comp.is_assigned());
        assert_eq!(comp.owner_peer_id, None);
        assert!(comp.authority.is_empty());
        assert_eq!(comp.sync_interval, DEFAULT_SYNC_INTERVAL);
        assert_eq!(comp.sync_accumulator, 0.0);
        assert!(!comp.is_dirty());
        assert_eq!(comp.dirty_count(), 0);
    }

    #[test]
    fn constructors_and_ownership_checks() {
        let mut comp = NetworkIdentityComponent::new(42);
        assert!(comp.is_assigned());
        assert_eq!(comp.net_id, 42);
        assert!(!comp.is_owned_by(7));

        let owned = NetworkIdentityComponent::with_owner(
            99,
            7,
            AuthorityFlags::INPUT.union(AuthorityFlags::TRANSFORM),
        );
        assert!(owned.is_owned_by(7));
        assert!(!owned.is_owned_by(8));
        assert!(owned.has_authority(AuthorityFlags::INPUT));
        assert!(owned.has_authority(AuthorityFlags::TRANSFORM));
        assert!(!owned.has_authority(AuthorityFlags::SPAWN));

        let server = NetworkIdentityComponent::server_owned(100);
        assert_eq!(server.owner_peer_id, None);
        assert!(server.has_authority(AuthorityFlags::ALL));

        comp.assign_id(123);
        assert_eq!(comp.net_id, 123);
    }

    #[test]
    fn authority_flags_operations() {
        let mut flags = AuthorityFlags::from_bits_truncate(0b1111_1111);
        assert_eq!(flags, AuthorityFlags::ALL);
        assert_eq!(flags.bits(), AuthorityFlags::ALL.bits());

        flags.remove(AuthorityFlags::SPAWN);
        assert!(!flags.contains(AuthorityFlags::SPAWN));
        assert!(flags.intersects(AuthorityFlags::STATE));

        flags.set(AuthorityFlags::SPAWN, true);
        assert!(flags.contains(AuthorityFlags::SPAWN));

        flags.set(AuthorityFlags::ALL, false);
        assert!(flags.is_empty());
    }

    #[test]
    fn transfer_ownership_marks_visibility_dirty_only_on_change() {
        let mut comp = NetworkIdentityComponent::with_owner(5, 1, AuthorityFlags::INPUT);
        comp.transfer_ownership(Some(1), AuthorityFlags::INPUT);
        assert!(!comp.is_dirty());

        comp.transfer_ownership(Some(2), AuthorityFlags::STATE);
        assert!(comp.is_owned_by(2));
        assert_eq!(comp.authority, AuthorityFlags::STATE);
        assert!(comp.is_mask_dirty(DIRTY_VISIBILITY));
    }

    #[test]
    fn sync_accumulator_and_phase_remainder() {
        let mut comp = NetworkIdentityComponent::new(1);
        comp.set_sync_interval(0.1);

        assert!(!comp.tick(0.04));
        assert!((comp.time_until_next_sync() - 0.06).abs() < 1e-5);

        assert!(comp.tick(0.08));
        assert!((comp.sync_accumulator - 0.02).abs() < 1e-5);

        // Large spike still triggers once and keeps remainder in [0, interval).
        assert!(comp.tick(0.35));
        assert!(comp.sync_accumulator >= 0.0 && comp.sync_accumulator < comp.sync_interval);

        comp.reset_sync_accumulator();
        assert_eq!(comp.sync_accumulator, 0.0);
    }

    #[test]
    fn sync_handles_invalid_dt_and_zero_interval() {
        let mut comp = NetworkIdentityComponent::new(2);
        comp.set_sync_interval(0.2);

        assert!(!comp.tick(-0.5));
        assert!(!comp.tick(f32::NAN));
        assert!(!comp.tick(f32::INFINITY));
        assert_eq!(comp.sync_accumulator, 0.0);

        comp.set_sync_interval(-1.0);
        assert_eq!(comp.sync_interval, 0.0);
        assert_eq!(comp.time_until_next_sync(), 0.0);
        assert!(comp.tick(0.0));
        assert!(!comp.tick(-0.1));

        comp.set_sync_rate_hz(10.0);
        assert!((comp.sync_interval - 0.1).abs() < 1e-5);

        comp.set_sync_rate_hz(0.0);
        assert_eq!(comp.sync_interval, 0.0);
    }

    #[test]
    fn consume_sync_requires_both_ready_and_dirty() {
        let mut comp = NetworkIdentityComponent::new(3);
        comp.set_sync_interval(0.1);

        // Ready, but not dirty.
        assert_eq!(comp.consume_sync(0.1), None);

        // Dirty, but not ready.
        comp.mark_dirty(DIRTY_TRANSFORM | DIRTY_VELOCITY);
        assert_eq!(comp.consume_sync(0.05), None);
        assert!(comp.is_dirty());

        // Dirty and ready.
        let flushed = comp.consume_sync(0.06);
        assert_eq!(flushed, Some(DIRTY_TRANSFORM | DIRTY_VELOCITY));
        assert!(!comp.is_dirty());
    }

    #[test]
    fn dirty_bitmask_operations_and_bounds() {
        let mut comp = NetworkIdentityComponent::new(4);
        assert!(!comp.is_mask_dirty(DIRTY_NONE));

        comp.mark_dirty_bit(0);
        comp.mark_dirty_bit(DIRTY_CUSTOM_BASE_BIT);
        comp.mark_dirty_bit(63);
        // Out-of-range bits are safely ignored.
        comp.mark_dirty_bit(64);
        comp.mark_dirty_bit(u32::MAX);

        assert_eq!(comp.dirty_count(), 3);
        assert!(comp.is_bit_dirty(0));
        assert!(comp.is_bit_dirty(DIRTY_CUSTOM_BASE_BIT));
        assert!(comp.is_bit_dirty(63));
        assert!(!comp.is_bit_dirty(64));

        comp.clear_dirty(DIRTY_TRANSFORM);
        assert!(!comp.is_bit_dirty(0));
        assert_eq!(comp.dirty_count(), 2);

        let taken = comp.take_dirty();
        assert_eq!(taken, (1u64 << DIRTY_CUSTOM_BASE_BIT) | (1u64 << 63));
        assert!(!comp.is_dirty());

        comp.mark_dirty(DIRTY_ALL);
        assert_eq!(comp.dirty_count(), 64);
        comp.clear_all_dirty();
        assert!(!comp.is_dirty());
    }

    #[test]
    fn serde_json_round_trip() {
        let mut comp = NetworkIdentityComponent::with_owner(77, 12, AuthorityFlags::TRANSFORM);
        comp.set_sync_interval(0.25);
        comp.sync_accumulator = 0.1;
        comp.mark_dirty(DIRTY_TRANSFORM | DIRTY_HEALTH);

        let json = serde_json::to_string(&comp).expect("serialize NetworkIdentityComponent");
        let decoded: NetworkIdentityComponent =
            serde_json::from_str(&json).expect("deserialize NetworkIdentityComponent");

        assert_eq!(decoded, comp);
    }
}
