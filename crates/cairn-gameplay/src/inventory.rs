//! Stackable slot-based inventory and item registry.
//!
//! Provides an [`ItemRegistry`] describing item definitions (stack limits,
//! weight, value, rarity, tags, and custom metadata) and a slot-based
//! [`Inventory`] supporting add, remove, split, merge, move, swap, compact,
//! resize, cross-inventory transfer, weight limits, and full `serde`
//! serialization.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

/// Unique identifier for an item definition in an [`ItemRegistry`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub String);

impl ItemId {
    /// Creates a new [`ItemId`].
    #[must_use]
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the underlying string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for ItemId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for ItemId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl AsRef<str> for ItemId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Rarity tier for an item definition.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemRarity {
    #[default]
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
}

/// Static definition of an item type stored in an [`ItemRegistry`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemDef {
    pub id: ItemId,
    pub name: String,
    pub description: String,
    /// Maximum number of units per inventory slot (must be `>= 1`).
    pub max_stack: u32,
    /// Weight per single unit (must be finite and `>= 0.0`).
    pub weight: f32,
    /// Base currency value per single unit.
    pub value: u64,
    pub rarity: ItemRarity,
    /// Categorization tags (e.g. `"consumable"`, `"weapon"`, `"quest"`).
    pub tags: BTreeSet<String>,
    /// Arbitrary definition-level key/value metadata.
    pub metadata: BTreeMap<String, String>,
}

impl ItemDef {
    /// Creates a new [`ItemDef`] with default description, zero weight/value,
    /// [`ItemRarity::Common`], and empty tags/metadata.
    #[must_use]
    pub fn new(id: impl Into<ItemId>, name: impl Into<String>, max_stack: u32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            max_stack,
            weight: 0.0,
            value: 0,
            rarity: ItemRarity::Common,
            tags: BTreeSet::new(),
            metadata: BTreeMap::new(),
        }
    }

    fn stack_limit(&self) -> Result<u32, InventoryError> {
        if self.max_stack == 0 {
            return Err(InventoryError::InvalidMaxStack {
                item_id: self.id.clone(),
                max_stack: 0,
            });
        }
        Ok(self.max_stack)
    }

    /// Sets the item description.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Sets the weight per unit.
    #[must_use]
    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = weight;
        self
    }

    /// Sets the base value per unit.
    #[must_use]
    pub fn with_value(mut self, value: u64) -> Self {
        self.value = value;
        self
    }

    /// Sets the rarity tier.
    #[must_use]
    pub fn with_rarity(mut self, rarity: ItemRarity) -> Self {
        self.rarity = rarity;
        self
    }

    /// Inserts a tag onto this item definition.
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.insert(tag.into());
        self
    }

    /// Inserts a definition-level metadata entry.
    #[must_use]
    pub fn with_metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Returns `true` if this item definition has the given tag.
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.contains(tag)
    }
}

/// Errors produced by [`ItemRegistry`] and [`Inventory`] operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InventoryError {
    /// Attempted to register an item with an empty or whitespace-only ID.
    InvalidItemId,
    /// Attempted to register an item with `max_stack == 0`.
    InvalidMaxStack { item_id: ItemId, max_stack: u32 },
    /// Attempted to register an item with a negative or non-finite weight.
    InvalidWeight { item_id: ItemId },
    /// Referenced an [`ItemId`] that is not registered in the [`ItemRegistry`].
    UnknownItem(ItemId),
    /// Slot index was `>= capacity`.
    SlotOutOfBounds { index: usize, capacity: usize },
    /// Expected an occupied slot, but it was empty.
    EmptySlot(usize),
    /// Operation required a quantity greater than zero.
    ZeroQuantity,
    /// Not enough units of an item were available.
    InsufficientQuantity {
        item_id: ItemId,
        requested: u32,
        available: u32,
    },
    /// Slot or weight limits prevent all requested units from fitting.
    InsufficientCapacity {
        item_id: ItemId,
        requested: u32,
        available: u32,
    },
    /// Attempted to merge two stacks with different item IDs or instance metadata.
    IncompatibleStacks { from: usize, to: usize },
    /// Expected an empty target slot, but it was occupied.
    SlotOccupied(usize),
    /// Adding/setting a stack would exceed the inventory's maximum weight limit.
    WeightLimitExceeded {
        max_weight: String,
        current_weight: String,
        added_weight: String,
    },
}

impl fmt::Display for InventoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidItemId => write!(f, "item ID must not be empty"),
            Self::InvalidMaxStack { item_id, max_stack } => {
                write!(f, "item '{item_id}' has invalid max_stack {max_stack}")
            }
            Self::InvalidWeight { item_id } => {
                write!(f, "item '{item_id}' has negative or non-finite weight")
            }
            Self::UnknownItem(id) => write!(f, "unknown item '{id}'"),
            Self::SlotOutOfBounds { index, capacity } => {
                write!(
                    f,
                    "slot index {index} out of bounds for capacity {capacity}"
                )
            }
            Self::EmptySlot(index) => write!(f, "slot {index} is empty"),
            Self::ZeroQuantity => write!(f, "quantity must be greater than zero"),
            Self::InsufficientQuantity {
                item_id,
                requested,
                available,
            } => write!(
                f,
                "insufficient quantity of '{item_id}': requested {requested}, available {available}"
            ),
            Self::InsufficientCapacity {
                item_id,
                requested,
                available,
            } => write!(
                f,
                "insufficient capacity for '{item_id}': requested {requested}, room for {available}"
            ),
            Self::IncompatibleStacks { from, to } => {
                write!(f, "stacks in slots {from} and {to} are incompatible")
            }
            Self::SlotOccupied(index) => write!(f, "slot {index} is already occupied"),
            Self::WeightLimitExceeded {
                max_weight,
                current_weight,
                added_weight,
            } => write!(
                f,
                "weight limit exceeded: current {current_weight} + added {added_weight} > max {max_weight}"
            ),
        }
    }
}

impl std::error::Error for InventoryError {}

/// Registry holding [`ItemDef`] entries keyed by [`ItemId`].
///
/// Uses a [`BTreeMap`] for deterministic iteration and serialization order.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemRegistry {
    items: BTreeMap<ItemId, ItemDef>,
}

impl ItemRegistry {
    /// Creates an empty [`ItemRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces an item definition after validating it.
    ///
    /// Returns the previous definition if the same [`ItemId`] was already registered.
    pub fn register(&mut self, def: ItemDef) -> Result<Option<ItemDef>, InventoryError> {
        if def.id.as_str().trim().is_empty() {
            return Err(InventoryError::InvalidItemId);
        }
        def.stack_limit()?;
        if !def.weight.is_finite() || def.weight < 0.0 {
            return Err(InventoryError::InvalidWeight { item_id: def.id });
        }
        Ok(self.items.insert(def.id.clone(), def))
    }

    /// Removes and returns the definition for `id`, if present.
    pub fn unregister(&mut self, id: &ItemId) -> Option<ItemDef> {
        self.items.remove(id)
    }

    /// Looks up an item definition by ID.
    #[must_use]
    pub fn get(&self, id: &ItemId) -> Option<&ItemDef> {
        self.items.get(id)
    }

    /// Returns `true` if `id` is registered.
    #[must_use]
    pub fn contains(&self, id: &ItemId) -> bool {
        self.items.contains_key(id)
    }

    /// Returns the number of registered item definitions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` if no items are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Iterates over all registered `(ItemId, ItemDef)` pairs in sorted ID order.
    pub fn iter(&self) -> impl Iterator<Item = (&ItemId, &ItemDef)> {
        self.items.iter()
    }

    /// Returns all registered item definitions that carry the specified `tag`.
    #[must_use]
    pub fn find_by_tag(&self, tag: &str) -> Vec<&ItemDef> {
        self.items.values().filter(|def| def.has_tag(tag)).collect()
    }

    /// Returns the validated stack limit for a registered item.
    pub fn max_stack_of(&self, id: &ItemId) -> Result<u32, InventoryError> {
        self.get(id)
            .ok_or_else(|| InventoryError::UnknownItem(id.clone()))?
            .stack_limit()
    }

    /// Serializes the registry to a JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserializes a registry from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// A stack of identical items occupying a single inventory slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemStack {
    pub item_id: ItemId,
    pub quantity: u32,
    /// Instance-level metadata (e.g. durability, enchantments, custom name).
    ///
    /// Two stacks only merge when both `item_id` and `metadata` are equal.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl ItemStack {
    /// Creates a new [`ItemStack`] with empty instance metadata.
    #[must_use]
    pub fn new(item_id: impl Into<ItemId>, quantity: u32) -> Self {
        Self {
            item_id: item_id.into(),
            quantity,
            metadata: BTreeMap::new(),
        }
    }

    /// Inserts an instance-level metadata entry onto this stack.
    #[must_use]
    pub fn with_metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Returns `true` if `self` and `other` share the same item ID and instance metadata.
    #[must_use]
    pub fn can_merge_with(&self, other: &Self) -> bool {
        self.item_id == other.item_id && self.metadata == other.metadata
    }

    /// Returns `true` if `quantity == 0`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.quantity == 0
    }
}

/// Outcome of an [`Inventory::add`] or [`Inventory::add_stack`] operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddResult {
    /// Number of units successfully inserted into the inventory.
    pub added: u32,
    /// Number of units that could not fit (due to slot capacity or weight limit).
    pub remainder: u32,
    /// Slot indices that were created or topped up during the operation.
    pub modified_slots: Vec<usize>,
}

/// Stackable, slot-based inventory with optional weight limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Inventory {
    slots: Vec<Option<ItemStack>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_weight: Option<f32>,
}

impl Inventory {
    /// Creates an empty [`Inventory`] with `capacity` slots and no weight limit.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: vec![None; capacity],
            max_weight: None,
        }
    }

    /// Creates an empty [`Inventory`] with `capacity` slots and an optional weight limit.
    #[must_use]
    pub fn with_max_weight(capacity: usize, max_weight: f32) -> Self {
        Self {
            slots: vec![None; capacity],
            max_weight: Some(max_weight.max(0.0)),
        }
    }

    /// Returns the total number of slots in this inventory.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Returns the number of non-empty slots.
    #[must_use]
    pub fn occupied_slots(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Returns the number of empty slots.
    #[must_use]
    pub fn free_slots(&self) -> usize {
        self.slots.iter().filter(|s| s.is_none()).count()
    }

    /// Returns `true` if every slot is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Returns `true` if every slot is occupied.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.slots.iter().all(Option::is_some)
    }

    /// Returns the configured maximum carry weight, if any.
    #[must_use]
    pub fn max_weight(&self) -> Option<f32> {
        self.max_weight
    }

    /// Sets or clears the maximum carry weight.
    pub fn set_max_weight(&mut self, max_weight: Option<f32>) {
        self.max_weight = max_weight.map(|w| w.max(0.0));
    }

    /// Returns a reference to the stack in `index`, if occupied.
    pub fn slot(&self, index: usize) -> Result<Option<&ItemStack>, InventoryError> {
        self.validate_slot(index)?;
        Ok(self.slots[index].as_ref())
    }

    /// Returns a slice of all slots.
    #[must_use]
    pub fn slots(&self) -> &[Option<ItemStack>] {
        &self.slots
    }

    /// Returns the total quantity of `item_id` across all slots (saturating on overflow).
    #[must_use]
    pub fn count(&self, item_id: &ItemId) -> u32 {
        self.slots
            .iter()
            .filter_map(Option::as_ref)
            .filter(|stack| &stack.item_id == item_id)
            .fold(0u32, |acc, stack| acc.saturating_add(stack.quantity))
    }

    /// Returns `true` if the inventory holds at least `quantity` units of `item_id`.
    #[must_use]
    pub fn contains(&self, item_id: &ItemId, quantity: u32) -> bool {
        self.count(item_id) >= quantity
    }

    /// Returns the indices of all slots holding `item_id`.
    #[must_use]
    pub fn find_slots(&self, item_id: &ItemId) -> Vec<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| slot.as_ref().filter(|s| &s.item_id == item_id).map(|_| idx))
            .collect()
    }

    /// Computes the total weight of all stored stacks using `registry`.
    pub fn total_weight(&self, registry: &ItemRegistry) -> Result<f32, InventoryError> {
        Ok(self.total_weight_f64(registry)? as f32)
    }

    fn total_weight_f64(&self, registry: &ItemRegistry) -> Result<f64, InventoryError> {
        let mut total = 0.0;
        for stack in self.slots.iter().flatten() {
            let def = registry
                .get(&stack.item_id)
                .ok_or_else(|| InventoryError::UnknownItem(stack.item_id.clone()))?;
            total += f64::from(def.weight) * f64::from(stack.quantity);
        }
        Ok(total)
    }

    /// Computes the total base value of all stored stacks using `registry`.
    pub fn total_value(&self, registry: &ItemRegistry) -> Result<u64, InventoryError> {
        let mut total = 0u64;
        for stack in self.slots.iter().flatten() {
            let def = registry
                .get(&stack.item_id)
                .ok_or_else(|| InventoryError::UnknownItem(stack.item_id.clone()))?;
            total = total.saturating_add(def.value.saturating_mul(u64::from(stack.quantity)));
        }
        Ok(total)
    }

    /// Adds `quantity` units of `item_id` (with no instance metadata).
    ///
    /// Tops up existing compatible stacks before filling empty slots. Respects
    /// both `max_stack` and the optional `max_weight`. Any units that cannot fit
    /// are returned in [`AddResult::remainder`].
    pub fn add(
        &mut self,
        registry: &ItemRegistry,
        item_id: &ItemId,
        quantity: u32,
    ) -> Result<AddResult, InventoryError> {
        self.add_stack(registry, ItemStack::new(item_id.clone(), quantity))
    }

    /// Adds an [`ItemStack`], preserving its instance metadata.
    ///
    /// Tops up existing compatible stacks before filling empty slots. Respects
    /// both `max_stack` and the optional `max_weight`. Any units that cannot fit
    /// are returned in [`AddResult::remainder`].
    pub fn add_stack(
        &mut self,
        registry: &ItemRegistry,
        stack: ItemStack,
    ) -> Result<AddResult, InventoryError> {
        self.insert_stack(registry, stack, false)
    }

    /// Adds the entire stack, preserving its metadata. Errors leave every slot unchanged.
    pub fn add_stack_exact(
        &mut self,
        registry: &ItemRegistry,
        stack: ItemStack,
    ) -> Result<AddResult, InventoryError> {
        self.insert_stack(registry, stack, true)
    }

    fn insert_stack(
        &mut self,
        registry: &ItemRegistry,
        stack: ItemStack,
        require_all: bool,
    ) -> Result<AddResult, InventoryError> {
        if stack.quantity == 0 {
            return Err(InventoryError::ZeroQuantity);
        }
        let def = registry
            .get(&stack.item_id)
            .ok_or_else(|| InventoryError::UnknownItem(stack.item_id.clone()))?;

        let max_stack = def.stack_limit()?;
        let allowed_by_weight = match self.max_weight {
            Some(max_w) if def.weight > 0.0 => {
                let current_w = self.total_weight_f64(registry)?;
                let remaining_w = (f64::from(max_w) - current_w).max(0.0);
                // Small epsilon compensates for binary float representation (e.g. 0.3 / 0.1).
                let fit = ((remaining_w / f64::from(def.weight)) + 1e-5).floor() as u32;
                fit.min(stack.quantity)
            }
            _ => stack.quantity,
        };

        if require_all {
            let slot_space = self.slots.iter().map(|slot| match slot {
                None => max_stack,
                Some(existing) if existing.can_merge_with(&stack) => {
                    max_stack.saturating_sub(existing.quantity)
                }
                Some(_) => 0,
            });
            let available = allowed_by_weight.min(slot_space.fold(0, u32::saturating_add));
            if available < stack.quantity {
                return Err(InventoryError::InsufficientCapacity {
                    item_id: stack.item_id,
                    requested: stack.quantity,
                    available,
                });
            }
        }

        let mut remaining_to_place = allowed_by_weight;
        let mut modified_slots = Vec::new();

        // Pass 1: top up existing compatible partial stacks.
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if remaining_to_place == 0 {
                break;
            }
            if let Some(existing) = slot.as_mut()
                && existing.can_merge_with(&stack)
                && existing.quantity < max_stack
            {
                let space = max_stack - existing.quantity;
                let moved = space.min(remaining_to_place);
                existing.quantity += moved;
                remaining_to_place -= moved;
                modified_slots.push(idx);
            }
        }

        // Pass 2: occupy empty slots.
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if remaining_to_place == 0 {
                break;
            }
            if slot.is_none() {
                let moved = max_stack.min(remaining_to_place);
                *slot = Some(ItemStack {
                    item_id: stack.item_id.clone(),
                    quantity: moved,
                    metadata: stack.metadata.clone(),
                });
                remaining_to_place -= moved;
                modified_slots.push(idx);
            }
        }

        let added = allowed_by_weight - remaining_to_place;
        let remainder = stack.quantity - added;
        Ok(AddResult {
            added,
            remainder,
            modified_slots,
        })
    }

    /// Replaces the contents of `index`, validating item existence, stack size,
    /// and the optional weight limit.
    ///
    /// Returns the previous stack stored in `index`, if any.
    pub fn set_slot(
        &mut self,
        registry: &ItemRegistry,
        index: usize,
        stack: Option<ItemStack>,
    ) -> Result<Option<ItemStack>, InventoryError> {
        self.validate_slot(index)?;
        if let Some(ref incoming) = stack {
            if incoming.quantity == 0 {
                return Err(InventoryError::ZeroQuantity);
            }
            let def = registry
                .get(&incoming.item_id)
                .ok_or_else(|| InventoryError::UnknownItem(incoming.item_id.clone()))?;
            if incoming.quantity > def.stack_limit()? {
                return Err(InventoryError::InvalidMaxStack {
                    item_id: incoming.item_id.clone(),
                    max_stack: incoming.quantity,
                });
            }
            if let Some(max_w) = self.max_weight {
                let mut current_w = self.total_weight_f64(registry)?;
                if let Some(existing) = &self.slots[index] {
                    let existing_def = registry
                        .get(&existing.item_id)
                        .ok_or_else(|| InventoryError::UnknownItem(existing.item_id.clone()))?;
                    current_w -= f64::from(existing_def.weight) * f64::from(existing.quantity);
                }
                let added_w = f64::from(def.weight) * f64::from(incoming.quantity);
                if current_w + added_w > f64::from(max_w) + 1e-5 {
                    return Err(InventoryError::WeightLimitExceeded {
                        max_weight: format!("{max_w:.3}"),
                        current_weight: format!("{current_w:.3}"),
                        added_weight: format!("{added_w:.3}"),
                    });
                }
            }
        }
        Ok(std::mem::replace(&mut self.slots[index], stack))
    }

    /// Removes up to `quantity` units of `item_id` across slots (starting from the
    /// last matching slot to avoid fragmenting earlier slots).
    ///
    /// Returns the actual number of units removed.
    pub fn remove(&mut self, item_id: &ItemId, quantity: u32) -> Result<u32, InventoryError> {
        if quantity == 0 {
            return Err(InventoryError::ZeroQuantity);
        }
        let mut remaining = quantity;
        for slot in self.slots.iter_mut().rev() {
            if remaining == 0 {
                break;
            }
            let empty_after = if let Some(stack) = slot.as_mut()
                && &stack.item_id == item_id
            {
                let taken = stack.quantity.min(remaining);
                stack.quantity -= taken;
                remaining -= taken;
                stack.quantity == 0
            } else {
                false
            };
            if empty_after {
                *slot = None;
            }
        }
        Ok(quantity - remaining)
    }

    /// Atomically removes exactly `quantity` units of `item_id`.
    ///
    /// If fewer than `quantity` units are available, returns
    /// [`InventoryError::InsufficientQuantity`] without modifying the inventory.
    pub fn remove_exact(&mut self, item_id: &ItemId, quantity: u32) -> Result<(), InventoryError> {
        if quantity == 0 {
            return Err(InventoryError::ZeroQuantity);
        }
        let available = self.count(item_id);
        if available < quantity {
            return Err(InventoryError::InsufficientQuantity {
                item_id: item_id.clone(),
                requested: quantity,
                available,
            });
        }
        let removed = self.remove(item_id, quantity)?;
        debug_assert_eq!(removed, quantity);
        Ok(())
    }

    /// Removes up to `quantity` units from `index`, returning the removed [`ItemStack`].
    ///
    /// Clears the slot if all units are removed.
    pub fn remove_from_slot(
        &mut self,
        index: usize,
        quantity: u32,
    ) -> Result<ItemStack, InventoryError> {
        self.validate_slot(index)?;
        if quantity == 0 {
            return Err(InventoryError::ZeroQuantity);
        }
        let (removed, clear) = match self.slots[index].as_mut() {
            Some(stack) => {
                let taken = stack.quantity.min(quantity);
                stack.quantity -= taken;
                let out = ItemStack {
                    item_id: stack.item_id.clone(),
                    quantity: taken,
                    metadata: stack.metadata.clone(),
                };
                (out, stack.quantity == 0)
            }
            None => return Err(InventoryError::EmptySlot(index)),
        };
        if clear {
            self.slots[index] = None;
        }
        Ok(removed)
    }

    /// Clears and returns the stack in `index`, if occupied.
    pub fn clear_slot(&mut self, index: usize) -> Result<Option<ItemStack>, InventoryError> {
        self.validate_slot(index)?;
        Ok(self.slots[index].take())
    }

    /// Removes all items from every slot without changing capacity.
    pub fn clear(&mut self) {
        self.slots.fill(None);
    }

    /// Splits `amount` units from slot `from` into an empty slot `to`.
    ///
    /// If `amount` equals the full stack size in `from`, the entire stack is
    /// moved to `to` and `from` becomes empty.
    pub fn split_slot(
        &mut self,
        from: usize,
        to: usize,
        amount: u32,
    ) -> Result<(), InventoryError> {
        self.validate_slot(from)?;
        self.validate_slot(to)?;
        if amount == 0 {
            return Err(InventoryError::ZeroQuantity);
        }
        if self.slots[from].is_none() {
            return Err(InventoryError::EmptySlot(from));
        }
        if from == to {
            return Err(InventoryError::SlotOccupied(to));
        }
        if self.slots[to].is_some() {
            return Err(InventoryError::SlotOccupied(to));
        }

        let (item_id, available, metadata) = match self.slots[from].as_ref() {
            Some(stack) => (
                stack.item_id.clone(),
                stack.quantity,
                stack.metadata.clone(),
            ),
            None => return Err(InventoryError::EmptySlot(from)),
        };
        if amount > available {
            return Err(InventoryError::InsufficientQuantity {
                item_id,
                requested: amount,
                available,
            });
        }

        if amount == available {
            self.slots[to] = self.slots[from].take();
        } else {
            if let Some(src) = self.slots[from].as_mut() {
                src.quantity -= amount;
            }
            self.slots[to] = Some(ItemStack {
                item_id,
                quantity: amount,
                metadata,
            });
        }
        Ok(())
    }

    /// Merges as many units as possible from slot `from` into slot `to`, up to
    /// the item's `max_stack`.
    ///
    /// Returns the number of units moved. Clears `from` if emptied.
    pub fn merge_slots(
        &mut self,
        registry: &ItemRegistry,
        from: usize,
        to: usize,
    ) -> Result<u32, InventoryError> {
        self.validate_slot(from)?;
        self.validate_slot(to)?;
        if from == to {
            return Err(InventoryError::IncompatibleStacks { from, to });
        }

        let (src_id, src_qty, dst_qty, compatible) = match (&self.slots[from], &self.slots[to]) {
            (Some(src), Some(dst)) => (
                src.item_id.clone(),
                src.quantity,
                dst.quantity,
                src.can_merge_with(dst),
            ),
            (None, _) => return Err(InventoryError::EmptySlot(from)),
            (Some(_), None) => return Err(InventoryError::EmptySlot(to)),
        };
        if !compatible {
            return Err(InventoryError::IncompatibleStacks { from, to });
        }

        let max_stack = registry.max_stack_of(&src_id)?;
        let space = max_stack.saturating_sub(dst_qty);
        let moved = space.min(src_qty);
        if moved == 0 {
            return Ok(0);
        }

        if let Some(dst) = self.slots[to].as_mut() {
            dst.quantity += moved;
        }
        if moved == src_qty {
            self.slots[from] = None;
        } else if let Some(src) = self.slots[from].as_mut() {
            src.quantity -= moved;
        }
        Ok(moved)
    }

    /// Moves a stack from `from` to `to`:
    /// - If `from == to`, validates bounds and does nothing.
    /// - If `to` is empty, transfers the stack directly.
    /// - If `to` holds a compatible stack, merges as much as fits (leaving any
    ///   overflow in `from`).
    /// - If `to` holds an incompatible stack, swaps the two slots.
    pub fn move_slot(
        &mut self,
        registry: &ItemRegistry,
        from: usize,
        to: usize,
    ) -> Result<(), InventoryError> {
        self.validate_slot(from)?;
        self.validate_slot(to)?;
        if from == to {
            return Ok(());
        }
        match (&self.slots[from], &self.slots[to]) {
            (None, _) => Err(InventoryError::EmptySlot(from)),
            (Some(_), None) => {
                self.slots.swap(from, to);
                Ok(())
            }
            (Some(src), Some(dst)) if src.can_merge_with(dst) => {
                let _ = self.merge_slots(registry, from, to)?;
                Ok(())
            }
            (Some(_), Some(_)) => {
                self.slots.swap(from, to);
                Ok(())
            }
        }
    }

    /// Swaps the contents of slots `from` and `to` (either may be empty).
    pub fn swap_slots(&mut self, from: usize, to: usize) -> Result<(), InventoryError> {
        self.validate_slot(from)?;
        self.validate_slot(to)?;
        self.slots.swap(from, to);
        Ok(())
    }

    /// Merges all compatible partial stacks and packs occupied slots toward
    /// index `0`, preserving relative order. If updated stack limits require more
    /// slots than this inventory has, returns an error and retains the original stacks.
    pub fn compact(&mut self, registry: &ItemRegistry) -> Result<(), InventoryError> {
        let mut compacted: Vec<ItemStack> = Vec::with_capacity(self.slots.len());

        for stack in self.slots.iter().flatten() {
            let max_stack = registry.max_stack_of(&stack.item_id)?;
            let mut remaining = stack.quantity;

            for existing in &mut compacted {
                if remaining == 0 {
                    break;
                }
                if existing.can_merge_with(stack) && existing.quantity < max_stack {
                    let space = max_stack - existing.quantity;
                    let moved = space.min(remaining);
                    existing.quantity += moved;
                    remaining -= moved;
                }
            }

            while remaining > 0 {
                if compacted.len() == self.capacity() {
                    return Err(InventoryError::InsufficientCapacity {
                        item_id: stack.item_id.clone(),
                        requested: stack.quantity,
                        available: stack.quantity - remaining,
                    });
                }
                let chunk = max_stack.min(remaining);
                compacted.push(ItemStack {
                    item_id: stack.item_id.clone(),
                    quantity: chunk,
                    metadata: stack.metadata.clone(),
                });
                remaining -= chunk;
            }
        }

        let capacity = self.slots.len();
        self.slots.clear();
        self.slots.extend(compacted.into_iter().map(Some));
        self.slots.resize(capacity, None);
        Ok(())
    }

    /// Resizes the inventory to `new_capacity`.
    ///
    /// If shrinking, any occupied stacks past `new_capacity` are returned.
    pub fn resize(&mut self, new_capacity: usize) -> Vec<ItemStack> {
        if new_capacity < self.slots.len() {
            self.slots.drain(new_capacity..).flatten().collect()
        } else {
            self.slots.resize(new_capacity, None);
            Vec::new()
        }
    }

    /// Transfers up to `quantity` units from `self[from_slot]` into `other`.
    ///
    /// Offers at most the source quantity. The remainder counts offered units
    /// that could not fit and stay in the source slot.
    pub fn transfer_slot_to(
        &mut self,
        registry: &ItemRegistry,
        other: &mut Inventory,
        from_slot: usize,
        quantity: u32,
    ) -> Result<AddResult, InventoryError> {
        self.transfer_units(registry, other, from_slot, quantity, false)
    }

    /// Transfers exactly `quantity` units. Source shortages and destination capacity
    /// errors leave both inventories unchanged, including their slot order and metadata.
    pub fn transfer_slot_to_exact(
        &mut self,
        registry: &ItemRegistry,
        other: &mut Inventory,
        from_slot: usize,
        quantity: u32,
    ) -> Result<AddResult, InventoryError> {
        self.transfer_units(registry, other, from_slot, quantity, true)
    }

    fn transfer_units(
        &mut self,
        registry: &ItemRegistry,
        other: &mut Inventory,
        from_slot: usize,
        quantity: u32,
        require_all: bool,
    ) -> Result<AddResult, InventoryError> {
        self.validate_slot(from_slot)?;
        if quantity == 0 {
            return Err(InventoryError::ZeroQuantity);
        }
        let slot = &mut self.slots[from_slot];
        let source = slot.as_mut().ok_or(InventoryError::EmptySlot(from_slot))?;
        if require_all && quantity > source.quantity {
            return Err(InventoryError::InsufficientQuantity {
                item_id: source.item_id.clone(),
                requested: quantity,
                available: source.quantity,
            });
        }
        let offered = ItemStack {
            quantity: quantity.min(source.quantity),
            ..source.clone()
        };
        let result = other.insert_stack(registry, offered, require_all)?;
        source.quantity -= result.added;
        if source.quantity == 0 {
            *slot = None;
        }
        Ok(result)
    }

    /// Serializes the inventory to a JSON string.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Deserializes an inventory from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    fn validate_slot(&self, index: usize) -> Result<(), InventoryError> {
        if index >= self.slots.len() {
            Err(InventoryError::SlotOutOfBounds {
                index,
                capacity: self.slots.len(),
            })
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_registry() -> ItemRegistry {
        let mut reg = ItemRegistry::new();
        reg.register(
            ItemDef::new("potion", "Health Potion", 5)
                .with_description("Restores 50 HP.")
                .with_weight(0.5)
                .with_value(25)
                .with_rarity(ItemRarity::Common)
                .with_tag("consumable")
                .with_tag("healing"),
        )
        .unwrap();
        reg.register(
            ItemDef::new("arrow", "Iron Arrow", 20)
                .with_weight(0.1)
                .with_value(2)
                .with_tag("ammo"),
        )
        .unwrap();
        reg.register(
            ItemDef::new("sword", "Iron Sword", 1)
                .with_weight(3.5)
                .with_value(120)
                .with_rarity(ItemRarity::Uncommon)
                .with_tag("weapon")
                .with_metadata("damage", "14"),
        )
        .unwrap();
        reg.register(
            ItemDef::new("coin", "Gold Coin", 999)
                .with_weight(0.0)
                .with_value(1)
                .with_tag("currency"),
        )
        .unwrap();
        reg
    }

    #[test]
    fn registry_validation_and_queries() {
        let mut reg = sample_registry();
        assert_eq!(reg.len(), 4);
        assert!(!reg.is_empty());
        assert!(reg.contains(&ItemId::from("potion")));
        assert_eq!(reg.max_stack_of(&ItemId::from("arrow")).unwrap(), 20);
        assert_eq!(reg.find_by_tag("consumable").len(), 1);
        assert_eq!(
            reg.max_stack_of(&ItemId::from("missing")),
            Err(InventoryError::UnknownItem(ItemId::from("missing")))
        );

        assert_eq!(
            reg.register(ItemDef::new("   ", "Empty", 1)),
            Err(InventoryError::InvalidItemId)
        );
        assert_eq!(
            reg.register(ItemDef::new("bad", "Bad", 0)),
            Err(InventoryError::InvalidMaxStack {
                item_id: ItemId::from("bad"),
                max_stack: 0
            })
        );
        assert_eq!(
            reg.register(ItemDef::new("heavy", "Bad Weight", 1).with_weight(-1.0)),
            Err(InventoryError::InvalidWeight {
                item_id: ItemId::from("heavy")
            })
        );
        assert_eq!(
            reg.register(ItemDef::new("nan", "NaN Weight", 1).with_weight(f32::NAN)),
            Err(InventoryError::InvalidWeight {
                item_id: ItemId::from("nan")
            })
        );

        let removed = reg.unregister(&ItemId::from("coin"));
        assert!(removed.is_some());
        assert!(!reg.contains(&ItemId::from("coin")));
    }

    #[test]
    fn add_splits_across_stacks_and_returns_remainder() {
        let reg = sample_registry();
        let mut inv = Inventory::new(3);

        let res = inv.add(&reg, &ItemId::from("potion"), 12).unwrap();
        assert_eq!(res.added, 12);
        assert_eq!(res.remainder, 0);
        assert_eq!(res.modified_slots, vec![0, 1, 2]);
        assert!(inv.is_full());
        assert_eq!(inv.slot(0).unwrap().unwrap().quantity, 5);
        assert_eq!(inv.slot(1).unwrap().unwrap().quantity, 5);
        assert_eq!(inv.slot(2).unwrap().unwrap().quantity, 2);

        // Top up slot 2 by 3; remaining 4 cannot fit.
        let res2 = inv.add(&reg, &ItemId::from("potion"), 7).unwrap();
        assert_eq!(res2.added, 3);
        assert_eq!(res2.remainder, 4);
        assert_eq!(res2.modified_slots, vec![2]);
        assert_eq!(inv.count(&ItemId::from("potion")), 15);
    }

    #[test]
    fn add_respects_instance_metadata_and_weight_limit() {
        let reg = sample_registry();
        let mut inv = Inventory::with_max_weight(4, 3.0);

        // Each potion weighs 0.5, so max 6 fit in 3.0 weight (float edge case).
        let res = inv.add(&reg, &ItemId::from("potion"), 10).unwrap();
        assert_eq!(res.added, 6);
        assert_eq!(res.remainder, 4);
        assert!((inv.total_weight(&reg).unwrap() - 3.0).abs() < 1e-5);

        // Zero-weight coins still fit even when weight limit is saturated.
        let coin_res = inv.add(&reg, &ItemId::from("coin"), 50).unwrap();
        assert_eq!(coin_res.added, 50);
        assert_eq!(coin_res.remainder, 0);

        // Distinct metadata stacks do not merge together.
        let mut meta_inv = Inventory::new(4);
        let s1 = ItemStack::new("sword", 1).with_metadata("durability", "100");
        let s2 = ItemStack::new("sword", 1).with_metadata("durability", "40");
        meta_inv.add_stack(&reg, s1).unwrap();
        meta_inv.add_stack(&reg, s2).unwrap();
        assert_eq!(meta_inv.occupied_slots(), 2);
        assert_eq!(meta_inv.find_slots(&ItemId::from("sword")), vec![0, 1]);

        let p1 = ItemStack::new("potion", 2).with_metadata("blessed", "true");
        let p2 = ItemStack::new("potion", 2).with_metadata("blessed", "false");
        meta_inv.add_stack(&reg, p1).unwrap();
        meta_inv.add_stack(&reg, p2).unwrap();
        assert_eq!(meta_inv.occupied_slots(), 4);
    }

    #[test]
    fn remove_and_remove_exact() {
        let reg = sample_registry();
        let mut inv = Inventory::new(4);
        inv.add(&reg, &ItemId::from("potion"), 12).unwrap();

        assert_eq!(
            inv.remove_exact(&ItemId::from("potion"), 13),
            Err(InventoryError::InsufficientQuantity {
                item_id: ItemId::from("potion"),
                requested: 13,
                available: 12,
            })
        );
        // Atomic failure leaves inventory unchanged.
        assert_eq!(inv.count(&ItemId::from("potion")), 12);

        inv.remove_exact(&ItemId::from("potion"), 4).unwrap();
        assert_eq!(inv.count(&ItemId::from("potion")), 8);
        assert_eq!(inv.slot(0).unwrap().unwrap().quantity, 5);
        assert_eq!(inv.slot(1).unwrap().unwrap().quantity, 3);
        assert!(inv.slot(2).unwrap().is_none());

        let removed = inv.remove(&ItemId::from("potion"), 20).unwrap();
        assert_eq!(removed, 8);
        assert!(inv.is_empty());

        assert_eq!(
            inv.remove(&ItemId::from("potion"), 0),
            Err(InventoryError::ZeroQuantity)
        );
    }

    #[test]
    fn split_merge_move_and_swap() {
        let reg = sample_registry();
        let mut inv = Inventory::new(4);
        inv.add(&reg, &ItemId::from("arrow"), 15).unwrap();
        inv.set_slot(&reg, 3, Some(ItemStack::new("sword", 1)))
            .unwrap();

        // Split 6 arrows from slot 0 into empty slot 1.
        inv.split_slot(0, 1, 6).unwrap();
        assert_eq!(inv.slot(0).unwrap().unwrap().quantity, 9);
        assert_eq!(inv.slot(1).unwrap().unwrap().quantity, 6);

        // Cannot split into occupied slot or split more than available.
        assert_eq!(
            inv.split_slot(0, 1, 1),
            Err(InventoryError::SlotOccupied(1))
        );
        assert_eq!(
            inv.split_slot(0, 2, 10),
            Err(InventoryError::InsufficientQuantity {
                item_id: ItemId::from("arrow"),
                requested: 10,
                available: 9,
            })
        );

        // Split full stack moves it into empty slot.
        inv.split_slot(1, 2, 6).unwrap();
        assert!(inv.slot(1).unwrap().is_none());
        assert_eq!(inv.slot(2).unwrap().unwrap().quantity, 6);

        // Merge back from slot 2 into slot 0.
        let moved = inv.merge_slots(&reg, 2, 0).unwrap();
        assert_eq!(moved, 6);
        assert_eq!(inv.slot(0).unwrap().unwrap().quantity, 15);
        assert!(inv.slot(2).unwrap().is_none());

        // Move compatible with overflow (20 max stack).
        inv.set_slot(&reg, 1, Some(ItemStack::new("arrow", 10)))
            .unwrap();
        inv.move_slot(&reg, 1, 0).unwrap();
        assert_eq!(inv.slot(0).unwrap().unwrap().quantity, 20);
        assert_eq!(inv.slot(1).unwrap().unwrap().quantity, 5);

        // Move incompatible swaps slots.
        inv.move_slot(&reg, 0, 3).unwrap();
        assert_eq!(inv.slot(0).unwrap().unwrap().item_id, ItemId::from("sword"));
        assert_eq!(inv.slot(3).unwrap().unwrap().item_id, ItemId::from("arrow"));
        assert_eq!(inv.slot(3).unwrap().unwrap().quantity, 20);

        // Swap directly.
        inv.swap_slots(0, 2).unwrap();
        assert!(inv.slot(0).unwrap().is_none());
        assert_eq!(inv.slot(2).unwrap().unwrap().item_id, ItemId::from("sword"));
    }

    #[test]
    fn compact_resize_and_transfer() {
        let reg = sample_registry();
        let mut bag = Inventory::new(5);
        bag.set_slot(&reg, 0, Some(ItemStack::new("potion", 2)))
            .unwrap();
        bag.set_slot(&reg, 2, Some(ItemStack::new("sword", 1)))
            .unwrap();
        bag.set_slot(&reg, 4, Some(ItemStack::new("potion", 4)))
            .unwrap();

        bag.compact(&reg).unwrap();
        assert_eq!(bag.occupied_slots(), 3);
        assert_eq!(
            bag.slot(0).unwrap().unwrap().item_id,
            ItemId::from("potion")
        );
        assert_eq!(bag.slot(0).unwrap().unwrap().quantity, 5);
        assert_eq!(bag.slot(1).unwrap().unwrap().item_id, ItemId::from("sword"));
        assert_eq!(bag.slot(1).unwrap().unwrap().quantity, 1);
        assert_eq!(
            bag.slot(2).unwrap().unwrap().item_id,
            ItemId::from("potion")
        );
        assert_eq!(bag.slot(2).unwrap().unwrap().quantity, 1);

        // Transfer from bag[0] into a small chest that can only hold 3 potions.
        let mut chest = Inventory::with_max_weight(2, 1.5);
        let tr = bag.transfer_slot_to(&reg, &mut chest, 0, 5).unwrap();
        assert_eq!(tr.added, 3);
        assert_eq!(tr.remainder, 2);
        assert_eq!(chest.count(&ItemId::from("potion")), 3);
        assert_eq!(bag.slot(0).unwrap().unwrap().quantity, 2);

        // Shrinking returns displaced stacks.
        let displaced = bag.resize(2);
        assert_eq!(displaced.len(), 1);
        assert_eq!(displaced[0].item_id, ItemId::from("potion"));
        assert_eq!(bag.capacity(), 2);
    }

    #[test]
    fn exact_transfer_preserves_both_inventories_on_failure() {
        let reg = sample_registry();
        let potion = ItemStack::new("potion", 4).with_metadata("quality", "rare");
        let mut bag = Inventory::new(1);
        bag.add_stack(&reg, potion.clone()).unwrap();
        let mut chest = Inventory::new(3);
        chest.add_stack(&reg, ItemStack::new("potion", 1)).unwrap();
        chest.add_stack(&reg, potion.clone()).unwrap();
        chest.add(&reg, &ItemId::from("sword"), 1).unwrap();
        let before = (bag.clone(), chest.clone());

        for (quantity, expected) in [
            (0, InventoryError::ZeroQuantity),
            (
                5,
                InventoryError::InsufficientQuantity {
                    item_id: potion.item_id.clone(),
                    requested: 5,
                    available: 4,
                },
            ),
            (
                4,
                InventoryError::InsufficientCapacity {
                    item_id: potion.item_id.clone(),
                    requested: 4,
                    available: 1,
                },
            ),
        ] {
            assert_eq!(
                bag.transfer_slot_to_exact(&reg, &mut chest, 0, quantity),
                Err(expected)
            );
            assert_eq!((&bag, &chest), (&before.0, &before.1));
        }

        // An occupied slot still has room for a compatible unit.
        assert!(chest.is_full());
        let result = bag.transfer_slot_to_exact(&reg, &mut chest, 0, 1).unwrap();
        assert_eq!(result.modified_slots, vec![1]);
        assert_eq!(bag.slot(0).unwrap().unwrap().quantity, 3);

        // Best effort offers the three remaining units, even for a larger request.
        let result = bag.transfer_slot_to(&reg, &mut chest, 0, 10).unwrap();
        assert_eq!((result.added, result.remainder), (0, 3));
        chest.clear_slot(2).unwrap();
        let result = bag.transfer_slot_to_exact(&reg, &mut chest, 0, 3).unwrap();
        assert_eq!((result.added, result.remainder), (3, 0));
        assert_eq!(result.modified_slots, vec![2]);
        assert!(bag.is_empty());
        assert_eq!(chest.slot(2).unwrap().unwrap().metadata, potion.metadata);
    }

    #[test]
    fn exact_add_checks_weight_even_at_large_quantities() {
        let mut reg = ItemRegistry::new();
        reg.register(ItemDef::new("ore", "Ore", u32::MAX).with_weight(1.0))
            .unwrap();
        let mut inv = Inventory::with_max_weight(2, 16_777_218.0);
        inv.add_stack_exact(&reg, ItemStack::new("ore", 16_777_217))
            .unwrap();
        let before = inv.clone();
        assert_eq!(
            inv.add_stack_exact(&reg, ItemStack::new("ore", u32::MAX)),
            Err(InventoryError::InsufficientCapacity {
                item_id: ItemId::from("ore"),
                requested: u32::MAX,
                available: 1,
            })
        );
        assert_eq!(inv, before);
        let result = inv.add_stack_exact(&reg, ItemStack::new("ore", 1)).unwrap();
        assert_eq!(result.modified_slots, vec![0]);
        assert_eq!(inv.count(&ItemId::from("ore")), 16_777_218);
        assert!(
            inv.set_slot(&reg, 1, Some(ItemStack::new("ore", 1)))
                .is_err()
        );
    }

    #[test]
    fn compact_keeps_all_units_after_a_stack_limit_change() {
        let mut reg = sample_registry();
        let stack = ItemStack::new("potion", 5).with_metadata("owner", "Ada");
        let mut inv = Inventory::new(1);
        inv.add_stack(&reg, stack.clone()).unwrap();
        reg.register(ItemDef::new("potion", "Potion", 2)).unwrap();
        let before = inv.clone();
        assert_eq!(
            inv.compact(&reg),
            Err(InventoryError::InsufficientCapacity {
                item_id: stack.item_id.clone(),
                requested: 5,
                available: 2,
            })
        );
        assert_eq!(inv, before);
        assert!(inv.resize(3).is_empty());
        inv.compact(&reg).unwrap();
        for (slot, quantity) in inv.slots().iter().zip([2, 2, 1]) {
            let item = slot.as_ref().unwrap();
            assert!(item.can_merge_with(&stack));
            assert_eq!(item.quantity, quantity);
        }
    }

    #[test]
    fn zero_stack_limit_from_saved_registry_fails_before_placement() {
        let reg = sample_registry();
        let mut saved = serde_json::to_value(&reg).unwrap();
        saved["items"]["potion"]["max_stack"] = 0.into();
        let invalid = ItemRegistry::from_json(&saved.to_string()).unwrap();
        let id = ItemId::from("potion");
        let mut inv = Inventory::new(2);
        inv.add(&reg, &id, 1).unwrap();
        let before = inv.clone();
        let error = InventoryError::InvalidMaxStack {
            item_id: id.clone(),
            max_stack: 0,
        };
        assert_eq!(inv.add(&invalid, &id, 1), Err(error.clone()));
        assert_eq!(inv.compact(&invalid), Err(error));
        assert_eq!(inv, before);
    }

    #[test]
    fn total_value_and_serde_roundtrip() {
        let reg = sample_registry();
        let mut inv = Inventory::with_max_weight(4, 25.0);
        inv.add(&reg, &ItemId::from("potion"), 3).unwrap();
        inv.add_stack(
            &reg,
            ItemStack::new("sword", 1).with_metadata("enchant", "flame"),
        )
        .unwrap();

        assert_eq!(inv.total_value(&reg).unwrap(), 3 * 25 + 120);

        let reg_json = reg.to_json().unwrap();
        let reg_back = ItemRegistry::from_json(&reg_json).unwrap();
        assert_eq!(reg, reg_back);

        let inv_json = inv.to_json().unwrap();
        let inv_back = Inventory::from_json(&inv_json).unwrap();
        assert_eq!(inv, inv_back);
    }
}
