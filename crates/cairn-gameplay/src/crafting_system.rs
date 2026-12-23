//! Crafting recipe registry, ingredient checks, station tier validation,
//! batch crafting executor, and unlock state.
//!
//! This module provides a self-contained crafting subsystem that works with any
//! inventory implementing [`ItemStock`], including the built-in [`SimpleStock`]
//! map. Recipe execution and reservation validate unlock state, station requirements, batch
//! limits and ingredient quantities. [`CraftReservations`] holds inputs for
//! pending orders. Stocks apply each completed order as one exchange.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Unique identifier for a [`CraftingRecipe`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecipeId(pub String);

impl RecipeId {
    /// Creates a new [`RecipeId`].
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

impl fmt::Display for RecipeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for RecipeId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for RecipeId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl AsRef<str> for RecipeId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// Identifier for a crafting station type (e.g. `"workbench"`, `"forge"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StationKind(pub String);

impl StationKind {
    /// Creates a new [`StationKind`].
    #[must_use]
    pub fn new(kind: impl Into<String>) -> Self {
        Self(kind.into())
    }

    /// Returns the underlying string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StationKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for StationKind {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for StationKind {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl AsRef<str> for StationKind {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

fn default_true() -> bool {
    true
}

fn default_speed_multiplier() -> f32 {
    1.0
}

/// An input item required by a [`CraftingRecipe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ingredient {
    /// Identifier of the required item.
    pub item_id: String,
    /// Quantity required per batch (or held once if `consumed` is `false`).
    pub quantity: u32,
    /// Whether this ingredient is consumed when crafting.
    /// Non-consumed ingredients act as reusable tools or catalysts.
    #[serde(default = "default_true")]
    pub consumed: bool,
}

impl Ingredient {
    /// Creates a consumed ingredient.
    #[must_use]
    pub fn new(item_id: impl Into<String>, quantity: u32) -> Self {
        Self {
            item_id: item_id.into(),
            quantity,
            consumed: true,
        }
    }

    /// Creates a non-consumed catalyst/tool ingredient.
    #[must_use]
    pub fn catalyst(item_id: impl Into<String>, quantity: u32) -> Self {
        Self {
            item_id: item_id.into(),
            quantity,
            consumed: false,
        }
    }
}

/// An output item produced by a [`CraftingRecipe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftOutput {
    /// Identifier of the produced item.
    pub item_id: String,
    /// Quantity produced per batch.
    pub quantity: u32,
    /// Whether this output is a secondary byproduct.
    #[serde(default)]
    pub is_byproduct: bool,
}

impl CraftOutput {
    /// Creates a primary crafting output.
    #[must_use]
    pub fn new(item_id: impl Into<String>, quantity: u32) -> Self {
        Self {
            item_id: item_id.into(),
            quantity,
            is_byproduct: false,
        }
    }

    /// Creates a byproduct output.
    #[must_use]
    pub fn byproduct(item_id: impl Into<String>, quantity: u32) -> Self {
        Self {
            item_id: item_id.into(),
            quantity,
            is_byproduct: true,
        }
    }
}

/// Station requirement attached to a [`CraftingRecipe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationRequirement {
    /// Required station type.
    pub kind: StationKind,
    /// Minimum required tier (inclusive).
    pub min_tier: u32,
}

impl StationRequirement {
    /// Creates a new [`StationRequirement`].
    #[must_use]
    pub fn new(kind: impl Into<StationKind>, min_tier: u32) -> Self {
        Self {
            kind: kind.into(),
            min_tier,
        }
    }

    /// Returns `true` if `station` matches the required kind and meets `min_tier`.
    #[must_use]
    pub fn matches(&self, station: &StationContext) -> bool {
        station.kind == self.kind && station.tier >= self.min_tier
    }
}

/// Runtime description of the station currently being used for crafting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StationContext {
    /// Station type.
    pub kind: StationKind,
    /// Station upgrade tier.
    pub tier: u32,
    /// Crafting speed multiplier (values `<= 0.0` are clamped safely at evaluation time).
    #[serde(default = "default_speed_multiplier")]
    pub speed_multiplier: f32,
}

impl StationContext {
    /// Creates a new station context with speed multiplier `1.0`.
    #[must_use]
    pub fn new(kind: impl Into<StationKind>, tier: u32) -> Self {
        Self {
            kind: kind.into(),
            tier,
            speed_multiplier: 1.0,
        }
    }

    /// Creates a new station context with an explicit speed multiplier.
    #[must_use]
    pub fn with_speed(kind: impl Into<StationKind>, tier: u32, speed_multiplier: f32) -> Self {
        Self {
            kind: kind.into(),
            tier,
            speed_multiplier,
        }
    }

    /// Creates a tier-0 hand-crafting context.
    #[must_use]
    pub fn hand() -> Self {
        Self::new("hand", 0)
    }

    /// Computes effective craft time for a base duration in seconds.
    #[must_use]
    pub fn effective_time(&self, base_secs: f32) -> f32 {
        let speed = self.speed_multiplier.max(f32::EPSILON);
        (base_secs.max(0.0)) / speed
    }
}

/// Condition controlling whether a recipe is unlocked for a crafter.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnlockRequirement {
    /// Available immediately without unlocking.
    #[default]
    AlwaysUnlocked,
    /// Requires explicit unlocking (e.g. blueprint, quest reward, research).
    Manual,
    /// Requires the crafter to be at least the specified level.
    Level(u32),
    /// Requires another recipe to be unlocked first.
    RequiresRecipe(RecipeId),
    /// Requires a specific unlock tag/flag to be granted.
    RequiresTag(String),
}

/// Full definition of a craftable recipe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftingRecipe {
    /// Unique recipe identifier.
    pub id: RecipeId,
    /// Display name.
    pub name: String,
    /// Grouping category (e.g. `"weapons"`, `"consumables"`, `"materials"`).
    #[serde(default)]
    pub category: String,
    /// Required input items (consumed and/or catalysts).
    #[serde(default)]
    pub ingredients: Vec<Ingredient>,
    /// Produced output items.
    #[serde(default)]
    pub outputs: Vec<CraftOutput>,
    /// Optional station requirement. `None` allows crafting anywhere.
    #[serde(default)]
    pub station: Option<StationRequirement>,
    /// Base crafting duration per batch in seconds.
    #[serde(default)]
    pub craft_time_secs: f32,
    /// Unlock rule for this recipe.
    #[serde(default)]
    pub unlock: UnlockRequirement,
    /// Optional maximum number of batches permitted per single craft execution.
    #[serde(default)]
    pub max_batch: Option<u32>,
    /// Arbitrary searchable tags.
    #[serde(default)]
    pub tags: BTreeSet<String>,
}

impl CraftingRecipe {
    /// Creates a minimal recipe with the given id, display name, ingredients, and outputs.
    #[must_use]
    pub fn new(
        id: impl Into<RecipeId>,
        name: impl Into<String>,
        ingredients: Vec<Ingredient>,
        outputs: Vec<CraftOutput>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            category: String::new(),
            ingredients,
            outputs,
            station: None,
            craft_time_secs: 0.0,
            unlock: UnlockRequirement::AlwaysUnlocked,
            max_batch: None,
            tags: BTreeSet::new(),
        }
    }

    /// Assigns a category.
    #[must_use]
    pub fn with_category(mut self, category: impl Into<String>) -> Self {
        self.category = category.into();
        self
    }

    /// Assigns a station requirement.
    #[must_use]
    pub fn with_station(mut self, kind: impl Into<StationKind>, min_tier: u32) -> Self {
        self.station = Some(StationRequirement::new(kind, min_tier));
        self
    }

    /// Assigns a base craft time in seconds.
    #[must_use]
    pub fn with_craft_time(mut self, secs: f32) -> Self {
        self.craft_time_secs = secs;
        self
    }

    /// Assigns an unlock requirement.
    #[must_use]
    pub fn with_unlock(mut self, unlock: UnlockRequirement) -> Self {
        self.unlock = unlock;
        self
    }

    /// Assigns a maximum batch count per execution.
    #[must_use]
    pub fn with_max_batch(mut self, max_batch: u32) -> Self {
        self.max_batch = Some(max_batch);
        self
    }

    /// Adds a searchable tag.
    #[must_use]
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tags.insert(tag.into());
        self
    }

    /// Returns `true` if this recipe contains the given tag.
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.contains(tag)
    }

    /// Iterates over consumed ingredients.
    pub fn consumed_ingredients(&self) -> impl Iterator<Item = &Ingredient> {
        self.ingredients.iter().filter(|i| i.consumed)
    }

    /// Iterates over non-consumed catalyst ingredients.
    pub fn catalyst_ingredients(&self) -> impl Iterator<Item = &Ingredient> {
        self.ingredients.iter().filter(|i| !i.consumed)
    }

    /// Returns the total quantity of all outputs produced per batch.
    #[must_use]
    pub fn total_output_count(&self) -> u64 {
        self.outputs.iter().map(|o| u64::from(o.quantity)).sum()
    }

    /// Validates recipe structure and invariants.
    pub fn validate(&self) -> Result<(), CraftingError> {
        if self.id.as_str().trim().is_empty() {
            return Err(CraftingError::InvalidRecipe {
                id: self.id.clone(),
                reason: "recipe id cannot be empty".to_owned(),
            });
        }
        if self.name.trim().is_empty() {
            return Err(CraftingError::InvalidRecipe {
                id: self.id.clone(),
                reason: "recipe name cannot be empty".to_owned(),
            });
        }
        if self.outputs.is_empty() {
            return Err(CraftingError::InvalidRecipe {
                id: self.id.clone(),
                reason: "recipe must define at least one output".to_owned(),
            });
        }
        if !self.craft_time_secs.is_finite() || self.craft_time_secs < 0.0 {
            return Err(CraftingError::InvalidRecipe {
                id: self.id.clone(),
                reason: "craft_time_secs must be finite and non-negative".to_owned(),
            });
        }
        if self.max_batch == Some(0) {
            return Err(CraftingError::InvalidRecipe {
                id: self.id.clone(),
                reason: "max_batch must be at least 1 when specified".to_owned(),
            });
        }
        for ing in &self.ingredients {
            if ing.item_id.trim().is_empty() {
                return Err(CraftingError::InvalidRecipe {
                    id: self.id.clone(),
                    reason: "ingredient item_id cannot be empty".to_owned(),
                });
            }
            if ing.quantity == 0 {
                return Err(CraftingError::InvalidRecipe {
                    id: self.id.clone(),
                    reason: format!("ingredient '{}' quantity must be > 0", ing.item_id),
                });
            }
        }
        for out in &self.outputs {
            if out.item_id.trim().is_empty() {
                return Err(CraftingError::InvalidRecipe {
                    id: self.id.clone(),
                    reason: "output item_id cannot be empty".to_owned(),
                });
            }
            if out.quantity == 0 {
                return Err(CraftingError::InvalidRecipe {
                    id: self.id.clone(),
                    reason: format!("output '{}' quantity must be > 0", out.item_id),
                });
            }
        }
        if let Some(station) = &self.station
            && station.kind.as_str().trim().is_empty()
        {
            return Err(CraftingError::InvalidRecipe {
                id: self.id.clone(),
                reason: "station kind cannot be empty".to_owned(),
            });
        }
        Ok(())
    }
}

/// Tracks which recipes, tags, and crafter level are unlocked.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockState {
    unlocked_recipes: BTreeSet<RecipeId>,
    tags: BTreeSet<String>,
    level: u32,
}

impl UnlockState {
    /// Creates an empty unlock state at level 0.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an unlock state initialized with the given crafter level.
    #[must_use]
    pub fn with_level(level: u32) -> Self {
        Self {
            level,
            ..Self::default()
        }
    }

    /// Returns the current crafter level.
    #[must_use]
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Updates the crafter level.
    pub fn set_level(&mut self, level: u32) {
        self.level = level;
    }

    /// Explicitly unlocks a recipe by id. Returns `true` if newly unlocked.
    pub fn unlock_recipe(&mut self, id: impl Into<RecipeId>) -> bool {
        self.unlocked_recipes.insert(id.into())
    }

    /// Removes an explicit recipe unlock. Returns `true` if it was present.
    pub fn lock_recipe(&mut self, id: &RecipeId) -> bool {
        self.unlocked_recipes.remove(id)
    }

    /// Grants an unlock tag/flag. Returns `true` if newly granted.
    pub fn grant_tag(&mut self, tag: impl Into<String>) -> bool {
        self.tags.insert(tag.into())
    }

    /// Revokes an unlock tag/flag. Returns `true` if it was present.
    pub fn revoke_tag(&mut self, tag: &str) -> bool {
        self.tags.remove(tag)
    }

    /// Returns `true` if the given tag is currently granted.
    #[must_use]
    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.contains(tag)
    }

    /// Returns `true` if the recipe was explicitly unlocked.
    #[must_use]
    pub fn is_explicitly_unlocked(&self, id: &RecipeId) -> bool {
        self.unlocked_recipes.contains(id)
    }

    /// Returns all explicitly unlocked recipe ids.
    #[must_use]
    pub fn unlocked_recipes(&self) -> &BTreeSet<RecipeId> {
        &self.unlocked_recipes
    }

    /// Checks whether `recipe` is unlocked under this state.
    ///
    /// Explicit unlocks override any [`UnlockRequirement`]. For
    /// [`UnlockRequirement::RequiresRecipe`], this checks only whether the
    /// prerequisite recipe id is explicitly unlocked; use
    /// [`Self::is_recipe_unlocked_with_registry`] for full recursive checks.
    #[must_use]
    pub fn is_recipe_unlocked(&self, recipe: &CraftingRecipe) -> bool {
        if self.unlocked_recipes.contains(&recipe.id) {
            return true;
        }
        match &recipe.unlock {
            UnlockRequirement::AlwaysUnlocked => true,
            UnlockRequirement::Manual => false,
            UnlockRequirement::Level(min_level) => self.level >= *min_level,
            UnlockRequirement::RequiresRecipe(prereq) => self.unlocked_recipes.contains(prereq),
            UnlockRequirement::RequiresTag(tag) => self.tags.contains(tag),
        }
    }

    /// Checks whether `recipe` is unlocked, recursively resolving
    /// [`UnlockRequirement::RequiresRecipe`] prerequisites through `registry`.
    /// Cycles are detected safely and evaluate to `false`.
    #[must_use]
    pub fn is_recipe_unlocked_with_registry(
        &self,
        recipe: &CraftingRecipe,
        registry: &RecipeRegistry,
    ) -> bool {
        let mut visited = BTreeSet::new();
        self.is_recipe_unlocked_recursive(recipe, registry, &mut visited)
    }

    fn is_recipe_unlocked_recursive(
        &self,
        recipe: &CraftingRecipe,
        registry: &RecipeRegistry,
        visited: &mut BTreeSet<RecipeId>,
    ) -> bool {
        if self.unlocked_recipes.contains(&recipe.id) {
            return true;
        }
        if !visited.insert(recipe.id.clone()) {
            return false;
        }
        match &recipe.unlock {
            UnlockRequirement::AlwaysUnlocked => true,
            UnlockRequirement::Manual => false,
            UnlockRequirement::Level(min_level) => self.level >= *min_level,
            UnlockRequirement::RequiresTag(tag) => self.tags.contains(tag),
            UnlockRequirement::RequiresRecipe(prereq_id) => {
                if self.unlocked_recipes.contains(prereq_id) {
                    return true;
                }
                registry.get(prereq_id).is_some_and(|prereq| {
                    self.is_recipe_unlocked_recursive(prereq, registry, visited)
                })
            }
        }
    }
}

/// Abstract item container interface used by crafting validation and execution.
pub trait ItemStock {
    /// Returns the currently available quantity of `item_id`.
    fn count_of(&self, item_id: &str) -> u32;

    /// Returns `true` if `quantity` units of `item_id` can be added.
    fn can_add(&self, _item_id: &str, _quantity: u32) -> bool {
        true
    }

    /// Checks the outputs of an entire exchange without changing any items.
    /// Fungible stocks estimate per-item growth. Slot-based stocks should consider the
    /// space released by inputs as well as products competing for the same slots.
    fn output_errors(
        &self,
        recipe: &RecipeId,
        consumed: &BTreeMap<String, u32>,
        produced: &BTreeMap<String, u32>,
    ) -> Vec<CraftingError> {
        produced
            .iter()
            .filter_map(|(id, &qty)| {
                let extra = qty.saturating_sub(consumed.get(id).copied().unwrap_or(0));
                (extra > 0 && !self.can_add(id, extra)).then(|| {
                    CraftingError::OutputCapacityExceeded {
                        recipe: recipe.clone(),
                        item_id: id.clone(),
                        quantity: qty,
                    }
                })
            })
            .collect()
    }

    /// Removes exactly `quantity` units on success. Failure must leave stock unchanged.
    fn remove_item(&mut self, item_id: &str, quantity: u32) -> bool;

    /// Adds exactly `quantity` units on success. Failure must leave stock unchanged.
    fn add_item(&mut self, item_id: &str, quantity: u32) -> bool;

    /// Exchanges all consumed items for all products, or leaves the stock unchanged.
    ///
    /// The default is for fungible counts: each successful primitive must be
    /// exactly reversible, in reverse order, during this exclusive borrow.
    /// Adapters with slot metadata, partial inserts or external effects must
    /// override this method, for example by committing an isolated draft only
    /// after every removal and insertion (including byproducts) succeeds.
    /// For example, a slot inventory adapter must treat a nonzero
    /// [`remainder`](crate::inventory::AddResult::remainder) as an incomplete insert.
    ///
    /// # Panics
    /// The default panics if a backend violates the reversal contract.
    fn apply_craft(&mut self, craft: &CraftResult) -> Result<(), CraftingError> {
        let mut removed = Vec::new();
        let mut added = Vec::new();
        let exchange = (|| {
            for (item, &qty) in &craft.consumed {
                if !self.remove_item(item, qty) {
                    let available = self.count_of(item);
                    return Err(CraftingError::InsufficientIngredients {
                        recipe: craft.recipe_id.clone(),
                        shortages: vec![IngredientShortage {
                            item_id: item.clone(),
                            required: qty,
                            available,
                            missing: qty.saturating_sub(available),
                            is_catalyst: false,
                        }],
                    });
                }
                removed.push((item.as_str(), qty));
            }
            for (item, &qty) in &craft.produced {
                if !self.can_add(item, qty) || !self.add_item(item, qty) {
                    return Err(CraftingError::OutputCapacityExceeded {
                        recipe: craft.recipe_id.clone(),
                        item_id: item.clone(),
                        quantity: qty,
                    });
                }
                added.push((item.as_str(), qty));
            }
            Ok(())
        })();
        if exchange.is_err() {
            for (item, qty) in added.into_iter().rev() {
                assert!(
                    self.remove_item(item, qty),
                    "ItemStock could not undo addition"
                );
            }
            for (item, qty) in removed.into_iter().rev() {
                assert!(self.add_item(item, qty), "ItemStock could not undo removal");
            }
        }
        exchange
    }
}

/// Lightweight map-backed [`ItemStock`] implementation.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimpleStock {
    items: BTreeMap<String, u32>,
}

impl SimpleStock {
    /// Creates an empty stock.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a stock populated from `(item_id, quantity)` pairs.
    #[must_use]
    pub fn from_items<I, S>(entries: I) -> Self
    where
        I: IntoIterator<Item = (S, u32)>,
        S: Into<String>,
    {
        let mut stock = Self::new();
        for (id, qty) in entries {
            if qty > 0 {
                let key = id.into();
                let entry = stock.items.entry(key).or_insert(0);
                *entry = entry.saturating_add(qty);
            }
        }
        stock
    }

    /// Sets the exact quantity of `item_id` (removing the entry when `0`).
    pub fn set(&mut self, item_id: impl Into<String>, quantity: u32) {
        let key = item_id.into();
        if quantity == 0 {
            self.items.remove(&key);
        } else {
            self.items.insert(key, quantity);
        }
    }

    /// Returns the quantity of `item_id`.
    #[must_use]
    pub fn get(&self, item_id: &str) -> u32 {
        self.items.get(item_id).copied().unwrap_or(0)
    }

    /// Returns the total item count across all entries.
    #[must_use]
    pub fn total_items(&self) -> u64 {
        self.items.values().map(|&q| u64::from(q)).sum()
    }

    /// Iterates over all `(item_id, quantity)` entries.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u32)> {
        self.items.iter().map(|(k, &v)| (k.as_str(), v))
    }
}

impl ItemStock for SimpleStock {
    fn count_of(&self, item_id: &str) -> u32 {
        self.get(item_id)
    }

    fn can_add(&self, item_id: &str, quantity: u32) -> bool {
        self.get(item_id).checked_add(quantity).is_some()
    }

    fn remove_item(&mut self, item_id: &str, quantity: u32) -> bool {
        if quantity == 0 {
            return true;
        }
        let Some(current) = self.items.get_mut(item_id) else {
            return false;
        };
        if *current < quantity {
            return false;
        }
        *current -= quantity;
        if *current == 0 {
            self.items.remove(item_id);
        }
        true
    }

    fn add_item(&mut self, item_id: &str, quantity: u32) -> bool {
        if quantity == 0 {
            return true;
        }
        let current = self.get(item_id);
        let Some(next) = current.checked_add(quantity) else {
            return false;
        };
        self.items.insert(item_id.to_owned(), next);
        true
    }
}

/// Details about a single missing ingredient or catalyst.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngredientShortage {
    /// Item identifier that was insufficient.
    pub item_id: String,
    /// Total required quantity for the requested batch count.
    pub required: u32,
    /// Quantity currently available in stock.
    pub available: u32,
    /// Missing quantity (`required - available`).
    pub missing: u32,
    /// Whether this shortage is for a non-consumed catalyst.
    pub is_catalyst: bool,
}

/// Errors produced by recipe registration, validation, and crafting execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CraftingError {
    /// Requested recipe id is not registered.
    RecipeNotFound(RecipeId),
    /// Attempted to register a recipe with an already existing id.
    DuplicateRecipe(RecipeId),
    /// Recipe definition failed structural validation.
    InvalidRecipe { id: RecipeId, reason: String },
    /// Requested batch count was invalid (e.g. `0`).
    InvalidBatchCount(u32),
    /// Requested batch count exceeded the recipe's configured `max_batch`.
    BatchExceedsLimit {
        recipe: RecipeId,
        requested: u32,
        max_batch: u32,
    },
    /// Recipe has not been unlocked yet.
    RecipeLocked(RecipeId),
    /// Required station was absent or of a different kind.
    WrongStation {
        required: StationKind,
        required_tier: u32,
        provided: Option<(StationKind, u32)>,
    },
    /// Station kind matched, but its tier was below the recipe requirement.
    StationTierTooLow {
        station: StationKind,
        required_tier: u32,
        provided_tier: u32,
    },
    /// One or more ingredients or catalysts were insufficient.
    InsufficientIngredients {
        recipe: RecipeId,
        shortages: Vec<IngredientShortage>,
    },
    /// Target stock could not accept one of the produced outputs.
    OutputCapacityExceeded {
        recipe: RecipeId,
        item_id: String,
        quantity: u32,
    },
    /// Arithmetic overflow occurred while computing batch quantities.
    Overflow { recipe: RecipeId, context: String },
}

impl fmt::Display for CraftingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RecipeNotFound(id) => write!(f, "recipe not found: '{id}'"),
            Self::DuplicateRecipe(id) => write!(f, "duplicate recipe id: '{id}'"),
            Self::InvalidRecipe { id, reason } => write!(f, "invalid recipe '{id}': {reason}"),
            Self::InvalidBatchCount(n) => write!(f, "invalid batch count: {n}"),
            Self::BatchExceedsLimit {
                recipe,
                requested,
                max_batch,
            } => write!(
                f,
                "recipe '{recipe}' batch count {requested} exceeds limit {max_batch}"
            ),
            Self::RecipeLocked(id) => write!(f, "recipe '{id}' is locked"),
            Self::WrongStation {
                required,
                required_tier,
                provided,
            } => match provided {
                Some((kind, tier)) => write!(
                    f,
                    "wrong station: requires '{required}' tier {required_tier}, got '{kind}' tier {tier}"
                ),
                None => write!(
                    f,
                    "missing station: requires '{required}' tier {required_tier}"
                ),
            },
            Self::StationTierTooLow {
                station,
                required_tier,
                provided_tier,
            } => write!(
                f,
                "station '{station}' tier {provided_tier} is below required tier {required_tier}"
            ),
            Self::InsufficientIngredients { recipe, shortages } => {
                write!(f, "insufficient ingredients for '{recipe}': ")?;
                for (idx, s) in shortages.iter().enumerate() {
                    if idx > 0 {
                        write!(f, ", ")?;
                    }
                    let tag = if s.is_catalyst { " (catalyst)" } else { "" };
                    write!(
                        f,
                        "{}{} (need {}, have {})",
                        s.item_id, tag, s.required, s.available
                    )?;
                }
                Ok(())
            }
            Self::OutputCapacityExceeded {
                recipe,
                item_id,
                quantity,
            } => write!(
                f,
                "cannot add {quantity}x '{item_id}' produced by '{recipe}'"
            ),
            Self::Overflow { recipe, context } => {
                write!(f, "arithmetic overflow for '{recipe}': {context}")
            }
        }
    }
}

impl std::error::Error for CraftingError {}

/// Comprehensive pre-flight check result for a crafting request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CraftCheck {
    /// `true` when the preflight checks pass. Commit enforces final output capacity.
    pub can_craft: bool,
    /// Maximum number of batches supported by current stock and `max_batch`.
    pub max_craftable: u32,
    /// All blocking errors detected during validation.
    pub errors: Vec<CraftingError>,
}

/// Summary returned after a successful batch craft execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftResult {
    /// Identifier of the executed recipe.
    pub recipe_id: RecipeId,
    /// Number of batches crafted.
    pub batches: u32,
    /// Total consumed quantities grouped by item id.
    pub consumed: BTreeMap<String, u32>,
    /// Total produced quantities grouped by item id.
    pub produced: BTreeMap<String, u32>,
    /// Total estimated craft time in seconds after applying station speed.
    pub total_craft_time_secs: f32,
}

/// Registry storing validated [`CraftingRecipe`] definitions.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeRegistry {
    recipes: BTreeMap<RecipeId, CraftingRecipe>,
}

impl RecipeRegistry {
    /// Creates an empty recipe registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates and registers a new recipe, rejecting duplicate ids.
    pub fn register(&mut self, recipe: CraftingRecipe) -> Result<(), CraftingError> {
        recipe.validate()?;
        if self.recipes.contains_key(&recipe.id) {
            return Err(CraftingError::DuplicateRecipe(recipe.id));
        }
        self.recipes.insert(recipe.id.clone(), recipe);
        Ok(())
    }

    /// Validates and registers a recipe, replacing any existing entry with the same id.
    pub fn register_or_replace(
        &mut self,
        recipe: CraftingRecipe,
    ) -> Result<Option<CraftingRecipe>, CraftingError> {
        recipe.validate()?;
        Ok(self.recipes.insert(recipe.id.clone(), recipe))
    }

    /// Removes a recipe by id and returns it if present.
    pub fn unregister(&mut self, id: &RecipeId) -> Option<CraftingRecipe> {
        self.recipes.remove(id)
    }

    /// Returns a recipe by id.
    #[must_use]
    pub fn get(&self, id: &RecipeId) -> Option<&CraftingRecipe> {
        self.recipes.get(id)
    }

    /// Returns `true` if a recipe with `id` is registered.
    #[must_use]
    pub fn contains(&self, id: &RecipeId) -> bool {
        self.recipes.contains_key(id)
    }

    /// Returns the number of registered recipes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Returns `true` if no recipes are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// Iterates over all registered recipes in deterministic id order.
    pub fn iter(&self) -> impl Iterator<Item = (&RecipeId, &CraftingRecipe)> {
        self.recipes.iter()
    }

    /// Returns all recipes belonging to `category`.
    #[must_use]
    pub fn by_category(&self, category: &str) -> Vec<&CraftingRecipe> {
        self.recipes
            .values()
            .filter(|r| r.category == category)
            .collect()
    }

    /// Returns all recipes carrying `tag`.
    #[must_use]
    pub fn by_tag(&self, tag: &str) -> Vec<&CraftingRecipe> {
        self.recipes.values().filter(|r| r.has_tag(tag)).collect()
    }

    /// Returns all recipes requiring the given station kind.
    #[must_use]
    pub fn by_station(&self, kind: &StationKind) -> Vec<&CraftingRecipe> {
        self.recipes
            .values()
            .filter(|r| r.station.as_ref().is_some_and(|s| &s.kind == kind))
            .collect()
    }

    /// Returns all recipes that produce `item_id`.
    #[must_use]
    pub fn by_output(&self, item_id: &str) -> Vec<&CraftingRecipe> {
        self.recipes
            .values()
            .filter(|r| r.outputs.iter().any(|o| o.item_id == item_id))
            .collect()
    }

    /// Returns all recipes that require `item_id` (consumed or catalyst).
    #[must_use]
    pub fn by_ingredient(&self, item_id: &str) -> Vec<&CraftingRecipe> {
        self.recipes
            .values()
            .filter(|r| r.ingredients.iter().any(|i| i.item_id == item_id))
            .collect()
    }

    /// Lists all recipes that can currently be crafted at least once, paired with
    /// their maximum craftable batch count.
    #[must_use]
    pub fn craftable_recipes<'a>(
        &'a self,
        stock: &impl ItemStock,
        station: Option<&StationContext>,
        unlocks: &UnlockState,
    ) -> Vec<(&'a CraftingRecipe, u32)> {
        self.recipes
            .values()
            .filter_map(|recipe| {
                if !unlocks.is_recipe_unlocked_with_registry(recipe, self) {
                    return None;
                }
                if validate_station(recipe, station).is_err() {
                    return None;
                }
                let max = max_craftable_batches(recipe, stock);
                (max > 0).then_some((recipe, max))
            })
            .collect()
    }

    /// Serializes the registry to pretty-printed JSON.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// Deserializes a registry from JSON.
    pub fn from_json(json: &str) -> serde_json::Result<Self> {
        serde_json::from_str(json)
    }
}

/// Validates that `station` satisfies `recipe`'s station kind and minimum tier.
pub fn validate_station(
    recipe: &CraftingRecipe,
    station: Option<&StationContext>,
) -> Result<(), CraftingError> {
    let Some(req) = &recipe.station else {
        return Ok(());
    };
    let Some(provided) = station else {
        return Err(CraftingError::WrongStation {
            required: req.kind.clone(),
            required_tier: req.min_tier,
            provided: None,
        });
    };
    if provided.kind != req.kind {
        return Err(CraftingError::WrongStation {
            required: req.kind.clone(),
            required_tier: req.min_tier,
            provided: Some((provided.kind.clone(), provided.tier)),
        });
    }
    if provided.tier < req.min_tier {
        return Err(CraftingError::StationTierTooLow {
            station: req.kind.clone(),
            required_tier: req.min_tier,
            provided_tier: provided.tier,
        });
    }
    Ok(())
}

/// Result of [`aggregate_requirements`]: `(consumed, catalysts)` item requirement maps.
type MergedRequirements = (BTreeMap<String, u32>, BTreeMap<String, u32>);

/// Computes merged consumed and catalyst requirements for `batches`.
fn aggregate_requirements(
    recipe: &CraftingRecipe,
    batches: u32,
) -> Result<MergedRequirements, CraftingError> {
    let mut consumed: BTreeMap<String, u32> = BTreeMap::new();
    let mut catalysts: BTreeMap<String, u32> = BTreeMap::new();

    for ing in &recipe.ingredients {
        if ing.consumed {
            let scaled =
                ing.quantity
                    .checked_mul(batches)
                    .ok_or_else(|| CraftingError::Overflow {
                        recipe: recipe.id.clone(),
                        context: format!("ingredient '{}' quantity overflow", ing.item_id),
                    })?;
            let entry = consumed.entry(ing.item_id.clone()).or_insert(0);
            *entry = entry
                .checked_add(scaled)
                .ok_or_else(|| CraftingError::Overflow {
                    recipe: recipe.id.clone(),
                    context: format!("ingredient '{}' total overflow", ing.item_id),
                })?;
        } else {
            let entry = catalysts.entry(ing.item_id.clone()).or_insert(0);
            *entry = (*entry).max(ing.quantity);
        }
    }

    Ok((consumed, catalysts))
}

/// Computes merged output quantities for `batches`.
fn aggregate_outputs(
    recipe: &CraftingRecipe,
    batches: u32,
) -> Result<BTreeMap<String, u32>, CraftingError> {
    let mut produced: BTreeMap<String, u32> = BTreeMap::new();
    for out in &recipe.outputs {
        let scaled = out
            .quantity
            .checked_mul(batches)
            .ok_or_else(|| CraftingError::Overflow {
                recipe: recipe.id.clone(),
                context: format!("output '{}' quantity overflow", out.item_id),
            })?;
        let entry = produced.entry(out.item_id.clone()).or_insert(0);
        *entry = entry
            .checked_add(scaled)
            .ok_or_else(|| CraftingError::Overflow {
                recipe: recipe.id.clone(),
                context: format!("output '{}' total overflow", out.item_id),
            })?;
    }
    Ok(produced)
}

/// Checks whether `stock` has enough ingredients and catalysts for `batches` of `recipe`.
pub fn check_ingredients(
    recipe: &CraftingRecipe,
    batches: u32,
    stock: &impl ItemStock,
) -> Result<(), CraftingError> {
    if batches == 0 {
        return Err(CraftingError::InvalidBatchCount(0));
    }
    let (consumed, catalysts) = aggregate_requirements(recipe, batches)?;
    check_requirements(&recipe.id, &consumed, &catalysts, stock)
}

fn check_requirements(
    id: &RecipeId,
    consumed: &BTreeMap<String, u32>,
    catalysts: &BTreeMap<String, u32>,
    stock: &impl ItemStock,
) -> Result<(), CraftingError> {
    let mut shortages = Vec::new();

    for (item_id, req_qty) in consumed {
        let cat_qty = catalysts.get(item_id).copied().unwrap_or(0);
        let needed = req_qty
            .checked_add(cat_qty)
            .ok_or_else(|| CraftingError::Overflow {
                recipe: id.clone(),
                context: format!("consumed and catalyst total for '{item_id}'"),
            })?;
        let available = stock.count_of(item_id);
        if available < needed {
            shortages.push(IngredientShortage {
                item_id: item_id.clone(),
                required: needed,
                available,
                missing: needed - available,
                is_catalyst: false,
            });
        }
    }

    for (item_id, cat_qty) in catalysts {
        if consumed.contains_key(item_id) {
            continue;
        }
        let available = stock.count_of(item_id);
        if available < *cat_qty {
            shortages.push(IngredientShortage {
                item_id: item_id.clone(),
                required: *cat_qty,
                available,
                missing: cat_qty - available,
                is_catalyst: true,
            });
        }
    }

    if shortages.is_empty() {
        Ok(())
    } else {
        Err(CraftingError::InsufficientIngredients {
            recipe: id.clone(),
            shortages,
        })
    }
}

/// Computes the maximum number of batches of `recipe` supported by `stock` and `max_batch`.
#[must_use]
pub fn max_craftable_batches(recipe: &CraftingRecipe, stock: &impl ItemStock) -> u32 {
    let mut consumed_per_batch: BTreeMap<&str, u64> = BTreeMap::new();
    let mut catalyst_needed: BTreeMap<&str, u64> = BTreeMap::new();

    for ing in &recipe.ingredients {
        if ing.quantity == 0 {
            continue;
        }
        if ing.consumed {
            let entry = consumed_per_batch.entry(ing.item_id.as_str()).or_insert(0);
            *entry = entry.saturating_add(u64::from(ing.quantity));
        } else {
            let entry = catalyst_needed.entry(ing.item_id.as_str()).or_insert(0);
            *entry = (*entry).max(u64::from(ing.quantity));
        }
    }

    for (item_id, needed) in &catalyst_needed {
        if u64::from(stock.count_of(item_id)) < *needed {
            return 0;
        }
    }

    let mut limit = recipe.max_batch.unwrap_or(u32::MAX);
    for (item_id, per_batch) in &consumed_per_batch {
        if *per_batch == 0 {
            continue;
        }
        let available = u64::from(stock.count_of(item_id));
        let held = catalyst_needed.get(item_id).copied().unwrap_or(0);
        let possible = available.saturating_sub(held) / per_batch;
        let possible_u32 = u32::try_from(possible).unwrap_or(u32::MAX);
        limit = limit.min(possible_u32);
        if limit == 0 {
            return 0;
        }
    }

    limit
}

/// Checks a craft without changing stock. Output capacity is an estimate per
/// item; the exchange checks shared slot and weight limits after consuming inputs.
#[must_use]
pub fn check_craft(
    registry: &RecipeRegistry,
    id: &RecipeId,
    batches: u32,
    stock: &impl ItemStock,
    station: Option<&StationContext>,
    unlocks: &UnlockState,
) -> CraftCheck {
    let Some(recipe) = registry.get(id) else {
        return CraftCheck {
            can_craft: false,
            max_craftable: 0,
            errors: vec![CraftingError::RecipeNotFound(id.clone())],
        };
    };

    let mut errors = Vec::new();
    let max_craftable = max_craftable_batches(recipe, stock);

    if batches == 0 {
        errors.push(CraftingError::InvalidBatchCount(0));
    } else if let Some(max_batch) = recipe.max_batch
        && batches > max_batch
    {
        errors.push(CraftingError::BatchExceedsLimit {
            recipe: recipe.id.clone(),
            requested: batches,
            max_batch,
        });
    }

    if !unlocks.is_recipe_unlocked_with_registry(recipe, registry) {
        errors.push(CraftingError::RecipeLocked(recipe.id.clone()));
    }

    if let Err(err) = validate_station(recipe, station) {
        errors.push(err);
    }

    if batches > 0 {
        let consumed = match aggregate_requirements(recipe, batches) {
            Ok((consumed, catalysts)) => {
                if let Err(err) = check_requirements(id, &consumed, &catalysts, stock) {
                    errors.push(err);
                }
                consumed
            }
            Err(err) => {
                errors.push(err);
                BTreeMap::new()
            }
        };
        match aggregate_outputs(recipe, batches) {
            Ok(outputs) => errors.extend(stock.output_errors(&recipe.id, &consumed, &outputs)),
            Err(err) => errors.push(err),
        }
    }

    CraftCheck {
        can_craft: errors.is_empty(),
        max_craftable,
        errors,
    }
}

/// Executes `batches` of recipe `id` atomically against `stock`.
///
/// If any check fails, `stock` is left completely unmodified.
pub fn execute_craft(
    registry: &RecipeRegistry,
    id: &RecipeId,
    batches: u32,
    stock: &mut impl ItemStock,
    station: Option<&StationContext>,
    unlocks: &UnlockState,
) -> Result<CraftResult, CraftingError> {
    let plan = prepare_craft(registry, id, batches, stock, station, unlocks)?;
    stock.apply_craft(&plan.result)?;
    Ok(plan.result)
}

struct PreparedCraft {
    result: CraftResult,
    catalysts: BTreeMap<String, u32>,
}

fn prepare_craft(
    registry: &RecipeRegistry,
    id: &RecipeId,
    batches: u32,
    stock: &impl ItemStock,
    station: Option<&StationContext>,
    unlocks: &UnlockState,
) -> Result<PreparedCraft, CraftingError> {
    let recipe = registry
        .get(id)
        .ok_or_else(|| CraftingError::RecipeNotFound(id.clone()))?;

    if batches == 0 {
        return Err(CraftingError::InvalidBatchCount(0));
    }
    if let Some(max_batch) = recipe.max_batch
        && batches > max_batch
    {
        return Err(CraftingError::BatchExceedsLimit {
            recipe: recipe.id.clone(),
            requested: batches,
            max_batch,
        });
    }
    if !unlocks.is_recipe_unlocked_with_registry(recipe, registry) {
        return Err(CraftingError::RecipeLocked(recipe.id.clone()));
    }
    validate_station(recipe, station)?;
    let (consumed, catalysts) = aggregate_requirements(recipe, batches)?;
    check_requirements(id, &consumed, &catalysts, stock)?;
    let produced = aggregate_outputs(recipe, batches)?;
    let base_total = recipe.craft_time_secs.max(0.0) * batches as f32;
    let result = CraftResult {
        recipe_id: id.clone(),
        batches,
        consumed,
        produced,
        total_craft_time_secs: station.map_or(base_total, |s| s.effective_time(base_total)),
    };
    Ok(PreparedCraft { result, catalysts })
}

/// Identifies one order within the [`CraftReservations`] that issued it.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReservationId(u64);

/// Holds ingredients and reusable tools for pending orders on one stock.
/// Use this view for ordinary crafting or item changes while orders are pending.
/// Cancellation (including dropping the view) releases holds in place, preserving
/// stack metadata and requiring no space for refunds.
pub struct CraftReservations<'a, S> {
    stock: &'a mut S,
    pending: BTreeMap<ReservationId, PreparedCraft>,
}

impl<'a, S: ItemStock> CraftReservations<'a, S> {
    /// Opens an empty set of reservations for the borrowed stock.
    pub fn new(stock: &'a mut S) -> Self {
        Self {
            stock,
            pending: BTreeMap::new(),
        }
    }

    /// Validates and holds the inputs for an order. Recipe quantities and time
    /// are fixed here. Product capacity is checked at commit.
    pub fn reserve(
        &mut self,
        registry: &RecipeRegistry,
        id: &RecipeId,
        batches: u32,
        station: Option<&StationContext>,
        unlocks: &UnlockState,
    ) -> Result<ReservationId, CraftingError> {
        let plan = prepare_craft(registry, id, batches, self, station, unlocks)?;
        // A stale handle must never settle a different order, even on another stock.
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let order = ReservationId(
            NEXT_ID
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| CraftingError::Overflow {
                    recipe: id.clone(),
                    context: "reservation id exhausted".to_owned(),
                })?,
        );
        self.pending.insert(order, plan);
        Ok(order)
    }

    /// Commits an order once. An exchange error keeps the order available for
    /// retry or cancellation. An absent order returns `Ok(None)`.
    pub fn commit(&mut self, order: ReservationId) -> Result<Option<CraftResult>, CraftingError> {
        let Some(plan) = self.pending.get(&order) else {
            return Ok(None);
        };
        self.stock.apply_craft(&plan.result)?;
        Ok(self.pending.remove(&order).map(|plan| plan.result))
    }

    /// Releases this order's holds. Returns whether the order was pending.
    pub fn cancel(&mut self, order: ReservationId) -> bool {
        self.pending.remove(&order).is_some()
    }
}

impl<S: ItemStock> ItemStock for CraftReservations<'_, S> {
    fn count_of(&self, item_id: &str) -> u32 {
        self.pending
            .values()
            .fold(self.stock.count_of(item_id), |free, plan| {
                let consumed = plan.result.consumed.get(item_id).copied().unwrap_or(0);
                let catalyst = plan.catalysts.get(item_id).copied().unwrap_or(0);
                free - consumed - catalyst
            })
    }

    fn can_add(&self, item_id: &str, quantity: u32) -> bool {
        self.stock.can_add(item_id, quantity)
    }

    fn output_errors(
        &self,
        recipe: &RecipeId,
        consumed: &BTreeMap<String, u32>,
        produced: &BTreeMap<String, u32>,
    ) -> Vec<CraftingError> {
        self.stock.output_errors(recipe, consumed, produced)
    }

    fn remove_item(&mut self, item_id: &str, quantity: u32) -> bool {
        self.count_of(item_id) >= quantity && self.stock.remove_item(item_id, quantity)
    }

    fn add_item(&mut self, item_id: &str, quantity: u32) -> bool {
        self.stock.add_item(item_id, quantity)
    }

    fn apply_craft(&mut self, craft: &CraftResult) -> Result<(), CraftingError> {
        check_requirements(&craft.recipe_id, &craft.consumed, &BTreeMap::new(), self)?;
        self.stock.apply_craft(craft)
    }
}

/// Cumulative statistics tracked by [`BatchCraftExecutor`].
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftStats {
    /// Total number of craft executions completed.
    pub executions: u64,
    /// Total number of batches completed across all executions.
    pub total_batches: u64,
    /// Total cumulative craft time in seconds.
    pub total_time_secs: f32,
    /// Cumulative consumed item quantities.
    pub consumed_items: BTreeMap<String, u64>,
    /// Cumulative produced item quantities.
    pub produced_items: BTreeMap<String, u64>,
}

/// Executes single and queued batch crafting orders while recording statistics.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchCraftExecutor {
    stats: CraftStats,
}

impl BatchCraftExecutor {
    /// Creates a new [`BatchCraftExecutor`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns cumulative statistics recorded so far.
    #[must_use]
    pub fn stats(&self) -> &CraftStats {
        &self.stats
    }

    /// Resets cumulative statistics.
    pub fn reset_stats(&mut self) {
        self.stats = CraftStats::default();
    }

    /// Executes a single batch craft order and records its stats on success.
    pub fn execute(
        &mut self,
        registry: &RecipeRegistry,
        id: &RecipeId,
        batches: u32,
        stock: &mut impl ItemStock,
        station: Option<&StationContext>,
        unlocks: &UnlockState,
    ) -> Result<CraftResult, CraftingError> {
        let result = execute_craft(registry, id, batches, stock, station, unlocks)?;
        self.record(&result);
        Ok(result)
    }

    /// Executes a sequence of `(recipe_id, batches)` orders in order.
    ///
    /// Later orders can consume items produced by earlier orders. If an order
    /// fails, execution stops immediately and returns `(order_index, error)`
    /// while leaving the failing order uncommitted.
    pub fn execute_queue(
        &mut self,
        registry: &RecipeRegistry,
        orders: &[(RecipeId, u32)],
        stock: &mut impl ItemStock,
        station: Option<&StationContext>,
        unlocks: &UnlockState,
    ) -> Result<Vec<CraftResult>, (usize, CraftingError)> {
        let mut results = Vec::with_capacity(orders.len());
        for (idx, (id, batches)) in orders.iter().enumerate() {
            match self.execute(registry, id, *batches, stock, station, unlocks) {
                Ok(res) => results.push(res),
                Err(err) => return Err((idx, err)),
            }
        }
        Ok(results)
    }

    fn record(&mut self, result: &CraftResult) {
        self.stats.executions += 1;
        self.stats.total_batches += u64::from(result.batches);
        self.stats.total_time_secs += result.total_craft_time_secs;
        for (item, &qty) in &result.consumed {
            *self.stats.consumed_items.entry(item.clone()).or_insert(0) += u64::from(qty);
        }
        for (item, &qty) in &result.produced {
            *self.stats.produced_items.entry(item.clone()).or_insert(0) += u64::from(qty);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_registry() -> RecipeRegistry {
        let mut reg = RecipeRegistry::new();

        reg.register(
            CraftingRecipe::new(
                "iron_ingot",
                "Iron Ingot",
                vec![Ingredient::new("iron_ore", 2)],
                vec![
                    CraftOutput::new("iron_ingot", 1),
                    CraftOutput::byproduct("slag", 1),
                ],
            )
            .with_category("smelting")
            .with_station("forge", 1)
            .with_craft_time(2.0)
            .with_tag("metal"),
        )
        .unwrap();

        reg.register(
            CraftingRecipe::new(
                "iron_sword",
                "Iron Sword",
                vec![
                    Ingredient::new("iron_ingot", 3),
                    Ingredient::new("wood", 1),
                    Ingredient::catalyst("hammer", 1),
                ],
                vec![CraftOutput::new("iron_sword", 1)],
            )
            .with_category("weapons")
            .with_station("forge", 2)
            .with_craft_time(5.0)
            .with_max_batch(5)
            .with_unlock(UnlockRequirement::RequiresRecipe(RecipeId::new(
                "iron_ingot",
            )))
            .with_tag("metal")
            .with_tag("combat"),
        )
        .unwrap();

        reg.register(
            CraftingRecipe::new(
                "bandage",
                "Bandage",
                vec![Ingredient::new("cloth", 2)],
                vec![CraftOutput::new("bandage", 1)],
            )
            .with_category("consumables")
            .with_craft_time(1.0)
            .with_tag("healing"),
        )
        .unwrap();

        reg
    }

    #[test]
    fn registry_crud_validation_and_queries() {
        let mut reg = sample_registry();
        assert_eq!(reg.len(), 3);
        assert!(reg.contains(&RecipeId::new("iron_sword")));

        // Duplicate id rejected.
        let dup = CraftingRecipe::new(
            "bandage",
            "Bandage Copy",
            vec![],
            vec![CraftOutput::new("bandage", 1)],
        );
        assert_eq!(
            reg.register(dup.clone()),
            Err(CraftingError::DuplicateRecipe(RecipeId::new("bandage")))
        );

        // Replace succeeds.
        assert!(reg.register_or_replace(dup).unwrap().is_some());

        // Invalid recipe rejected.
        let no_output = CraftingRecipe::new("bad", "Bad", vec![], vec![]);
        assert!(matches!(
            reg.register(no_output),
            Err(CraftingError::InvalidRecipe { .. })
        ));

        let zero_batch =
            CraftingRecipe::new("bad2", "Bad2", vec![], vec![CraftOutput::new("x", 1)])
                .with_max_batch(0);
        assert!(matches!(
            reg.register(zero_batch),
            Err(CraftingError::InvalidRecipe { .. })
        ));

        // Queries.
        assert_eq!(reg.by_category("smelting").len(), 1);
        assert_eq!(reg.by_tag("metal").len(), 2);
        assert_eq!(reg.by_station(&StationKind::new("forge")).len(), 2);
        assert_eq!(reg.by_output("slag").len(), 1);
        assert_eq!(reg.by_ingredient("hammer").len(), 1);

        // Unregister.
        assert!(reg.unregister(&RecipeId::new("bandage")).is_some());
        assert_eq!(reg.len(), 2);
    }

    #[test]
    fn json_round_trip_preserves_registry() {
        let reg = sample_registry();
        let json = reg.to_json().unwrap();
        let decoded = RecipeRegistry::from_json(&json).unwrap();
        assert_eq!(reg, decoded);
    }

    #[test]
    fn unlock_state_handles_all_requirements_and_cycles() {
        let mut reg = RecipeRegistry::new();
        reg.register(
            CraftingRecipe::new("a", "A", vec![], vec![CraftOutput::new("a", 1)])
                .with_unlock(UnlockRequirement::Manual),
        )
        .unwrap();
        reg.register(
            CraftingRecipe::new("b", "B", vec![], vec![CraftOutput::new("b", 1)])
                .with_unlock(UnlockRequirement::Level(5)),
        )
        .unwrap();
        reg.register(
            CraftingRecipe::new("c", "C", vec![], vec![CraftOutput::new("c", 1)])
                .with_unlock(UnlockRequirement::RequiresTag("master".to_owned())),
        )
        .unwrap();
        reg.register(
            CraftingRecipe::new("d", "D", vec![], vec![CraftOutput::new("d", 1)])
                .with_unlock(UnlockRequirement::RequiresRecipe(RecipeId::new("a"))),
        )
        .unwrap();
        // Cycle: e <-> f
        reg.register(
            CraftingRecipe::new("e", "E", vec![], vec![CraftOutput::new("e", 1)])
                .with_unlock(UnlockRequirement::RequiresRecipe(RecipeId::new("f"))),
        )
        .unwrap();
        reg.register(
            CraftingRecipe::new("f", "F", vec![], vec![CraftOutput::new("f", 1)])
                .with_unlock(UnlockRequirement::RequiresRecipe(RecipeId::new("e"))),
        )
        .unwrap();

        let mut unlocks = UnlockState::with_level(3);
        assert!(
            !unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("a")).unwrap(), &reg)
        );
        assert!(
            !unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("b")).unwrap(), &reg)
        );
        assert!(
            !unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("c")).unwrap(), &reg)
        );
        assert!(
            !unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("d")).unwrap(), &reg)
        );
        // Cycle must terminate cleanly as false.
        assert!(
            !unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("e")).unwrap(), &reg)
        );

        unlocks.unlock_recipe("a");
        unlocks.set_level(5);
        unlocks.grant_tag("master");
        assert!(
            unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("a")).unwrap(), &reg)
        );
        assert!(
            unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("b")).unwrap(), &reg)
        );
        assert!(
            unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("c")).unwrap(), &reg)
        );
        assert!(
            unlocks.is_recipe_unlocked_with_registry(reg.get(&RecipeId::new("d")).unwrap(), &reg)
        );
    }

    #[test]
    fn station_tier_validation() {
        let reg = sample_registry();
        let sword = reg.get(&RecipeId::new("iron_sword")).unwrap();

        assert!(matches!(
            validate_station(sword, None),
            Err(CraftingError::WrongStation { provided: None, .. })
        ));
        assert!(matches!(
            validate_station(sword, Some(&StationContext::new("workbench", 5))),
            Err(CraftingError::WrongStation {
                provided: Some(_),
                ..
            })
        ));
        assert!(matches!(
            validate_station(sword, Some(&StationContext::new("forge", 1))),
            Err(CraftingError::StationTierTooLow {
                required_tier: 2,
                provided_tier: 1,
                ..
            })
        ));
        assert!(validate_station(sword, Some(&StationContext::new("forge", 2))).is_ok());
        assert!(validate_station(sword, Some(&StationContext::new("forge", 4))).is_ok());

        // Hand recipe requires no station.
        let bandage = reg.get(&RecipeId::new("bandage")).unwrap();
        assert!(validate_station(bandage, None).is_ok());
        assert!(validate_station(bandage, Some(&StationContext::hand())).is_ok());
    }

    #[test]
    fn ingredient_check_merges_duplicates_and_catalysts() {
        let recipe = CraftingRecipe::new(
            "mix",
            "Mix",
            vec![
                Ingredient::new("herb", 2),
                Ingredient::new("herb", 1),
                Ingredient::catalyst("mortar", 1),
            ],
            vec![CraftOutput::new("potion", 1)],
        );

        let low = SimpleStock::from_items([("herb", 5), ("mortar", 1)]);
        // 2 batches need 6 herbs, only 5 available.
        let err = check_ingredients(&recipe, 2, &low).unwrap_err();
        match err {
            CraftingError::InsufficientIngredients { shortages, .. } => {
                assert_eq!(shortages.len(), 1);
                assert_eq!(shortages[0].item_id, "herb");
                assert_eq!(shortages[0].required, 6);
                assert_eq!(shortages[0].available, 5);
                assert_eq!(shortages[0].missing, 1);
            }
            other => panic!("unexpected error: {other:?}"),
        }

        // Catalyst required only once regardless of batch size.
        let ok = SimpleStock::from_items([("herb", 9), ("mortar", 1)]);
        assert!(check_ingredients(&recipe, 3, &ok).is_ok());
        assert_eq!(max_craftable_batches(&recipe, &ok), 3);

        // Missing catalyst caps max_craftable at 0.
        let no_cat = SimpleStock::from_items([("herb", 9)]);
        assert_eq!(max_craftable_batches(&recipe, &no_cat), 0);
    }

    #[test]
    fn execute_craft_consumes_produces_scales_time_and_preserves_catalyst() {
        let reg = sample_registry();
        let unlocks = UnlockState::new();
        let forge = StationContext::with_speed("forge", 2, 2.0);
        let mut stock = SimpleStock::from_items([("iron_ingot", 10), ("wood", 5), ("hammer", 1)]);

        let result = execute_craft(
            &reg,
            &RecipeId::new("iron_sword"),
            2,
            &mut stock,
            Some(&forge),
            &unlocks,
        )
        .unwrap();

        assert_eq!(result.batches, 2);
        assert_eq!(result.consumed.get("iron_ingot"), Some(&6));
        assert_eq!(result.consumed.get("wood"), Some(&2));
        assert!(!result.consumed.contains_key("hammer"));
        assert_eq!(result.produced.get("iron_sword"), Some(&2));
        assert!((result.total_craft_time_secs - 5.0).abs() < 1e-5);

        assert_eq!(stock.get("iron_ingot"), 4);
        assert_eq!(stock.get("wood"), 3);
        assert_eq!(stock.get("hammer"), 1); // Catalyst preserved.
        assert_eq!(stock.get("iron_sword"), 2);
    }

    #[test]
    fn execute_craft_is_atomic_on_failure() {
        let reg = sample_registry();
        let unlocks = UnlockState::new();
        let forge = StationContext::new("forge", 2);
        let mut stock = SimpleStock::from_items([("iron_ingot", 10), ("wood", 1)]);

        let before = stock.clone();
        // Missing hammer catalyst and only 1 wood for 2 batches.
        let err = execute_craft(
            &reg,
            &RecipeId::new("iron_sword"),
            2,
            &mut stock,
            Some(&forge),
            &unlocks,
        )
        .unwrap_err();
        assert!(matches!(err, CraftingError::InsufficientIngredients { .. }));
        assert_eq!(stock, before);

        // Exceeds max_batch (5).
        assert!(matches!(
            execute_craft(
                &reg,
                &RecipeId::new("iron_sword"),
                6,
                &mut stock,
                Some(&forge),
                &unlocks,
            ),
            Err(CraftingError::BatchExceedsLimit {
                requested: 6,
                max_batch: 5,
                ..
            })
        ));
        assert_eq!(stock, before);
    }

    #[test]
    fn reservation_is_exclusive_and_cancel_releases_only_its_materials() {
        let mut reg = RecipeRegistry::new();
        let recipe = CraftingRecipe::new(
            "polish",
            "Polish",
            vec![
                Ingredient::new("stone", 2),
                Ingredient::catalyst("stone", 1),
            ],
            vec![CraftOutput::new("tile", 1)],
        );
        let id = recipe.id.clone();
        let unlocks = UnlockState::new();
        reg.register(recipe).unwrap();
        let mut stock = SimpleStock::from_items([("stone", 8)]);
        assert_eq!(max_craftable_batches(reg.get(&id).unwrap(), &stock), 3);
        assert!(matches!(
            check_ingredients(reg.get(&id).unwrap(), 4, &stock),
            Err(CraftingError::InsufficientIngredients { shortages, .. })
                if shortages[0].required == 9
        ));
        {
            let mut orders = CraftReservations::new(&mut stock);
            let first = orders.reserve(&reg, &id, 2, None, &unlocks).unwrap();
            let second = orders.reserve(&reg, &id, 1, None, &unlocks).unwrap();
            assert_eq!(orders.count_of("stone"), 0);
            assert!(!orders.remove_item("stone", 1));
            assert!(orders.reserve(&reg, &id, 1, None, &unlocks).is_err());
            assert!(execute_craft(&reg, &id, 1, &mut orders, None, &unlocks).is_err());
            assert!(orders.cancel(first));
            assert!(!orders.cancel(first));
            assert_eq!(orders.commit(first), Ok(None));
            assert_eq!(orders.count_of("stone"), 5);
            assert_eq!(max_craftable_batches(reg.get(&id).unwrap(), &orders), 2);
            assert!(orders.remove_item("stone", 5));
            reg.unregister(&id);
            let result = orders.commit(second).unwrap().unwrap();
            assert_eq!(result.consumed["stone"], 2);
            assert_eq!(orders.count_of("stone"), 1);
            assert_eq!(orders.commit(second), Ok(None));
        }
        assert_eq!(stock, SimpleStock::from_items([("stone", 1), ("tile", 1)]));
    }

    #[test]
    fn failed_exchange_can_be_retried_or_cancelled_without_partial_outputs() {
        let reg = sample_registry();
        let id = RecipeId::new("iron_ingot");
        let forge = StationContext::new("forge", 1);
        let unlocks = UnlockState::new();
        let mut stock = SimpleStock::from_items([("iron_ore", 4), ("slag", u32::MAX)]);
        let original = stock.clone();
        let mut executor = BatchCraftExecutor::new();
        assert!(matches!(
            executor.execute(&reg, &id, 1, &mut stock, Some(&forge), &unlocks),
            Err(CraftingError::OutputCapacityExceeded { .. })
        ));
        assert_eq!(executor.stats(), &CraftStats::default());
        assert_eq!(stock, original);
        let mut orders = CraftReservations::new(&mut stock);
        let first = orders
            .reserve(&reg, &id, 1, Some(&forge), &unlocks)
            .unwrap();
        let second = orders
            .reserve(&reg, &id, 1, Some(&forge), &unlocks)
            .unwrap();
        for order in [first, second] {
            assert!(orders.commit(order).is_err());
            assert_eq!(orders.count_of("iron_ingot"), 0);
            assert_eq!(orders.count_of("iron_ore"), 0);
        }
        assert!(orders.cancel(first));
        assert!(orders.remove_item("slag", 1));
        assert!(orders.commit(second).unwrap().is_some());
        assert_eq!(
            stock,
            SimpleStock::from_items([("iron_ore", 2), ("iron_ingot", 1), ("slag", u32::MAX),])
        );
    }

    #[test]
    fn stock_exchange_restores_earlier_removals_if_a_later_input_is_unavailable() {
        let reg = sample_registry();
        let mut stock = SimpleStock::from_items([("iron_ingot", 3), ("wood", 1), ("hammer", 1)]);
        let plan = prepare_craft(
            &reg,
            &RecipeId::new("iron_sword"),
            1,
            &stock,
            Some(&StationContext::new("forge", 2)),
            &UnlockState::new(),
        )
        .unwrap();
        stock.set("wood", 0);
        let original = stock.clone();
        assert!(matches!(
            stock.apply_craft(&plan.result),
            Err(CraftingError::InsufficientIngredients { .. })
        ));
        assert_eq!(stock, original);
    }

    #[test]
    fn dropped_holds_release_in_place_and_cannot_settle_a_new_order() {
        let mut reg = RecipeRegistry::new();
        let recipe = CraftingRecipe::new(
            "reuse",
            "Reuse",
            vec![Ingredient::new("ore", 1)],
            vec![CraftOutput::new("ore", 1)],
        );
        let id = recipe.id.clone();
        reg.register(recipe).unwrap();
        let mut stock = SimpleStock::from_items([("ore", u32::MAX)]);
        let unlocks = UnlockState::new();
        assert!(check_craft(&reg, &id, 1, &stock, None, &unlocks).can_craft);
        let stale = CraftReservations::new(&mut stock)
            .reserve(&reg, &id, 1, None, &unlocks)
            .unwrap();
        assert_eq!(stock.get("ore"), u32::MAX);
        let mut orders = CraftReservations::new(&mut stock);
        let fresh = orders.reserve(&reg, &id, 1, None, &unlocks).unwrap();
        assert_eq!(orders.commit(stale), Ok(None));
        assert!(orders.commit(fresh).unwrap().is_some());
        assert_eq!(stock.get("ore"), u32::MAX);
    }

    #[test]
    fn check_craft_reports_multiple_blocking_errors() {
        let mut reg = sample_registry();
        reg.register(
            CraftingRecipe::new(
                "legendary_blade",
                "Legendary Blade",
                vec![Ingredient::new("mythril", 4)],
                vec![CraftOutput::new("legendary_blade", 1)],
            )
            .with_station("anvil", 3)
            .with_unlock(UnlockRequirement::Manual),
        )
        .unwrap();

        let stock = SimpleStock::new();
        let unlocks = UnlockState::new();
        let check = check_craft(
            &reg,
            &RecipeId::new("legendary_blade"),
            1,
            &stock,
            None,
            &unlocks,
        );

        assert!(!check.can_craft);
        assert_eq!(check.max_craftable, 0);
        assert_eq!(check.errors.len(), 3);
        assert!(
            check
                .errors
                .iter()
                .any(|e| matches!(e, CraftingError::RecipeLocked(_)))
        );
        assert!(
            check
                .errors
                .iter()
                .any(|e| matches!(e, CraftingError::WrongStation { .. }))
        );
        assert!(
            check
                .errors
                .iter()
                .any(|e| matches!(e, CraftingError::InsufficientIngredients { .. }))
        );
    }

    #[test]
    fn batch_executor_chains_queue_and_tracks_stats() {
        let reg = sample_registry();
        let unlocks = UnlockState::new();
        let forge = StationContext::new("forge", 2);
        let mut stock = SimpleStock::from_items([("iron_ore", 12), ("wood", 4), ("hammer", 1)]);

        let mut executor = BatchCraftExecutor::new();
        let orders = vec![
            (RecipeId::new("iron_ingot"), 6),
            (RecipeId::new("iron_sword"), 2),
        ];

        let results = executor
            .execute_queue(&reg, &orders, &mut stock, Some(&forge), &unlocks)
            .unwrap();

        assert_eq!(results.len(), 2);
        assert_eq!(stock.get("iron_ore"), 0);
        assert_eq!(stock.get("iron_ingot"), 0);
        assert_eq!(stock.get("slag"), 6);
        assert_eq!(stock.get("iron_sword"), 2);

        let stats = executor.stats();
        assert_eq!(stats.executions, 2);
        assert_eq!(stats.total_batches, 8);
        assert!((stats.total_time_secs - 22.0).abs() < 1e-5);
        assert_eq!(stats.produced_items.get("slag"), Some(&6));
        assert_eq!(stats.produced_items.get("iron_sword"), Some(&2));
    }

    #[test]
    fn craftable_recipes_filters_by_unlock_station_and_stock() {
        let reg = sample_registry();
        let unlocks = UnlockState::new();
        let stock = SimpleStock::from_items([("iron_ore", 5), ("cloth", 6)]);

        // Without station, only bandage is craftable (3x).
        let hand_list = reg.craftable_recipes(&stock, None, &unlocks);
        assert_eq!(hand_list.len(), 1);
        assert_eq!(hand_list[0].0.id, RecipeId::new("bandage"));
        assert_eq!(hand_list[0].1, 3);

        // At forge tier 1, iron_ingot becomes craftable (2x).
        let forge1 = StationContext::new("forge", 1);
        let forge_list = reg.craftable_recipes(&stock, Some(&forge1), &unlocks);
        assert_eq!(forge_list.len(), 2);
    }
}
