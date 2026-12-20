//! RPG progression, skill tree, equipment, merchant, crafting, and loot components.
//!
//! Designed as standalone, serde-serializable ECS components for Cairnengine.
//! All floating-point mutation helpers sanitize non-finite and negative inputs,
//! and collections use [`BTreeMap`] so serialized output is deterministic.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Sanitizes a floating-point value to a finite non-negative number.
#[inline]
fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Sanitizes a floating-point value into the inclusive range `[0.0, 1.0]`.
#[inline]
fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Advances a simple xorshift64* PRNG state and returns a pseudo-random `u64`.
#[inline]
fn next_u64(state: &mut u64) -> u64 {
    let mut x = if *state == 0 {
        0x9E37_79B9_7F4A_7C15
    } else {
        *state
    };
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Generates a pseudo-random `f32` in `[0.0, 1.0)`.
#[inline]
fn next_unit_f32(state: &mut u64) -> f32 {
    let bits = (next_u64(state) >> 40) as u32;
    (bits as f32) / ((1u32 << 24) as f32)
}

// ---------------------------------------------------------------------------
// 1. ExperienceComponent
// ---------------------------------------------------------------------------

/// Formula determining how much XP is required to advance from a given level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum XpCurve {
    /// `base + step * (level - 1)`.
    Linear {
        /// XP required to go from level 1 to level 2.
        base: u64,
        /// Additional XP added for each subsequent level.
        step: u64,
    },
    /// `base * factor^(level - 1)`.
    Exponential {
        /// XP required to go from level 1 to level 2.
        base: u64,
        /// Growth multiplier per level (clamped to `>= 1.0`).
        factor: f32,
    },
    /// `base * level^exponent`.
    Polynomial {
        /// Base scaling factor.
        base: u64,
        /// Power applied to the current level (clamped to `>= 0.0`).
        exponent: f32,
    },
}

impl Default for XpCurve {
    fn default() -> Self {
        Self::Exponential {
            base: 100,
            factor: 1.25,
        }
    }
}

/// Outcome returned by [`ExperienceComponent::add_xp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LevelUpResult {
    /// Actual XP added after multiplier scaling.
    pub xp_gained: u64,
    /// Number of levels gained in this grant.
    pub levels_gained: u32,
    /// Resulting level after XP application.
    pub new_level: u32,
    /// Skill points awarded from this grant.
    pub points_awarded: u32,
    /// True if the entity is now at `max_level`.
    pub reached_max_level: bool,
}

/// Tracks character level, experience progress, curve scaling, and unspent points.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExperienceComponent {
    /// Current character level (1-based).
    pub level: u32,
    /// Maximum achievable level.
    pub max_level: u32,
    /// Experience accumulated toward the next level.
    pub current_xp: u64,
    /// Cumulative lifetime experience earned.
    pub total_xp: u64,
    /// Unspent skill/attribute points earned from leveling.
    pub skill_points: u32,
    /// Skill points granted per level gained.
    pub points_per_level: u32,
    /// Multiplier applied to incoming XP gains.
    pub xp_multiplier: f32,
    /// Progression curve controlling XP thresholds.
    pub curve: XpCurve,
}

impl Default for ExperienceComponent {
    fn default() -> Self {
        Self {
            level: 1,
            max_level: 100,
            current_xp: 0,
            total_xp: 0,
            skill_points: 0,
            points_per_level: 1,
            xp_multiplier: 1.0,
            curve: XpCurve::default(),
        }
    }
}

impl ExperienceComponent {
    /// Creates a new experience component with a given maximum level and curve.
    pub fn new(max_level: u32, curve: XpCurve) -> Self {
        Self {
            max_level: max_level.max(1),
            curve,
            ..Self::default()
        }
    }

    /// Returns whether the entity has reached its maximum level.
    #[inline]
    pub fn is_max_level(&self) -> bool {
        self.level >= self.max_level.max(1)
    }

    /// Calculates the XP required to advance from `level` to `level + 1`.
    pub fn xp_required_for_level(&self, level: u32) -> u64 {
        let lvl = level.max(1);
        match self.curve {
            XpCurve::Linear { base, step } => base
                .saturating_add(step.saturating_mul((lvl - 1) as u64))
                .max(1),
            XpCurve::Exponential { base, factor } => {
                let safe_factor = if factor.is_finite() && factor >= 1.0 {
                    factor
                } else {
                    1.0
                };
                let value = (base.max(1) as f64) * (safe_factor as f64).powi((lvl - 1) as i32);
                if value.is_finite() && value >= 1.0 {
                    value.round().min(u64::MAX as f64) as u64
                } else {
                    u64::MAX
                }
            }
            XpCurve::Polynomial { base, exponent } => {
                let safe_exp = sanitize_non_negative(exponent);
                let value = (base.max(1) as f64) * (lvl as f64).powf(safe_exp as f64);
                if value.is_finite() && value >= 1.0 {
                    value.round().min(u64::MAX as f64) as u64
                } else {
                    u64::MAX
                }
            }
        }
    }

    /// Returns the XP needed to reach the next level, or `0` if already at max level.
    #[inline]
    pub fn xp_to_next_level(&self) -> u64 {
        if self.is_max_level() {
            0
        } else {
            self.xp_required_for_level(self.level)
        }
    }

    /// Returns normalized progress `[0.0, 1.0]` toward the next level.
    pub fn progress(&self) -> f32 {
        if self.is_max_level() {
            return 1.0;
        }
        let req = self.xp_required_for_level(self.level);
        if req == 0 {
            1.0
        } else {
            ((self.current_xp as f64) / (req as f64)).clamp(0.0, 1.0) as f32
        }
    }

    /// Adds raw XP (scaled by `xp_multiplier`) and processes any resulting level-ups.
    pub fn add_xp(&mut self, raw_amount: u64) -> LevelUpResult {
        let mult = sanitize_non_negative(self.xp_multiplier) as f64;
        let scaled = ((raw_amount as f64) * mult).round();
        let xp_gained = if scaled.is_finite() && scaled > 0.0 {
            scaled.min(u64::MAX as f64) as u64
        } else {
            0
        };

        self.total_xp = self.total_xp.saturating_add(xp_gained);

        if self.is_max_level() || xp_gained == 0 {
            return LevelUpResult {
                xp_gained,
                levels_gained: 0,
                new_level: self.level,
                points_awarded: 0,
                reached_max_level: self.is_max_level(),
            };
        }

        self.current_xp = self.current_xp.saturating_add(xp_gained);
        let mut levels_gained = 0u32;

        while !self.is_max_level() {
            let needed = self.xp_required_for_level(self.level);
            if self.current_xp >= needed {
                self.current_xp -= needed;
                self.level = self.level.saturating_add(1);
                levels_gained = levels_gained.saturating_add(1);
            } else {
                break;
            }
        }

        if self.is_max_level() {
            self.current_xp = 0;
        }

        let points_awarded = levels_gained.saturating_mul(self.points_per_level);
        self.skill_points = self.skill_points.saturating_add(points_awarded);

        LevelUpResult {
            xp_gained,
            levels_gained,
            new_level: self.level,
            points_awarded,
            reached_max_level: self.is_max_level(),
        }
    }

    /// Spends `amount` skill points if available, returning `true` on success.
    pub fn spend_skill_points(&mut self, amount: u32) -> bool {
        if self.skill_points >= amount {
            self.skill_points -= amount;
            true
        } else {
            false
        }
    }

    /// Resets level, XP, and unspent points while preserving max level and curve config.
    pub fn reset(&mut self) {
        self.level = 1;
        self.current_xp = 0;
        self.total_xp = 0;
        self.skill_points = 0;
    }
}

// ---------------------------------------------------------------------------
// 2. SkillTreeComponent
// ---------------------------------------------------------------------------

/// Static definition of a single node within a [`SkillTreeComponent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillNodeDef {
    /// Unique node identifier within the tree.
    pub id: String,
    /// Display name for UI presentation.
    pub name: String,
    /// Maximum rank attainable in this skill.
    pub max_rank: u32,
    /// Skill points required to purchase one rank.
    pub cost_per_rank: u32,
    /// IDs of prerequisite skills that must have at least rank 1.
    pub prerequisites: Vec<String>,
    /// Minimum character level required to unlock or upgrade this node.
    pub min_level: u32,
}

/// Errors returned when validating or unlocking a skill node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillUnlockError {
    /// No node with the requested ID exists in the tree.
    NotFound,
    /// The node is already at its maximum rank.
    MaxRankReached,
    /// The character's level is below the node's requirement.
    LevelTooLow {
        /// Minimum required level.
        required: u32,
        /// Character's current level.
        actual: u32,
    },
    /// A prerequisite skill has not been unlocked yet.
    MissingPrerequisite {
        /// Identifier of the missing prerequisite node.
        id: String,
    },
    /// Not enough unspent skill points to purchase the next rank.
    InsufficientPoints {
        /// Points required.
        required: u32,
        /// Points currently available.
        available: u32,
    },
}

/// Tracks a character's skill tree definitions, unlocked ranks, and point budget.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkillTreeComponent {
    /// Identifier of this skill tree (e.g. `"warrior_arms"`).
    pub tree_id: String,
    /// Node definitions keyed by skill ID.
    pub nodes: BTreeMap<String, SkillNodeDef>,
    /// Current unlocked rank per skill ID.
    pub ranks: BTreeMap<String, u32>,
    /// Unspent points available inside this tree.
    pub available_points: u32,
    /// Total points currently invested in nodes.
    pub spent_points: u32,
}

impl SkillTreeComponent {
    /// Creates an empty skill tree with the given identifier.
    pub fn new(tree_id: impl Into<String>) -> Self {
        Self {
            tree_id: tree_id.into(),
            ..Self::default()
        }
    }

    /// Registers or replaces a skill node definition in the tree.
    pub fn register_node(&mut self, node: SkillNodeDef) {
        self.nodes.insert(node.id.clone(), node);
    }

    /// Returns the current rank of a skill node (`0` if locked or unknown).
    #[inline]
    pub fn node_rank(&self, id: &str) -> u32 {
        self.ranks.get(id).copied().unwrap_or(0)
    }

    /// Returns whether a skill node has at least rank 1.
    #[inline]
    pub fn is_unlocked(&self, id: &str) -> bool {
        self.node_rank(id) > 0
    }

    /// Returns whether a skill node has reached its maximum rank.
    pub fn is_maxed(&self, id: &str) -> bool {
        self.nodes
            .get(id)
            .map(|n| self.node_rank(id) >= n.max_rank)
            .unwrap_or(false)
    }

    /// Checks whether a rank can currently be unlocked for the given character level.
    pub fn can_unlock(&self, id: &str, character_level: u32) -> Result<(), SkillUnlockError> {
        let node = self.nodes.get(id).ok_or(SkillUnlockError::NotFound)?;
        let current_rank = self.node_rank(id);
        if current_rank >= node.max_rank {
            return Err(SkillUnlockError::MaxRankReached);
        }
        if character_level < node.min_level {
            return Err(SkillUnlockError::LevelTooLow {
                required: node.min_level,
                actual: character_level,
            });
        }
        for prereq in &node.prerequisites {
            if !self.is_unlocked(prereq) {
                return Err(SkillUnlockError::MissingPrerequisite { id: prereq.clone() });
            }
        }
        if self.available_points < node.cost_per_rank {
            return Err(SkillUnlockError::InsufficientPoints {
                required: node.cost_per_rank,
                available: self.available_points,
            });
        }
        Ok(())
    }

    /// Purchases the next rank of `id` if all requirements are met, returning the new rank.
    pub fn unlock(&mut self, id: &str, character_level: u32) -> Result<u32, SkillUnlockError> {
        self.can_unlock(id, character_level)?;
        let cost = self
            .nodes
            .get(id)
            .ok_or(SkillUnlockError::NotFound)?
            .cost_per_rank;
        self.available_points -= cost;
        self.spent_points = self.spent_points.saturating_add(cost);
        let entry = self.ranks.entry(id.to_string()).or_insert(0);
        *entry = entry.saturating_add(1);
        Ok(*entry)
    }

    /// Adds unspent skill points to this tree.
    #[inline]
    pub fn grant_points(&mut self, amount: u32) {
        self.available_points = self.available_points.saturating_add(amount);
    }

    /// Clears all allocated ranks and refunds spent points into `available_points`.
    pub fn respec(&mut self) -> u32 {
        let refunded = self.spent_points;
        self.ranks.clear();
        self.available_points = self.available_points.saturating_add(refunded);
        self.spent_points = 0;
        refunded
    }

    /// Returns the number of distinct skill nodes with rank > 0.
    #[inline]
    pub fn unlocked_count(&self) -> usize {
        self.ranks.values().filter(|&&r| r > 0).count()
    }
}

// ---------------------------------------------------------------------------
// 3. EquipmentSlotsComponent
// ---------------------------------------------------------------------------

/// Standard and extensible equipment slot identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EquipmentSlot {
    /// Helmet or headwear.
    Head,
    /// Chest armor or cuirass.
    Chest,
    /// Greaves or legwear.
    Legs,
    /// Boots or footwear.
    Feet,
    /// Gloves or gauntlets.
    Hands,
    /// Primary weapon or tool.
    MainHand,
    /// Shield or secondary weapon.
    OffHand,
    /// Left finger ring slot.
    RingLeft,
    /// Right finger ring slot.
    RingRight,
    /// Necklace or amulet slot.
    Amulet,
    /// Cloak, cape, or back accessory.
    Cloak,
    /// Custom game-specific slot identified by numeric index.
    Custom(u16),
}

/// An item currently worn or wielded inside an [`EquipmentSlotsComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquippedItem {
    /// Catalog item identifier.
    pub item_id: String,
    /// Human-readable item name.
    pub display_name: String,
    /// Slot this item is designed to fit.
    pub slot: EquipmentSlot,
    /// Minimum character level required to equip this item.
    pub level_req: u32,
    /// Current durability points (`0.0` means broken when `max_durability > 0.0`).
    pub durability: f32,
    /// Maximum durability (`0.0` indicates an indestructible item).
    pub max_durability: f32,
    /// Flat stat modifiers granted while equipped and unbroken.
    pub stat_bonuses: BTreeMap<String, f32>,
}

impl EquippedItem {
    /// Returns whether the item has broken due to zero durability.
    #[inline]
    pub fn is_broken(&self) -> bool {
        self.max_durability > 0.0 && self.durability <= 0.0
    }

    /// Returns normalized durability ratio in `[0.0, 1.0]`.
    pub fn durability_ratio(&self) -> f32 {
        if self.max_durability <= 0.0 || !self.max_durability.is_finite() {
            return 1.0;
        }
        (sanitize_non_negative(self.durability) / self.max_durability).clamp(0.0, 1.0)
    }

    /// Reduces durability by `amount`, clamping at `0.0`.
    pub fn damage_durability(&mut self, amount: f32) {
        if self.max_durability <= 0.0 {
            return;
        }
        let loss = sanitize_non_negative(amount);
        self.durability = (self.durability - loss).clamp(0.0, self.max_durability);
    }

    /// Restores durability by `amount`, clamping at `max_durability`.
    pub fn repair(&mut self, amount: f32) {
        if self.max_durability <= 0.0 {
            return;
        }
        let gain = sanitize_non_negative(amount);
        self.durability = (self.durability + gain).clamp(0.0, self.max_durability);
    }

    /// Fully restores item durability to `max_durability`.
    pub fn repair_full(&mut self) {
        if self.max_durability > 0.0 {
            self.durability = self.max_durability;
        }
    }
}

/// Errors returned when modifying equipped items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EquipmentError {
    /// The target slot is currently locked and cannot be changed.
    SlotLocked,
    /// The item's declared slot does not match the requested slot.
    SlotMismatch {
        /// Slot requested by the caller.
        expected: EquipmentSlot,
        /// Slot defined on the item.
        actual: EquipmentSlot,
    },
    /// The character's level does not meet the item's requirement.
    LevelTooLow {
        /// Minimum required level.
        required: u32,
        /// Character's current level.
        actual: u32,
    },
}

/// Tracks equipped items per slot, locked slots, durability, and aggregate stat bonuses.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EquipmentSlotsComponent {
    /// Currently equipped items keyed by slot.
    pub slots: BTreeMap<EquipmentSlot, EquippedItem>,
    /// Slots temporarily prevented from equipping or unequipping.
    pub locked_slots: Vec<EquipmentSlot>,
}

impl EquipmentSlotsComponent {
    /// Creates a new empty equipment component.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether `slot` is currently locked.
    #[inline]
    pub fn is_slot_locked(&self, slot: EquipmentSlot) -> bool {
        self.locked_slots.contains(&slot)
    }

    /// Locks `slot`, preventing equip/unequip operations until unlocked.
    pub fn lock_slot(&mut self, slot: EquipmentSlot) {
        if !self.is_slot_locked(slot) {
            self.locked_slots.push(slot);
        }
    }

    /// Unlocks `slot` if it was locked.
    pub fn unlock_slot(&mut self, slot: EquipmentSlot) {
        self.locked_slots.retain(|&s| s != slot);
    }

    /// Equips `item` into `slot`, returning any previously equipped item.
    pub fn equip(
        &mut self,
        slot: EquipmentSlot,
        item: EquippedItem,
        character_level: u32,
    ) -> Result<Option<EquippedItem>, EquipmentError> {
        if self.is_slot_locked(slot) {
            return Err(EquipmentError::SlotLocked);
        }
        if item.slot != slot {
            return Err(EquipmentError::SlotMismatch {
                expected: slot,
                actual: item.slot,
            });
        }
        if character_level < item.level_req {
            return Err(EquipmentError::LevelTooLow {
                required: item.level_req,
                actual: character_level,
            });
        }
        Ok(self.slots.insert(slot, item))
    }

    /// Unequips the item in `slot` if present and unlocked.
    pub fn unequip(&mut self, slot: EquipmentSlot) -> Result<Option<EquippedItem>, EquipmentError> {
        if self.is_slot_locked(slot) {
            return Err(EquipmentError::SlotLocked);
        }
        Ok(self.slots.remove(&slot))
    }

    /// Returns an immutable reference to the item in `slot`.
    #[inline]
    pub fn get(&self, slot: EquipmentSlot) -> Option<&EquippedItem> {
        self.slots.get(&slot)
    }

    /// Returns a mutable reference to the item in `slot`.
    #[inline]
    pub fn get_mut(&mut self, slot: EquipmentSlot) -> Option<&mut EquippedItem> {
        self.slots.get_mut(&slot)
    }

    /// Computes combined stat bonuses from all equipped, unbroken items.
    pub fn total_stat_bonuses(&self) -> BTreeMap<String, f32> {
        let mut totals: BTreeMap<String, f32> = BTreeMap::new();
        for item in self.slots.values() {
            if item.is_broken() {
                continue;
            }
            for (stat, &value) in &item.stat_bonuses {
                if value.is_finite() {
                    *totals.entry(stat.clone()).or_insert(0.0) += value;
                }
            }
        }
        totals
    }

    /// Returns the combined bonus for a single named stat across unbroken gear.
    pub fn stat_bonus(&self, stat: &str) -> f32 {
        self.slots
            .values()
            .filter(|item| !item.is_broken())
            .filter_map(|item| item.stat_bonuses.get(stat))
            .filter(|v| v.is_finite())
            .sum()
    }

    /// Returns the number of currently occupied equipment slots.
    #[inline]
    pub fn equipped_count(&self) -> usize {
        self.slots.len()
    }

    /// Applies durability damage to the item in `slot`, returning `true` if it just broke.
    pub fn damage_slot_durability(&mut self, slot: EquipmentSlot, amount: f32) -> bool {
        if let Some(item) = self.slots.get_mut(&slot) {
            let was_broken = item.is_broken();
            item.damage_durability(amount);
            !was_broken && item.is_broken()
        } else {
            false
        }
    }

    /// Fully repairs every equipped item.
    pub fn repair_all(&mut self) {
        for item in self.slots.values_mut() {
            item.repair_full();
        }
    }
}

// ---------------------------------------------------------------------------
// 4. MerchantComponent
// ---------------------------------------------------------------------------

/// Single inventory entry offered for sale by a [`MerchantComponent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerchantStockItem {
    /// Catalog item identifier.
    pub item_id: String,
    /// Base unit price before merchant multipliers.
    pub base_price: u64,
    /// Currently available quantity (ignored when `infinite` is true).
    pub quantity: u32,
    /// Whether this item never runs out of stock.
    pub infinite: bool,
    /// Quantity restored when the merchant restocks.
    pub initial_quantity: u32,
    /// Whether this entry replenishes on restock.
    pub restocks: bool,
}

/// Errors returned when executing a buy or sell trade with a merchant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TradeError {
    /// The requested item is not sold by this merchant.
    ItemNotFound,
    /// The merchant does not have enough stock remaining.
    OutOfStock,
    /// The buyer or merchant lacks sufficient currency.
    InsufficientFunds {
        /// Currency required for the transaction.
        required: u64,
        /// Currency currently available.
        available: u64,
    },
    /// This merchant does not purchase items from players.
    NotBuying,
}

/// NPC merchant inventory, pricing multipliers, currency reserve, and restock timer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MerchantComponent {
    /// Unique identifier for this vendor.
    pub merchant_id: String,
    /// Currency key used for transactions (e.g. `"gold"`).
    pub currency_id: String,
    /// Merchant's current currency reserve for buying player items.
    pub gold: u64,
    /// Multiplier applied to item base prices when the player buys.
    pub buy_price_multiplier: f32,
    /// Multiplier applied to item base prices when the player sells.
    pub sell_price_multiplier: f32,
    /// Whether the merchant buys items from players.
    pub accepts_player_items: bool,
    /// Seconds between automatic restocks (`0.0` disables automatic restocking).
    pub restock_interval: f32,
    /// Elapsed time accumulated toward the next restock.
    pub restock_timer: f32,
    /// Items currently stocked by the merchant keyed by item ID.
    pub stock: BTreeMap<String, MerchantStockItem>,
}

impl Default for MerchantComponent {
    fn default() -> Self {
        Self {
            merchant_id: String::new(),
            currency_id: "gold".to_string(),
            gold: 1000,
            buy_price_multiplier: 1.0,
            sell_price_multiplier: 0.5,
            accepts_player_items: true,
            restock_interval: 0.0,
            restock_timer: 0.0,
            stock: BTreeMap::new(),
        }
    }
}

impl MerchantComponent {
    /// Creates a new merchant with the given ID and starting gold reserve.
    pub fn new(merchant_id: impl Into<String>, gold: u64) -> Self {
        Self {
            merchant_id: merchant_id.into(),
            gold,
            ..Self::default()
        }
    }

    /// Adds or replaces a stock entry in the merchant's catalog.
    pub fn add_stock(&mut self, item: MerchantStockItem) {
        self.stock.insert(item.item_id.clone(), item);
    }

    /// Computes the total price for a player buying `quantity` of `item_id`.
    pub fn buy_price(&self, item_id: &str, quantity: u32) -> Option<u64> {
        let item = self.stock.get(item_id)?;
        let mult = sanitize_non_negative(self.buy_price_multiplier) as f64;
        let raw = (item.base_price as f64) * (quantity as f64) * mult;
        Some(if raw.is_finite() && raw > 0.0 {
            raw.round().min(u64::MAX as f64) as u64
        } else {
            0
        })
    }

    /// Computes the total payout a merchant offers for `quantity` of an item.
    pub fn sell_price(&self, base_price: u64, quantity: u32) -> u64 {
        let mult = sanitize_non_negative(self.sell_price_multiplier) as f64;
        let raw = (base_price as f64) * (quantity as f64) * mult;
        if raw.is_finite() && raw > 0.0 {
            raw.round().min(u64::MAX as f64) as u64
        } else {
            0
        }
    }

    /// Processes a player buying `quantity` of `item_id` with `buyer_gold`.
    ///
    /// On success, deducts stock (unless infinite), credits the merchant's gold,
    /// and returns the total cost charged to the buyer.
    pub fn buy_from_merchant(
        &mut self,
        item_id: &str,
        quantity: u32,
        buyer_gold: u64,
    ) -> Result<u64, TradeError> {
        if quantity == 0 {
            return Ok(0);
        }
        let price = self
            .buy_price(item_id, quantity)
            .ok_or(TradeError::ItemNotFound)?;
        let entry = self.stock.get(item_id).ok_or(TradeError::ItemNotFound)?;
        if !entry.infinite && entry.quantity < quantity {
            return Err(TradeError::OutOfStock);
        }
        if buyer_gold < price {
            return Err(TradeError::InsufficientFunds {
                required: price,
                available: buyer_gold,
            });
        }
        if let Some(item) = self.stock.get_mut(item_id) {
            if !item.infinite {
                item.quantity -= quantity;
            }
        }
        self.gold = self.gold.saturating_add(price);
        Ok(price)
    }

    /// Processes a player selling `quantity` of an item to this merchant.
    ///
    /// On success, deducts the payout from the merchant's gold, adds the item
    /// to stock (if already tracked and finite), and returns the payout amount.
    pub fn sell_to_merchant(
        &mut self,
        item_id: &str,
        base_price: u64,
        quantity: u32,
    ) -> Result<u64, TradeError> {
        if !self.accepts_player_items {
            return Err(TradeError::NotBuying);
        }
        if quantity == 0 {
            return Ok(0);
        }
        let payout = self.sell_price(base_price, quantity);
        if self.gold < payout {
            return Err(TradeError::InsufficientFunds {
                required: payout,
                available: self.gold,
            });
        }
        self.gold -= payout;
        if let Some(item) = self.stock.get_mut(item_id) {
            if !item.infinite {
                item.quantity = item.quantity.saturating_add(quantity);
            }
        }
        Ok(payout)
    }

    /// Immediately restores all restockable finite items to their initial quantities.
    pub fn restock_now(&mut self) {
        for item in self.stock.values_mut() {
            if !item.infinite && item.restocks {
                item.quantity = item.initial_quantity;
            }
        }
        self.restock_timer = 0.0;
    }

    /// Advances the restock timer by `dt` seconds, returning `true` if a restock occurred.
    pub fn tick(&mut self, dt: f32) -> bool {
        let safe_dt = sanitize_non_negative(dt);
        if self.restock_interval <= 0.0 || !self.restock_interval.is_finite() {
            return false;
        }
        self.restock_timer += safe_dt;
        if self.restock_timer >= self.restock_interval {
            self.restock_now();
            true
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------
// 5. CraftStationComponent
// ---------------------------------------------------------------------------

/// Ingredient requirement for a [`CraftRecipe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ingredient {
    /// Required catalog item ID.
    pub item_id: String,
    /// Number of units consumed.
    pub quantity: u32,
}

/// Recipe that can be crafted at a [`CraftStationComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftRecipe {
    /// Unique recipe identifier.
    pub recipe_id: String,
    /// Produced item ID.
    pub output_item_id: String,
    /// Number of output items produced per craft.
    pub output_quantity: u32,
    /// Base crafting duration in seconds.
    pub craft_time: f32,
    /// Minimum station tier required.
    pub required_tier: u32,
    /// Required input ingredients.
    pub ingredients: Vec<Ingredient>,
}

/// Active job currently queued or in progress at a crafting station.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveCraftJob {
    /// Recipe being crafted.
    pub recipe_id: String,
    /// Item ID that will be produced.
    pub output_item_id: String,
    /// Number of output items to produce.
    pub output_quantity: u32,
    /// Remaining duration in seconds.
    pub remaining_time: f32,
    /// Total duration in seconds.
    pub total_time: f32,
}

/// Errors returned when validating or queueing a crafting recipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CraftError {
    /// No recipe with the given ID exists at this station.
    RecipeNotFound,
    /// The station's tier is lower than the recipe requires.
    TierTooLow {
        /// Minimum required station tier.
        required: u32,
        /// Current station tier.
        actual: u32,
    },
    /// The crafting queue has reached its maximum capacity.
    QueueFull {
        /// Maximum number of concurrent queued jobs.
        max: usize,
    },
}

/// Crafting station storing recipes, tier level, speed multiplier, and active job queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraftStationComponent {
    /// Unique identifier for this station instance.
    pub station_id: String,
    /// Category tag (e.g. `"anvil"`, `"alchemy"`, `"workbench"`).
    pub station_type: String,
    /// Station upgrade tier controlling which recipes are available.
    pub tier: u32,
    /// Maximum number of jobs allowed in the queue.
    pub max_queue_size: usize,
    /// Multiplier applied to crafting speed when ticking.
    pub speed_multiplier: f32,
    /// Known recipes keyed by recipe ID.
    pub recipes: BTreeMap<String, CraftRecipe>,
    /// FIFO queue of active crafting jobs (index 0 is currently crafting).
    pub queue: Vec<ActiveCraftJob>,
}

impl Default for CraftStationComponent {
    fn default() -> Self {
        Self {
            station_id: String::new(),
            station_type: "workbench".to_string(),
            tier: 1,
            max_queue_size: 4,
            speed_multiplier: 1.0,
            recipes: BTreeMap::new(),
            queue: Vec::new(),
        }
    }
}

impl CraftStationComponent {
    /// Creates a new crafting station with the given ID, type, and tier.
    pub fn new(station_id: impl Into<String>, station_type: impl Into<String>, tier: u32) -> Self {
        Self {
            station_id: station_id.into(),
            station_type: station_type.into(),
            tier: tier.max(1),
            ..Self::default()
        }
    }

    /// Registers or replaces a crafting recipe on this station.
    pub fn add_recipe(&mut self, recipe: CraftRecipe) {
        self.recipes.insert(recipe.recipe_id.clone(), recipe);
    }

    /// Validates whether `recipe_id` can be queued on this station.
    pub fn can_craft(&self, recipe_id: &str) -> Result<&CraftRecipe, CraftError> {
        let recipe = self
            .recipes
            .get(recipe_id)
            .ok_or(CraftError::RecipeNotFound)?;
        if self.tier < recipe.required_tier {
            return Err(CraftError::TierTooLow {
                required: recipe.required_tier,
                actual: self.tier,
            });
        }
        if self.queue.len() >= self.max_queue_size {
            return Err(CraftError::QueueFull {
                max: self.max_queue_size,
            });
        }
        Ok(recipe)
    }

    /// Enqueues a crafting job for `recipe_id` if eligible.
    pub fn start_craft(&mut self, recipe_id: &str) -> Result<(), CraftError> {
        let recipe = self.can_craft(recipe_id)?;
        let total_time = sanitize_non_negative(recipe.craft_time);
        let job = ActiveCraftJob {
            recipe_id: recipe.recipe_id.clone(),
            output_item_id: recipe.output_item_id.clone(),
            output_quantity: recipe.output_quantity,
            remaining_time: total_time,
            total_time,
        };
        self.queue.push(job);
        Ok(())
    }

    /// Cancels and returns the queued job at `index`, if present.
    pub fn cancel_job(&mut self, index: usize) -> Option<ActiveCraftJob> {
        if index < self.queue.len() {
            Some(self.queue.remove(index))
        } else {
            None
        }
    }

    /// Advances active crafting jobs by `dt` seconds and returns completed `(item_id, qty)` pairs.
    pub fn tick(&mut self, dt: f32) -> Vec<(String, u32)> {
        let mut remaining_dt =
            sanitize_non_negative(dt) * sanitize_non_negative(self.speed_multiplier);
        let mut completed = Vec::new();

        while let Some(front) = self.queue.first_mut() {
            if front.remaining_time <= remaining_dt {
                remaining_dt -= front.remaining_time;
                let done = self.queue.remove(0);
                completed.push((done.output_item_id, done.output_quantity));
            } else {
                front.remaining_time -= remaining_dt;
                break;
            }
        }

        completed
    }

    /// Returns normalized progress `[0.0, 1.0]` for the job at the head of the queue.
    pub fn active_progress(&self) -> f32 {
        match self.queue.first() {
            None => 0.0,
            Some(job) if job.total_time <= 0.0 => 1.0,
            Some(job) => (1.0 - (job.remaining_time / job.total_time)).clamp(0.0, 1.0),
        }
    }

    /// Returns whether the station currently has at least one queued job.
    #[inline]
    pub fn is_busy(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Lists all recipes unlocked at this station's current tier.
    pub fn craftable_recipes(&self) -> Vec<&CraftRecipe> {
        self.recipes
            .values()
            .filter(|r| self.tier >= r.required_tier)
            .collect()
    }
}

// ---------------------------------------------------------------------------
// 6. LootTableComponent
// ---------------------------------------------------------------------------

/// Rarity classification for loot entries and rolled drops.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub enum LootRarity {
    /// Standard drop.
    #[default]
    Common,
    /// Slightly improved drop.
    Uncommon,
    /// Rare drop.
    Rare,
    /// Very rare drop.
    Epic,
    /// Exceptional top-tier drop.
    Legendary,
}

/// Single weighted entry within a [`LootTableComponent`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LootEntry {
    /// Catalog item identifier.
    pub item_id: String,
    /// Relative selection weight for non-guaranteed rolls.
    pub weight: f32,
    /// Minimum quantity dropped.
    pub min_qty: u32,
    /// Maximum quantity dropped.
    pub max_qty: u32,
    /// Rarity tier of this item.
    pub rarity: LootRarity,
    /// If true, this entry always drops once regardless of rolls or `drop_chance`.
    pub guaranteed: bool,
}

/// Concrete item drop produced by rolling a [`LootTableComponent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LootDrop {
    /// Catalog item identifier.
    pub item_id: String,
    /// Rolled quantity.
    pub quantity: u32,
    /// Rarity tier of the dropped item.
    pub rarity: LootRarity,
}

/// Weighted, deterministic loot table supporting guaranteed drops, luck, and multi-rolls.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LootTableComponent {
    /// Unique identifier for this loot table.
    pub table_id: String,
    /// Number of independent weighted rolls performed per loot event.
    pub rolls: u32,
    /// Probability `[0.0, 1.0]` that each non-guaranteed roll produces a drop.
    pub drop_chance: f32,
    /// Bonus multiplier added to weights of non-`Common` entries.
    pub luck_bonus: f32,
    /// Candidate entries in this table.
    pub entries: Vec<LootEntry>,
    /// Internal PRNG state for deterministic rolls.
    pub rng_state: u64,
}

impl Default for LootTableComponent {
    fn default() -> Self {
        Self {
            table_id: String::new(),
            rolls: 1,
            drop_chance: 1.0,
            luck_bonus: 0.0,
            entries: Vec::new(),
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl LootTableComponent {
    /// Creates a new loot table with a given ID, roll count, and PRNG seed.
    pub fn new(table_id: impl Into<String>, rolls: u32, seed: u64) -> Self {
        Self {
            table_id: table_id.into(),
            rolls,
            rng_state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
            ..Self::default()
        }
    }

    /// Appends an entry to the loot table.
    pub fn add_entry(&mut self, entry: LootEntry) {
        self.entries.push(entry);
    }

    /// Resets the internal PRNG seed.
    #[inline]
    pub fn set_seed(&mut self, seed: u64) {
        self.rng_state = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
    }

    /// Computes the effective weight of a single entry considering `luck_bonus`.
    fn effective_weight(&self, entry: &LootEntry) -> f32 {
        let base = sanitize_non_negative(entry.weight);
        if base <= 0.0 {
            return 0.0;
        }
        let luck = sanitize_non_negative(self.luck_bonus);
        match entry.rarity {
            LootRarity::Common => base,
            _ => base * (1.0 + luck),
        }
    }

    /// Sum of effective weights across all non-guaranteed entries.
    pub fn total_weight(&self) -> f32 {
        self.entries
            .iter()
            .filter(|e| !e.guaranteed)
            .map(|e| self.effective_weight(e))
            .sum()
    }

    /// Returns all entries marked as guaranteed drops.
    pub fn guaranteed_entries(&self) -> Vec<&LootEntry> {
        self.entries.iter().filter(|e| e.guaranteed).collect()
    }

    /// Rolls a quantity between `min_qty` and `max_qty` inclusive.
    fn roll_quantity(&mut self, min_qty: u32, max_qty: u32) -> u32 {
        let lo = min_qty.min(max_qty);
        let hi = min_qty.max(max_qty);
        if lo == hi {
            return lo;
        }
        let span = (hi - lo) as u64 + 1;
        lo + (next_u64(&mut self.rng_state) % span) as u32
    }

    /// Executes guaranteed drops plus `self.rolls` weighted rolls.
    pub fn roll(&mut self) -> Vec<LootDrop> {
        let mut drops = Vec::new();

        // Guaranteed entries always drop first.
        let guaranteed: Vec<(String, u32, u32, LootRarity)> = self
            .entries
            .iter()
            .filter(|e| e.guaranteed)
            .map(|e| (e.item_id.clone(), e.min_qty, e.max_qty, e.rarity))
            .collect();

        for (item_id, min_q, max_q, rarity) in guaranteed {
            let quantity = self.roll_quantity(min_q, max_q);
            if quantity > 0 {
                drops.push(LootDrop {
                    item_id,
                    quantity,
                    rarity,
                });
            }
        }

        // Precompute weighted candidates.
        let chance = sanitize_unit(self.drop_chance);
        let candidates: Vec<(usize, f32)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.guaranteed)
            .map(|(idx, e)| (idx, self.effective_weight(e)))
            .filter(|(_, w)| *w > 0.0)
            .collect();
        let total: f32 = candidates.iter().map(|(_, w)| *w).sum();

        if total <= 0.0 || chance <= 0.0 {
            return drops;
        }

        for _ in 0..self.rolls {
            if next_unit_f32(&mut self.rng_state) > chance {
                continue;
            }
            let target = next_unit_f32(&mut self.rng_state) * total;
            let mut accum = 0.0;
            let mut chosen_idx = candidates[candidates.len() - 1].0;
            for &(idx, weight) in &candidates {
                accum += weight;
                if target < accum {
                    chosen_idx = idx;
                    break;
                }
            }
            let (item_id, min_q, max_q, rarity) = {
                let entry = &self.entries[chosen_idx];
                (
                    entry.item_id.clone(),
                    entry.min_qty,
                    entry.max_qty,
                    entry.rarity,
                )
            };
            let quantity = self.roll_quantity(min_q, max_q);
            if quantity > 0 {
                drops.push(LootDrop {
                    item_id,
                    quantity,
                    rarity,
                });
            }
        }

        drops
    }

    /// Sets the PRNG seed and immediately performs a roll.
    pub fn roll_with_seed(&mut self, seed: u64) -> Vec<LootDrop> {
        self.set_seed(seed);
        self.roll()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn experience_multi_level_up_and_cap() {
        let mut xp = ExperienceComponent::new(
            3,
            XpCurve::Linear {
                base: 100,
                step: 50,
            },
        );
        xp.points_per_level = 2;

        // Need 100 for L2, 150 for L3 (total 250). Give 400 -> cap at L3.
        let res = xp.add_xp(400);
        assert_eq!(res.levels_gained, 2);
        assert_eq!(res.new_level, 3);
        assert_eq!(res.points_awarded, 4);
        assert!(res.reached_max_level);
        assert_eq!(xp.current_xp, 0);
        assert_eq!(xp.progress(), 1.0);
        assert!(xp.spend_skill_points(3));
        assert!(!xp.spend_skill_points(2));
        assert_eq!(xp.skill_points, 1);

        let json = serde_json::to_string(&xp).expect("serialize experience");
        let roundtrip: ExperienceComponent =
            serde_json::from_str(&json).expect("deserialize experience");
        assert_eq!(roundtrip.level, 3);
        assert_eq!(roundtrip.skill_points, 1);
    }

    #[test]
    fn experience_multiplier_and_reset() {
        let mut xp = ExperienceComponent::new(10, XpCurve::Linear { base: 100, step: 0 });
        xp.xp_multiplier = 2.0;
        let res = xp.add_xp(30);
        assert_eq!(res.xp_gained, 60);
        assert!((xp.progress() - 0.6).abs() < 1e-4);

        xp.reset();
        assert_eq!(xp.level, 1);
        assert_eq!(xp.current_xp, 0);
        assert_eq!(xp.total_xp, 0);
    }

    #[test]
    fn skill_tree_prereqs_unlock_and_respec() {
        let mut tree = SkillTreeComponent::new("mage");
        tree.register_node(SkillNodeDef {
            id: "fireball".to_string(),
            name: "Fireball".to_string(),
            max_rank: 2,
            cost_per_rank: 1,
            prerequisites: vec![],
            min_level: 1,
        });
        tree.register_node(SkillNodeDef {
            id: "meteor".to_string(),
            name: "Meteor".to_string(),
            max_rank: 1,
            cost_per_rank: 2,
            prerequisites: vec!["fireball".to_string()],
            min_level: 5,
        });
        tree.grant_points(4);

        assert_eq!(
            tree.unlock("meteor", 5),
            Err(SkillUnlockError::MissingPrerequisite {
                id: "fireball".to_string()
            })
        );
        assert_eq!(tree.unlock("fireball", 1), Ok(1));
        assert_eq!(
            tree.unlock("meteor", 3),
            Err(SkillUnlockError::LevelTooLow {
                required: 5,
                actual: 3
            })
        );
        assert_eq!(tree.unlock("meteor", 5), Ok(1));
        assert_eq!(tree.unlocked_count(), 2);
        assert_eq!(tree.available_points, 1);
        assert_eq!(tree.spent_points, 3);

        let refunded = tree.respec();
        assert_eq!(refunded, 3);
        assert_eq!(tree.available_points, 4);
        assert_eq!(tree.unlocked_count(), 0);

        let json = serde_json::to_string(&tree).expect("serialize skill tree");
        let back: SkillTreeComponent = serde_json::from_str(&json).expect("deserialize skill tree");
        assert_eq!(back.tree_id, "mage");
    }

    #[test]
    fn equipment_slots_bonuses_locks_and_durability() {
        let mut eq = EquipmentSlotsComponent::new();
        let mut sword_stats = BTreeMap::new();
        sword_stats.insert("attack".to_string(), 15.0);

        let sword = EquippedItem {
            item_id: "iron_sword".to_string(),
            display_name: "Iron Sword".to_string(),
            slot: EquipmentSlot::MainHand,
            level_req: 2,
            durability: 10.0,
            max_durability: 10.0,
            stat_bonuses: sword_stats,
        };

        assert_eq!(
            eq.equip(EquipmentSlot::OffHand, sword.clone(), 5),
            Err(EquipmentError::SlotMismatch {
                expected: EquipmentSlot::OffHand,
                actual: EquipmentSlot::MainHand
            })
        );
        assert_eq!(
            eq.equip(EquipmentSlot::MainHand, sword.clone(), 1),
            Err(EquipmentError::LevelTooLow {
                required: 2,
                actual: 1
            })
        );
        assert!(eq.equip(EquipmentSlot::MainHand, sword, 5).is_ok());
        assert_eq!(eq.stat_bonus("attack"), 15.0);

        // Break the sword -> bonus drops to 0 until repaired.
        assert!(eq.damage_slot_durability(EquipmentSlot::MainHand, 12.0));
        assert_eq!(eq.stat_bonus("attack"), 0.0);
        eq.repair_all();
        assert_eq!(eq.stat_bonus("attack"), 15.0);

        eq.lock_slot(EquipmentSlot::MainHand);
        assert_eq!(
            eq.unequip(EquipmentSlot::MainHand),
            Err(EquipmentError::SlotLocked)
        );
        eq.unlock_slot(EquipmentSlot::MainHand);
        assert!(
            eq.unequip(EquipmentSlot::MainHand)
                .expect("unequip")
                .is_some()
        );

        let json = serde_json::to_string(&eq).expect("serialize equipment");
        let _back: EquipmentSlotsComponent =
            serde_json::from_str(&json).expect("deserialize equipment");
    }

    #[test]
    fn merchant_buy_sell_and_restock() {
        let mut merchant = MerchantComponent::new("blacksmith", 200);
        merchant.buy_price_multiplier = 1.5;
        merchant.sell_price_multiplier = 0.5;
        merchant.restock_interval = 60.0;
        merchant.add_stock(MerchantStockItem {
            item_id: "potion".to_string(),
            base_price: 20,
            quantity: 3,
            infinite: false,
            initial_quantity: 3,
            restocks: true,
        });

        assert_eq!(merchant.buy_price("potion", 2), Some(60));
        assert_eq!(
            merchant.buy_from_merchant("potion", 2, 50),
            Err(TradeError::InsufficientFunds {
                required: 60,
                available: 50
            })
        );
        assert_eq!(merchant.buy_from_merchant("potion", 2, 100), Ok(60));
        assert_eq!(merchant.gold, 260);
        assert_eq!(merchant.stock["potion"].quantity, 1);

        assert_eq!(merchant.sell_to_merchant("potion", 20, 1), Ok(10));
        assert_eq!(merchant.stock["potion"].quantity, 2);
        assert_eq!(merchant.gold, 250);

        assert!(!merchant.tick(30.0));
        assert!(merchant.tick(35.0));
        assert_eq!(merchant.stock["potion"].quantity, 3);

        let json = serde_json::to_string(&merchant).expect("serialize merchant");
        let back: MerchantComponent = serde_json::from_str(&json).expect("deserialize merchant");
        assert_eq!(back.merchant_id, "blacksmith");
    }

    #[test]
    fn craft_station_queue_and_tick_completion() {
        let mut station = CraftStationComponent::new("forge_01", "anvil", 1);
        station.speed_multiplier = 2.0;
        station.add_recipe(CraftRecipe {
            recipe_id: "iron_bar".to_string(),
            output_item_id: "iron_bar".to_string(),
            output_quantity: 2,
            craft_time: 4.0,
            required_tier: 1,
            ingredients: vec![Ingredient {
                item_id: "iron_ore".to_string(),
                quantity: 3,
            }],
        });
        station.add_recipe(CraftRecipe {
            recipe_id: "mithril_bar".to_string(),
            output_item_id: "mithril_bar".to_string(),
            output_quantity: 1,
            craft_time: 8.0,
            required_tier: 3,
            ingredients: vec![],
        });

        assert_eq!(station.craftable_recipes().len(), 1);
        assert_eq!(
            station.start_craft("mithril_bar"),
            Err(CraftError::TierTooLow {
                required: 3,
                actual: 1
            })
        );
        assert!(station.start_craft("iron_bar").is_ok());
        assert!(station.start_craft("iron_bar").is_ok());
        assert!(station.is_busy());

        // With speed 2.0, dt=1.0 consumes 2.0s of 4.0s -> 50% progress.
        assert!(station.tick(1.0).is_empty());
        assert!((station.active_progress() - 0.5).abs() < 1e-4);

        // dt=3.0 consumes 6.0s -> finishes first job (2.0s left) and completes second (4.0s).
        let done = station.tick(3.0);
        assert_eq!(done.len(), 2);
        assert_eq!(done[0], ("iron_bar".to_string(), 2));
        assert!(!station.is_busy());

        let json = serde_json::to_string(&station).expect("serialize craft station");
        let back: CraftStationComponent =
            serde_json::from_str(&json).expect("deserialize craft station");
        assert_eq!(back.station_type, "anvil");
    }

    #[test]
    fn loot_table_deterministic_and_guaranteed() {
        let mut table = LootTableComponent::new("goblin_chest", 3, 42);
        table.add_entry(LootEntry {
            item_id: "gold_coin".to_string(),
            weight: 0.0,
            min_qty: 5,
            max_qty: 10,
            rarity: LootRarity::Common,
            guaranteed: true,
        });
        table.add_entry(LootEntry {
            item_id: "rusty_dagger".to_string(),
            weight: 70.0,
            min_qty: 1,
            max_qty: 1,
            rarity: LootRarity::Common,
            guaranteed: false,
        });
        table.add_entry(LootEntry {
            item_id: "ruby_gem".to_string(),
            weight: 30.0,
            min_qty: 1,
            max_qty: 2,
            rarity: LootRarity::Rare,
            guaranteed: false,
        });

        let roll_a = table.roll_with_seed(1337);
        let roll_b = table.roll_with_seed(1337);
        assert_eq!(roll_a, roll_b);
        assert_eq!(roll_a.len(), 4); // 1 guaranteed + 3 rolls
        assert_eq!(roll_a[0].item_id, "gold_coin");
        assert!((5..=10).contains(&roll_a[0].quantity));
        assert_eq!(table.guaranteed_entries().len(), 1);

        table.luck_bonus = 1.0;
        assert!((table.total_weight() - 130.0).abs() < 1e-3);

        let json = serde_json::to_string(&table).expect("serialize loot table");
        let back: LootTableComponent = serde_json::from_str(&json).expect("deserialize loot table");
        assert_eq!(back.table_id, "goblin_chest");
    }
}
