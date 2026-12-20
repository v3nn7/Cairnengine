//! Entity tag, 32-bit layer mask, and static classification flags component.

use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign};

use serde::{Deserialize, Serialize};

/// Default tag assigned to newly created [`TagLayerComponent`] instances.
pub const DEFAULT_TAG: &str = "Untagged";

/// Default zero-based layer index assigned to new components.
pub const DEFAULT_LAYER: u8 = 0;

/// Default 32-bit layer mask with only [`DEFAULT_LAYER`] enabled.
pub const DEFAULT_LAYER_MASK: u32 = 1 << DEFAULT_LAYER;

/// Maximum valid zero-based layer index for a 32-bit layer mask.
pub const MAX_LAYER_INDEX: u8 = 31;

/// Layer mask matching every layer (bits `0..=31`).
pub const ALL_LAYERS_MASK: u32 = u32::MAX;

/// Layer mask matching no layers.
pub const NO_LAYERS_MASK: u32 = 0;

/// Converts a zero-based layer index (`0..=31`) into its single-bit mask.
///
/// Returns `0` if `layer > MAX_LAYER_INDEX`.
#[inline]
pub const fn layer_to_mask(layer: u8) -> u32 {
    if layer <= MAX_LAYER_INDEX {
        1u32 << layer
    } else {
        0
    }
}

/// Bitflag set describing which engine subsystems may treat an entity as static.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StaticFlags(pub u32);

impl StaticFlags {
    /// No static flags enabled (fully dynamic entity).
    pub const NONE: Self = Self(0);
    /// Eligible for static draw-call batching.
    pub const BATCHING: Self = Self(1 << 0);
    /// Participates in baked / static lighting and lightmaps.
    pub const LIGHTING: Self = Self(1 << 1);
    /// Included in static navigation mesh baking.
    pub const NAVIGATION: Self = Self(1 << 2);
    /// Treated as static geometry by the physics solver.
    pub const PHYSICS: Self = Self(1 << 3);
    /// Combination of all known static flags.
    pub const ALL: Self =
        Self(Self::BATCHING.0 | Self::LIGHTING.0 | Self::NAVIGATION.0 | Self::PHYSICS.0);

    /// Returns the raw bit representation.
    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Constructs flags from raw bits, discarding any unknown bits outside [`Self::ALL`].
    #[inline]
    pub const fn from_bits_truncate(bits: u32) -> Self {
        Self(bits & Self::ALL.0)
    }

    /// Returns `true` if no bits are set.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if all known flags in [`Self::ALL`] are set.
    #[inline]
    pub const fn is_all(self) -> bool {
        (self.0 & Self::ALL.0) == Self::ALL.0
    }

    /// Returns `true` if every bit in `other` is also set in `self`.
    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` if `self` and `other` share at least one set bit.
    #[inline]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Returns the bitwise union of `self` and `other`.
    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns the bitwise intersection of `self` and `other`.
    #[inline]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    /// Returns bits set in `self` that are not set in `other`.
    #[inline]
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Sets all bits in `other`.
    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    /// Clears all bits in `other`.
    #[inline]
    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    /// Toggles all bits in `other`.
    #[inline]
    pub fn toggle(&mut self, other: Self) {
        self.0 ^= other.0;
    }

    /// Inserts or removes `other` depending on `enabled`.
    #[inline]
    pub fn set(&mut self, other: Self, enabled: bool) {
        if enabled {
            self.insert(other);
        } else {
            self.remove(other);
        }
    }
}

impl BitOr for StaticFlags {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for StaticFlags {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for StaticFlags {
    type Output = Self;

    #[inline]
    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for StaticFlags {
    #[inline]
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitXor for StaticFlags {
    type Output = Self;

    #[inline]
    fn bitxor(self, rhs: Self) -> Self::Output {
        Self(self.0 ^ rhs.0)
    }
}

impl BitXorAssign for StaticFlags {
    #[inline]
    fn bitxor_assign(&mut self, rhs: Self) {
        self.0 ^= rhs.0;
    }
}

/// Component storing an entity's tag name, 32-bit layer mask, and static flags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagLayerComponent {
    /// Human-readable classification tag (defaults to [`DEFAULT_TAG`]).
    pub tag: String,
    /// Bitmask of enabled layers (`bit i` corresponds to layer index `i` in `0..=31`).
    pub layer_mask: u32,
    /// Subsystem static optimization flags.
    pub static_flags: StaticFlags,
}

impl Default for TagLayerComponent {
    fn default() -> Self {
        Self {
            tag: DEFAULT_TAG.to_string(),
            layer_mask: DEFAULT_LAYER_MASK,
            static_flags: StaticFlags::NONE,
        }
    }
}

impl TagLayerComponent {
    /// Creates a new component with explicit tag, layer mask, and static flags.
    pub fn new(tag: impl Into<String>, layer_mask: u32, static_flags: StaticFlags) -> Self {
        Self {
            tag: tag.into(),
            layer_mask,
            static_flags,
        }
    }

    /// Returns a copy with the tag replaced.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = tag.into();
        self
    }

    /// Returns a copy with the layer mask replaced.
    pub fn with_layer_mask(mut self, layer_mask: u32) -> Self {
        self.layer_mask = layer_mask;
        self
    }

    /// Returns a copy with `layer_mask` set to the single bit for `layer`.
    ///
    /// Out-of-range layer indices (`> MAX_LAYER_INDEX`) result in [`NO_LAYERS_MASK`].
    pub fn with_layer(mut self, layer: u8) -> Self {
        self.layer_mask = layer_to_mask(layer);
        self
    }

    /// Returns a copy with the static flags replaced.
    pub fn with_static_flags(mut self, static_flags: StaticFlags) -> Self {
        self.static_flags = static_flags;
        self
    }

    // --- Tag helpers ---

    /// Updates the entity tag.
    pub fn set_tag(&mut self, tag: impl Into<String>) {
        self.tag = tag.into();
    }

    /// Resets the entity tag back to [`DEFAULT_TAG`].
    pub fn clear_tag(&mut self) {
        self.tag.clear();
        self.tag.push_str(DEFAULT_TAG);
    }

    /// Returns `true` if the tag equals [`DEFAULT_TAG`].
    #[inline]
    pub fn is_untagged(&self) -> bool {
        self.tag == DEFAULT_TAG
    }

    /// Returns `true` if the tag matches `tag` exactly.
    #[inline]
    pub fn matches_tag(&self, tag: &str) -> bool {
        self.tag == tag
    }

    /// Returns `true` if the tag matches `tag` ignoring ASCII case.
    #[inline]
    pub fn matches_tag_ignore_case(&self, tag: &str) -> bool {
        self.tag.eq_ignore_ascii_case(tag)
    }

    /// Returns `true` if the tag matches any entry in `tags` exactly.
    #[inline]
    pub fn matches_any_tag(&self, tags: &[&str]) -> bool {
        tags.iter().any(|&t| self.tag == t)
    }

    // --- Layer mask helpers ---

    /// Replaces the full 32-bit layer mask.
    #[inline]
    pub fn set_layer_mask(&mut self, mask: u32) {
        self.layer_mask = mask;
    }

    /// Sets the mask to a single layer bit.
    ///
    /// Returns `false` and leaves `layer_mask` unchanged if `layer > MAX_LAYER_INDEX`.
    pub fn set_single_layer(&mut self, layer: u8) -> bool {
        if layer > MAX_LAYER_INDEX {
            return false;
        }
        self.layer_mask = 1u32 << layer;
        true
    }

    /// Enables a single layer bit.
    ///
    /// Returns `false` if `layer > MAX_LAYER_INDEX`.
    pub fn add_layer(&mut self, layer: u8) -> bool {
        let bit = layer_to_mask(layer);
        if bit == 0 {
            return false;
        }
        self.layer_mask |= bit;
        true
    }

    /// Disables a single layer bit.
    ///
    /// Returns `false` if `layer > MAX_LAYER_INDEX`.
    pub fn remove_layer(&mut self, layer: u8) -> bool {
        let bit = layer_to_mask(layer);
        if bit == 0 {
            return false;
        }
        self.layer_mask &= !bit;
        true
    }

    /// Toggles a single layer bit.
    ///
    /// Returns `false` if `layer > MAX_LAYER_INDEX`.
    pub fn toggle_layer(&mut self, layer: u8) -> bool {
        let bit = layer_to_mask(layer);
        if bit == 0 {
            return false;
        }
        self.layer_mask ^= bit;
        true
    }

    /// Returns `true` if `layer` (`0..=31`) is set in the mask.
    #[inline]
    pub const fn has_layer(&self, layer: u8) -> bool {
        let bit = layer_to_mask(layer);
        bit != 0 && (self.layer_mask & bit) != 0
    }

    /// Returns `true` if `self.layer_mask` shares at least one bit with `query_mask`.
    #[inline]
    pub const fn matches_layer_mask(&self, query_mask: u32) -> bool {
        (self.layer_mask & query_mask) != 0
    }

    /// Returns `true` if every bit set in `required_mask` is also set in `self.layer_mask`.
    #[inline]
    pub const fn matches_all_layers(&self, required_mask: u32) -> bool {
        (self.layer_mask & required_mask) == required_mask
    }

    /// Returns the lowest enabled layer index, or `None` when the mask is empty.
    #[inline]
    pub const fn primary_layer(&self) -> Option<u8> {
        if self.layer_mask == 0 {
            None
        } else {
            Some(self.layer_mask.trailing_zeros() as u8)
        }
    }

    /// Returns the number of enabled layers.
    #[inline]
    pub const fn layer_count(&self) -> u32 {
        self.layer_mask.count_ones()
    }

    /// Iterates over all enabled layer indices in ascending order (`0..=31`).
    pub fn iter_layers(&self) -> impl Iterator<Item = u8> {
        let mut remaining = self.layer_mask;
        std::iter::from_fn(move || {
            if remaining == 0 {
                None
            } else {
                let bit = remaining.trailing_zeros() as u8;
                remaining &= remaining - 1;
                Some(bit)
            }
        })
    }

    // --- Static flag helpers ---

    /// Returns `true` if any static flag is enabled.
    #[inline]
    pub const fn is_static(&self) -> bool {
        !self.static_flags.is_empty()
    }

    /// Returns `true` if all bits in `flags` are enabled.
    #[inline]
    pub const fn is_static_for(&self, flags: StaticFlags) -> bool {
        self.static_flags.contains(flags)
    }

    /// Returns `true` if any bit in `flags` is enabled.
    #[inline]
    pub const fn has_any_static_flag(&self, flags: StaticFlags) -> bool {
        self.static_flags.intersects(flags)
    }

    /// Replaces all static flags.
    #[inline]
    pub fn set_static_flags(&mut self, flags: StaticFlags) {
        self.static_flags = flags;
    }

    /// Enables the given static flags.
    #[inline]
    pub fn add_static_flags(&mut self, flags: StaticFlags) {
        self.static_flags.insert(flags);
    }

    /// Disables the given static flags.
    #[inline]
    pub fn remove_static_flags(&mut self, flags: StaticFlags) {
        self.static_flags.remove(flags);
    }

    /// Enables or disables the given static flag(s).
    #[inline]
    pub fn set_static_flag(&mut self, flag: StaticFlags, enabled: bool) {
        self.static_flags.set(flag, enabled);
    }

    // --- Combined filter matching ---

    /// Evaluates a combined query filter against this component.
    ///
    /// - When `tag` is `Some(t)`, the tag must match `t` exactly.
    /// - When `layer_mask` is `Some(m)`, `self.layer_mask` must overlap `m`.
    /// - `required_static` must be fully contained in `self.static_flags`.
    #[inline]
    pub fn matches_filter(
        &self,
        tag: Option<&str>,
        layer_mask: Option<u32>,
        required_static: StaticFlags,
    ) -> bool {
        if tag.is_some_and(|t| !self.matches_tag(t)) {
            return false;
        }
        if layer_mask.is_some_and(|mask| !self.matches_layer_mask(mask)) {
            return false;
        }
        self.static_flags.contains(required_static)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_values() {
        let comp = TagLayerComponent::default();
        assert_eq!(comp.tag, DEFAULT_TAG);
        assert!(comp.is_untagged());
        assert_eq!(comp.layer_mask, DEFAULT_LAYER_MASK);
        assert_eq!(comp.primary_layer(), Some(DEFAULT_LAYER));
        assert_eq!(comp.layer_count(), 1);
        assert_eq!(comp.static_flags, StaticFlags::NONE);
        assert!(!comp.is_static());
    }

    #[test]
    fn builder_and_tag_matching() {
        let mut comp = TagLayerComponent::default()
            .with_tag("Player")
            .with_layer(5)
            .with_static_flags(StaticFlags::PHYSICS | StaticFlags::LIGHTING);

        assert!(!comp.is_untagged());
        assert!(comp.matches_tag("Player"));
        assert!(!comp.matches_tag("player"));
        assert!(comp.matches_tag_ignore_case("pLaYeR"));
        assert!(comp.matches_any_tag(&["Enemy", "Player"]));
        assert!(!comp.matches_any_tag(&["Enemy", "NPC"]));
        assert!(!comp.matches_any_tag(&[]));

        comp.set_tag("Enemy");
        assert!(comp.matches_tag("Enemy"));
        comp.clear_tag();
        assert!(comp.is_untagged());
    }

    #[test]
    fn layer_mask_operations_and_bounds() {
        assert_eq!(layer_to_mask(0), 1);
        assert_eq!(layer_to_mask(31), 1u32 << 31);
        assert_eq!(layer_to_mask(32), 0);
        assert_eq!(layer_to_mask(255), 0);

        let mut comp = TagLayerComponent::default();
        assert!(!comp.add_layer(32));
        assert!(!comp.remove_layer(32));
        assert!(!comp.toggle_layer(32));
        assert!(!comp.set_single_layer(32));
        assert!(!comp.has_layer(32));
        assert_eq!(comp.layer_mask, DEFAULT_LAYER_MASK);

        assert!(comp.add_layer(3));
        assert!(comp.add_layer(31));
        assert_eq!(comp.layer_count(), 3);
        assert_eq!(comp.primary_layer(), Some(0));
        assert_eq!(comp.iter_layers().collect::<Vec<_>>(), vec![0, 3, 31]);

        assert!(comp.matches_layer_mask(layer_to_mask(3) | layer_to_mask(7)));
        assert!(!comp.matches_layer_mask(layer_to_mask(7)));
        assert!(!comp.matches_layer_mask(NO_LAYERS_MASK));
        assert!(comp.matches_all_layers(layer_to_mask(0) | layer_to_mask(31)));
        assert!(!comp.matches_all_layers(layer_to_mask(0) | layer_to_mask(4)));
        assert!(comp.matches_all_layers(NO_LAYERS_MASK));

        assert!(comp.toggle_layer(0));
        assert!(!comp.has_layer(0));
        assert_eq!(comp.primary_layer(), Some(3));

        assert!(comp.remove_layer(3));
        assert_eq!(comp.iter_layers().collect::<Vec<_>>(), vec![31]);

        assert!(comp.set_single_layer(12));
        assert_eq!(comp.layer_mask, layer_to_mask(12));
        assert_eq!(comp.iter_layers().collect::<Vec<_>>(), vec![12]);

        comp.set_layer_mask(NO_LAYERS_MASK);
        assert_eq!(comp.primary_layer(), None);
        assert_eq!(comp.layer_count(), 0);
        assert!(comp.iter_layers().next().is_none());

        comp.set_layer_mask(ALL_LAYERS_MASK);
        assert_eq!(comp.layer_count(), 32);
        assert_eq!(comp.primary_layer(), Some(0));
        assert_eq!(comp.iter_layers().collect::<Vec<_>>(), (0..=31).collect::<Vec<_>>());
    }

    #[test]
    fn with_layer_out_of_range_clears_mask() {
        let comp = TagLayerComponent::default().with_layer(40);
        assert_eq!(comp.layer_mask, NO_LAYERS_MASK);
        assert_eq!(comp.primary_layer(), None);
    }

    #[test]
    fn static_flags_operations() {
        let mut flags = StaticFlags::NONE;
        assert!(flags.is_empty());
        assert!(!flags.is_all());

        flags |= StaticFlags::BATCHING;
        flags.insert(StaticFlags::NAVIGATION);
        assert!(flags.contains(StaticFlags::BATCHING));
        assert!(flags.contains(StaticFlags::NAVIGATION));
        assert!(flags.contains(StaticFlags::BATCHING | StaticFlags::NAVIGATION));
        assert!(!flags.contains(StaticFlags::LIGHTING));
        assert!(flags.intersects(StaticFlags::LIGHTING | StaticFlags::BATCHING));
        assert!(!flags.intersects(StaticFlags::LIGHTING | StaticFlags::PHYSICS));

        let diff = flags.difference(StaticFlags::BATCHING);
        assert_eq!(diff, StaticFlags::NAVIGATION);
        assert_eq!(flags.intersection(StaticFlags::ALL), flags);
        assert_eq!(
            flags.union(StaticFlags::LIGHTING | StaticFlags::PHYSICS),
            StaticFlags::ALL
        );

        flags.toggle(StaticFlags::BATCHING);
        assert!(!flags.contains(StaticFlags::BATCHING));
        flags.set(StaticFlags::PHYSICS, true);
        assert!(flags.contains(StaticFlags::PHYSICS));
        flags.set(StaticFlags::PHYSICS, false);
        assert!(!flags.contains(StaticFlags::PHYSICS));

        flags &= StaticFlags::NAVIGATION;
        assert_eq!(flags, StaticFlags::NAVIGATION);
        flags ^= StaticFlags::NAVIGATION;
        assert!(flags.is_empty());

        let truncated = StaticFlags::from_bits_truncate(u32::MAX);
        assert_eq!(truncated, StaticFlags::ALL);
        assert!(truncated.is_all());
    }

    #[test]
    fn component_static_flag_helpers_and_filter() {
        let mut comp = TagLayerComponent::new(
            "Terrain",
            layer_to_mask(1) | layer_to_mask(2),
            StaticFlags::BATCHING | StaticFlags::LIGHTING,
        );

        assert!(comp.is_static());
        assert!(comp.is_static_for(StaticFlags::BATCHING));
        assert!(!comp.is_static_for(StaticFlags::ALL));
        assert!(comp.has_any_static_flag(StaticFlags::PHYSICS | StaticFlags::LIGHTING));

        comp.add_static_flags(StaticFlags::PHYSICS);
        comp.set_static_flag(StaticFlags::NAVIGATION, true);
        assert!(comp.is_static_for(StaticFlags::ALL));

        comp.remove_static_flags(StaticFlags::BATCHING);
        assert!(!comp.is_static_for(StaticFlags::BATCHING));

        assert!(comp.matches_filter(None, None, StaticFlags::NONE));
        assert!(comp.matches_filter(
            Some("Terrain"),
            Some(layer_to_mask(2)),
            StaticFlags::LIGHTING | StaticFlags::PHYSICS,
        ));
        assert!(!comp.matches_filter(
            Some("Prop"),
            Some(layer_to_mask(2)),
            StaticFlags::NONE,
        ));
        assert!(!comp.matches_filter(
            Some("Terrain"),
            Some(layer_to_mask(9)),
            StaticFlags::NONE,
        ));
        assert!(!comp.matches_filter(
            Some("Terrain"),
            Some(layer_to_mask(1)),
            StaticFlags::BATCHING,
        ));
    }

    #[test]
    fn serde_roundtrip() {
        let comp = TagLayerComponent::new(
            "Wall",
            layer_to_mask(0) | layer_to_mask(8) | layer_to_mask(31),
            StaticFlags::BATCHING | StaticFlags::PHYSICS,
        );
        let json = serde_json::to_string(&comp).expect("serialize TagLayerComponent");
        let decoded: TagLayerComponent =
            serde_json::from_str(&json).expect("deserialize TagLayerComponent");
        assert_eq!(comp, decoded);
    }
}
