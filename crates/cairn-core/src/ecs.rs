//! Lightweight archetype-based ECS (`ArchetypeStore`) for cache-friendly component iteration.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;

/// Lightweight opaque entity handle stored inside `ArchetypeStore`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EcsEntity(pub u64);

trait Column: Any {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn swap_remove_entity(&mut self, index: usize);
    fn len(&self) -> usize;
}

impl<T: 'static> Column for Vec<T> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn swap_remove_entity(&mut self, index: usize) {
        self.swap_remove(index);
    }

    fn len(&self) -> usize {
        self.len()
    }
}

/// Archetype table storing homogeneous component columns aligned by row index.
pub struct Archetype {
    pub signature: Vec<TypeId>,
    pub entities: Vec<EcsEntity>,
    columns: BTreeMap<TypeId, Box<dyn Column>>,
}

impl Archetype {
    fn new(signature: Vec<TypeId>) -> Self {
        Self {
            signature,
            entities: Vec::new(),
            columns: BTreeMap::new(),
        }
    }

    pub fn column<T: 'static>(&self) -> Option<&[T]> {
        self.columns
            .get(&TypeId::of::<T>())
            .and_then(|c| c.as_any().downcast_ref::<Vec<T>>())
            .map(|v| v.as_slice())
    }

    pub fn column_mut<T: 'static>(&mut self) -> Option<&mut [T]> {
        self.columns
            .get_mut(&TypeId::of::<T>())
            .and_then(|c| c.as_any_mut().downcast_mut::<Vec<T>>())
            .map(|v| v.as_mut_slice())
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }
}

/// Minimal archetype-based ECS store indexing entities by their exact component set.
#[derive(Default)]
pub struct ArchetypeStore {
    next_id: u64,
    archetypes: Vec<Archetype>,
    locations: BTreeMap<EcsEntity, (usize, usize)>,
}

impl ArchetypeStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn get_or_create_archetype(&mut self, mut sig: Vec<TypeId>) -> usize {
        sig.sort();
        if let Some((idx, _)) = self
            .archetypes
            .iter()
            .enumerate()
            .find(|(_, a)| a.signature == sig)
        {
            return idx;
        }
        let idx = self.archetypes.len();
        self.archetypes.push(Archetype::new(sig));
        idx
    }

    /// Spawns an entity with a single component `A`.
    pub fn spawn_one<A: 'static>(&mut self, a: A) -> EcsEntity {
        let entity = EcsEntity(self.next_id);
        self.next_id += 1;
        let arch_idx = self.get_or_create_archetype(vec![TypeId::of::<A>()]);
        let arch = &mut self.archetypes[arch_idx];
        let row = arch.entities.len();
        arch.entities.push(entity);
        let col = arch
            .columns
            .entry(TypeId::of::<A>())
            .or_insert_with(|| Box::new(Vec::<A>::new()));
        col.as_any_mut().downcast_mut::<Vec<A>>().unwrap().push(a);
        self.locations.insert(entity, (arch_idx, row));
        entity
    }

    /// Spawns an entity with two components `(A, B)`.
    pub fn spawn_pair<A: 'static, B: 'static>(&mut self, a: A, b: B) -> EcsEntity {
        let entity = EcsEntity(self.next_id);
        self.next_id += 1;
        let arch_idx = self.get_or_create_archetype(vec![TypeId::of::<A>(), TypeId::of::<B>()]);
        let arch = &mut self.archetypes[arch_idx];
        let row = arch.entities.len();
        arch.entities.push(entity);
        arch.columns
            .entry(TypeId::of::<A>())
            .or_insert_with(|| Box::new(Vec::<A>::new()))
            .as_any_mut()
            .downcast_mut::<Vec<A>>()
            .unwrap()
            .push(a);
        arch.columns
            .entry(TypeId::of::<B>())
            .or_insert_with(|| Box::new(Vec::<B>::new()))
            .as_any_mut()
            .downcast_mut::<Vec<B>>()
            .unwrap()
            .push(b);
        self.locations.insert(entity, (arch_idx, row));
        entity
    }

    pub fn despawn(&mut self, entity: EcsEntity) -> bool {
        let Some((arch_idx, row)) = self.locations.remove(&entity) else {
            return false;
        };
        let arch = &mut self.archetypes[arch_idx];
        arch.entities.swap_remove(row);
        for col in arch.columns.values_mut() {
            debug_assert!(row < col.len());
            col.swap_remove_entity(row);
        }
        if let Some(&moved) = arch.entities.get(row) {
            self.locations.insert(moved, (arch_idx, row));
        }
        true
    }

    pub fn get<T: 'static>(&self, entity: EcsEntity) -> Option<&T> {
        let &(arch_idx, row) = self.locations.get(&entity)?;
        self.archetypes[arch_idx].column::<T>()?.get(row)
    }

    pub fn archetypes_with<T: 'static>(&self) -> impl Iterator<Item = &Archetype> {
        let tid = TypeId::of::<T>();
        self.archetypes
            .iter()
            .filter(move |a| a.signature.contains(&tid))
    }

    pub fn len(&self) -> usize {
        self.locations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.locations.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Pos(f32);
    #[derive(Debug, PartialEq)]
    struct Vel(f32);

    #[test]
    fn archetype_store_spawns_queries_and_despawns_with_swap_remove() {
        let mut store = ArchetypeStore::new();
        let e1 = store.spawn_pair(Pos(1.0), Vel(2.0));
        let e2 = store.spawn_pair(Pos(10.0), Vel(20.0));
        let e3 = store.spawn_one(Pos(99.0));
        assert_eq!(store.len(), 3);
        assert_eq!(store.get::<Pos>(e1), Some(&Pos(1.0)));
        assert_eq!(store.get::<Vel>(e3), None);

        let pos_arch_count = store.archetypes_with::<Pos>().count();
        assert_eq!(pos_arch_count, 2);

        assert!(store.despawn(e1));
        assert_eq!(store.get::<Pos>(e1), None);
        assert_eq!(store.get::<Pos>(e2), Some(&Pos(10.0)));
        assert_eq!(store.get::<Vel>(e2), Some(&Vel(20.0)));
        assert_eq!(store.len(), 2);
    }
}
