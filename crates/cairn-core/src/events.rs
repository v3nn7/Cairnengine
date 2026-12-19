//! Typed, deferred multi-channel event bus.
//!
//! Systems can [`EventBus::publish`] strongly typed events into per-type FIFO
//! queues backed by [`TypeId`] and [`Any`], then consume them later in batch via
//! [`EventBus::drain`] without borrowing the bus during iteration.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;

trait EventQueue: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    fn clear(&mut self);
}

struct TypedQueue<E> {
    items: Vec<E>,
}

impl<E> TypedQueue<E> {
    fn new() -> Self {
        Self { items: Vec::new() }
    }
}

impl<E: Any + Send + Sync> EventQueue for TypedQueue<E> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn clear(&mut self) {
        self.items.clear();
    }
}

/// A typed, deferred event bus supporting multiple independent event types.
///
/// Each event type `E` gets its own FIFO queue keyed by [`TypeId::of::<E>()`].
/// Publishing appends to the queue, and draining removes and returns all queued
/// events of type `E` as a `Vec<E>` so callers can safely publish follow-up
/// events while handling the drained batch.
#[derive(Default)]
pub struct EventBus {
    queues: HashMap<TypeId, Box<dyn EventQueue>>,
}

impl fmt::Debug for EventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventBus")
            .field("event_types", &self.queues.len())
            .field("total_events", &self.len())
            .finish()
    }
}

impl EventBus {
    /// Creates an empty `EventBus`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues `event` onto the deferred queue for type `E`.
    pub fn publish<E: Any + Send + Sync>(&mut self, event: E) {
        let queue = self
            .queues
            .entry(TypeId::of::<E>())
            .or_insert_with(|| Box::new(TypedQueue::<E>::new()));
        let typed = queue
            .as_any_mut()
            .downcast_mut::<TypedQueue<E>>()
            .expect("TypeId mismatch in EventBus queue");
        typed.items.push(event);
    }

    /// Drains and returns all queued events of type `E` in FIFO order.
    ///
    /// Events of other types remain queued and untouched.
    pub fn drain<E: Any + Send + Sync>(&mut self) -> Vec<E> {
        let Some(queue) = self.queues.get_mut(&TypeId::of::<E>()) else {
            return Vec::new();
        };
        let typed = queue
            .as_any_mut()
            .downcast_mut::<TypedQueue<E>>()
            .expect("TypeId mismatch in EventBus queue");
        std::mem::take(&mut typed.items)
    }

    /// Returns the total number of queued events across all event types.
    pub fn len(&self) -> usize {
        self.queues.values().map(|q| q.len()).sum()
    }

    /// Returns `true` if no events of any type are currently queued.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the number of queued events of type `E`.
    pub fn len_of<E: Any + Send + Sync>(&self) -> usize {
        self.queues
            .get(&TypeId::of::<E>())
            .and_then(|q| q.as_any().downcast_ref::<TypedQueue<E>>())
            .map_or(0, |q| q.items.len())
    }

    /// Removes all queued events of all types.
    pub fn clear(&mut self) {
        self.queues.clear();
    }

    /// Removes all queued events of type `E` without affecting other types.
    pub fn clear_of<E: Any + Send + Sync>(&mut self) {
        if let Some(queue) = self.queues.get_mut(&TypeId::of::<E>()) {
            queue.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct DamageEvent {
        target: u32,
        amount: i32,
    }

    #[derive(Debug, PartialEq, Eq)]
    struct SpawnEvent(String);

    #[derive(Debug, PartialEq, Eq)]
    struct PingEvent;

    #[test]
    fn new_bus_is_empty() {
        let mut bus = EventBus::new();
        assert_eq!(bus.len(), 0);
        assert!(bus.is_empty());
        assert_eq!(bus.len_of::<DamageEvent>(), 0);
        assert!(bus.drain::<DamageEvent>().is_empty());
    }

    #[test]
    fn publish_and_drain_preserves_fifo_order() {
        let mut bus = EventBus::new();
        bus.publish(DamageEvent {
            target: 1,
            amount: 10,
        });
        bus.publish(DamageEvent {
            target: 2,
            amount: 25,
        });

        assert_eq!(bus.len(), 2);
        assert_eq!(bus.len_of::<DamageEvent>(), 2);
        assert!(!bus.is_empty());

        let drained = bus.drain::<DamageEvent>();
        assert_eq!(
            drained,
            vec![
                DamageEvent {
                    target: 1,
                    amount: 10
                },
                DamageEvent {
                    target: 2,
                    amount: 25
                },
            ]
        );
        assert_eq!(bus.len(), 0);
        assert!(bus.is_empty());
        assert!(bus.drain::<DamageEvent>().is_empty());
    }

    #[test]
    fn multi_type_isolation() {
        let mut bus = EventBus::new();
        bus.publish(DamageEvent {
            target: 7,
            amount: 3,
        });
        bus.publish(SpawnEvent("goblin".into()));
        bus.publish(PingEvent);
        bus.publish(SpawnEvent("slime".into()));

        assert_eq!(bus.len(), 4);
        assert_eq!(bus.len_of::<DamageEvent>(), 1);
        assert_eq!(bus.len_of::<SpawnEvent>(), 2);
        assert_eq!(bus.len_of::<PingEvent>(), 1);

        let spawns = bus.drain::<SpawnEvent>();
        assert_eq!(
            spawns,
            vec![SpawnEvent("goblin".into()), SpawnEvent("slime".into())]
        );
        assert_eq!(bus.len(), 2);
        assert_eq!(bus.len_of::<SpawnEvent>(), 0);
        assert_eq!(bus.len_of::<DamageEvent>(), 1);
        assert_eq!(bus.len_of::<PingEvent>(), 1);

        assert_eq!(bus.drain::<PingEvent>(), vec![PingEvent]);
        assert_eq!(
            bus.drain::<DamageEvent>(),
            vec![DamageEvent {
                target: 7,
                amount: 3
            }]
        );
        assert!(bus.is_empty());
    }

    #[test]
    fn publish_during_drain_processing() {
        let mut bus = EventBus::new();
        bus.publish(DamageEvent {
            target: 1,
            amount: 50,
        });

        for ev in bus.drain::<DamageEvent>() {
            if ev.amount >= 50 {
                bus.publish(SpawnEvent(format!("loot-{}", ev.target)));
            }
        }

        assert_eq!(bus.len_of::<DamageEvent>(), 0);
        assert_eq!(bus.drain::<SpawnEvent>(), vec![SpawnEvent("loot-1".into())]);
    }

    #[test]
    fn clear_and_clear_of() {
        let mut bus = EventBus::new();
        bus.publish(DamageEvent {
            target: 1,
            amount: 5,
        });
        bus.publish(SpawnEvent("npc".into()));

        bus.clear_of::<DamageEvent>();
        assert_eq!(bus.len_of::<DamageEvent>(), 0);
        assert_eq!(bus.len_of::<SpawnEvent>(), 1);
        assert_eq!(bus.len(), 1);

        bus.publish(PingEvent);
        assert_eq!(bus.len(), 2);

        bus.clear();
        assert_eq!(bus.len(), 0);
        assert!(bus.is_empty());
        assert!(bus.drain::<SpawnEvent>().is_empty());
        assert!(bus.drain::<PingEvent>().is_empty());
    }

    #[test]
    fn debug_and_send_sync_bounds() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<EventBus>();

        let mut bus = EventBus::new();
        bus.publish(PingEvent);
        let dbg = format!("{bus:?}");
        assert!(dbg.contains("EventBus"));
        assert!(dbg.contains("total_events: 1"));
    }
}
