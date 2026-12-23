//! Adapter for crafting and reserving directly from a slot-based inventory.
//! Mutations use a draft so a failed multi-output exchange preserves slot order and metadata.
use crate::crafting_system::{CraftResult, CraftingError, IngredientShortage, ItemStock, RecipeId};
use crate::inventory::{Inventory, ItemId, ItemRegistry, ItemStack};
use std::collections::BTreeMap;

pub struct InventoryCraftStock<'a> {
    inventory: &'a mut Inventory,
    items: &'a ItemRegistry,
}
impl<'a> InventoryCraftStock<'a> {
    pub fn new(inventory: &'a mut Inventory, items: &'a ItemRegistry) -> Self {
        Self { inventory, items }
    }
    pub fn inventory(&self) -> &Inventory {
        self.inventory
    }
    fn edited(
        &self,
        recipe: &RecipeId,
        consumed: &BTreeMap<String, u32>,
        produced: &BTreeMap<String, u32>,
    ) -> Result<Inventory, CraftingError> {
        let mut next = self.inventory.clone();
        for (id, &qty) in consumed {
            let item = ItemId::new(id);
            if qty > 0 && next.remove_exact(&item, qty).is_err() {
                let available = next.count(&item);
                return Err(CraftingError::InsufficientIngredients {
                    recipe: recipe.clone(),
                    shortages: vec![IngredientShortage {
                        item_id: id.clone(),
                        required: qty,
                        available,
                        missing: qty.saturating_sub(available),
                        is_catalyst: false,
                    }],
                });
            }
        }
        for (id, &qty) in produced {
            if qty == 0 {
                continue;
            }
            if !self.items.contains(&ItemId::new(id)) {
                return Err(CraftingError::InvalidRecipe {
                    id: recipe.clone(),
                    reason: format!("unknown output item '{id}'"),
                });
            }
            if next
                .add_stack_exact(self.items, ItemStack::new(id.as_str(), qty))
                .is_err()
            {
                return Err(CraftingError::OutputCapacityExceeded {
                    recipe: recipe.clone(),
                    item_id: id.clone(),
                    quantity: qty,
                });
            }
        }
        Ok(next)
    }
}
impl ItemStock for InventoryCraftStock<'_> {
    fn count_of(&self, id: &str) -> u32 {
        self.inventory.count(&ItemId::new(id))
    }
    fn can_add(&self, id: &str, qty: u32) -> bool {
        qty == 0
            || self
                .inventory
                .clone()
                .add_stack_exact(self.items, ItemStack::new(id, qty))
                .is_ok()
    }
    fn output_errors(
        &self,
        recipe: &RecipeId,
        consumed: &BTreeMap<String, u32>,
        produced: &BTreeMap<String, u32>,
    ) -> Vec<CraftingError> {
        match self.edited(recipe, consumed, produced) {
            // The caller already reports missing inputs, and cannot determine the space they'd free.
            Ok(_) | Err(CraftingError::InsufficientIngredients { .. }) => vec![],
            Err(error) => vec![error],
        }
    }
    fn remove_item(&mut self, id: &str, qty: u32) -> bool {
        qty == 0 || self.inventory.remove_exact(&ItemId::new(id), qty).is_ok()
    }
    fn add_item(&mut self, id: &str, qty: u32) -> bool {
        qty == 0
            || self
                .inventory
                .add_stack_exact(self.items, ItemStack::new(id, qty))
                .is_ok()
    }
    fn apply_craft(&mut self, craft: &CraftResult) -> Result<(), CraftingError> {
        let next = self.edited(&craft.recipe_id, &craft.consumed, &craft.produced)?;
        *self.inventory = next;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting_system::{
        CraftOutput, CraftReservations, CraftingRecipe, Ingredient, RecipeRegistry, UnlockState,
        check_craft, execute_craft,
    };
    use crate::inventory::ItemDef;
    fn items() -> ItemRegistry {
        let mut items = ItemRegistry::new();
        for (id, mass) in [("ore", 1.), ("tool", 1.), ("bar", 1.), ("dust", 1.)] {
            items
                .register(ItemDef::new(id, id, 1).with_weight(mass))
                .unwrap();
        }
        items
    }
    fn recipe(outputs: Vec<CraftOutput>) -> (RecipeRegistry, RecipeId) {
        let mut recipes = RecipeRegistry::new();
        recipes
            .register(CraftingRecipe::new(
                "smelt",
                "Smelt",
                vec![Ingredient::new("ore", 1), Ingredient::catalyst("tool", 1)],
                outputs,
            ))
            .unwrap();
        (recipes, "smelt".into())
    }
    fn filled(items: &ItemRegistry, n: usize, weight: f32) -> Inventory {
        let mut inv = Inventory::with_max_weight(n, weight);
        inv.add_stack_exact(
            items,
            ItemStack::new("ore", 1).with_metadata("origin", "vein-29"),
        )
        .unwrap();
        inv.add_stack_exact(
            items,
            ItemStack::new("tool", 1).with_metadata("durability", "42"),
        )
        .unwrap();
        inv
    }
    #[test]
    fn reservation_reuses_the_consumed_slot_and_keeps_catalyst_metadata() {
        let items = items();
        let mut inv = filled(&items, 2, 2.);
        let original_tool = inv.slot(1).unwrap().cloned().unwrap();
        let (mut stock, (recipes, id), unlock) = (
            InventoryCraftStock::new(&mut inv, &items),
            recipe(vec![CraftOutput::new("bar", 1)]),
            UnlockState::new(),
        );
        assert!(!stock.can_add("bar", 1));
        assert!(check_craft(&recipes, &id, 1, &stock, None, &unlock).can_craft);
        let mut orders = CraftReservations::new(&mut stock);
        let order = orders.reserve(&recipes, &id, 1, None, &unlock).unwrap();
        assert_eq!(orders.count_of("tool"), 0);
        assert!(orders.commit(order).unwrap().is_some());
        assert!(orders.commit(order).unwrap().is_none());
        drop(orders);
        assert_eq!(stock.inventory().slot(1).unwrap(), Some(&original_tool));
        assert_eq!(
            stock.inventory().slot(0).unwrap().unwrap().item_id,
            ItemId::new("bar")
        );
    }
    #[test]
    fn preview_and_commit_consider_byproducts_together_and_restore_the_exact_inventory() {
        let items = items();
        for (capacity, weight) in [(2, 8.), (3, 2.)] {
            let mut inv = filled(&items, capacity, weight);
            let before = inv.clone();
            let (mut stock, (recipes, id), unlock) = (
                InventoryCraftStock::new(&mut inv, &items),
                recipe(vec![
                    CraftOutput::new("bar", 1),
                    CraftOutput::byproduct("dust", 1),
                ]),
                UnlockState::new(),
            );
            let check = check_craft(&recipes, &id, 1, &stock, None, &unlock);
            assert!(!check.can_craft);
            assert!(
                matches!(check.errors.as_slice(), [CraftingError::OutputCapacityExceeded{item_id,..}] if item_id=="dust")
            );
            let mut orders = CraftReservations::new(&mut stock);
            let order = orders.reserve(&recipes, &id, 1, None, &unlock).unwrap();
            assert!(matches!(
                orders.commit(order),
                Err(CraftingError::OutputCapacityExceeded { .. })
            ));
            assert!(orders.cancel(order));
            drop(orders);
            assert_eq!(stock.inventory(), &before);
        }
    }
    #[test]
    fn an_unregistered_output_or_missing_ingredient_does_not_destroy_the_input() {
        let items = items();
        let mut inv = filled(&items, 2, 4.);
        let before = inv.clone();
        let (mut stock, (recipes, id), unlock) = (
            InventoryCraftStock::new(&mut inv, &items),
            recipe(vec![CraftOutput::new("unknown", 1)]),
            UnlockState::new(),
        );
        assert!(matches!(
            execute_craft(&recipes, &id, 1, &mut stock, None, &unlock),
            Err(CraftingError::InvalidRecipe { .. })
        ));
        assert_eq!(stock.inventory(), &before);
        assert!(stock.remove_item("ore", 1));
        let check = check_craft(&recipes, &id, 1, &stock, None, &unlock);
        assert!(matches!(
            check.errors.as_slice(),
            [CraftingError::InsufficientIngredients { .. }]
        ));
    }
}
