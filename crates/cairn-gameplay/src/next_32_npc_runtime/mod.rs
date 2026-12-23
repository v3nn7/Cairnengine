//! Distance-gated NPC updates using the engine's resumable behavior trees.
//! See INTEGRATION.md for the fixed-step host contract.

use std::cmp::Reverse;
use std::collections::{BTreeMap, btree_map::Entry};
use std::ops::Bound::{Excluded, Included, Unbounded};

use crate::behavior_tree::{BehaviorTree, BtExecution, BtStatus};

mod sensing;
use sensing::distance_squared;
pub use sensing::{Interest, Senses};

/// Host-owned sensors, blackboards and actions. Each ID identifies one live NPC.
/// Callbacks receive the latest sample even when resuming an older traversal.
pub trait NpcWorld<Id = u64> {
    /// Missing or invalid transforms put the NPC to sleep.
    fn position(&self, id: Id) -> Option<[f32; 3]>;
    fn sense(&mut self, id: Id, senses: &mut Senses<Id>);
    fn condition(&mut self, id: Id, focus: Option<&Interest<Id>>, name: &str) -> bool;
    fn action(&mut self, id: Id, focus: Option<&Interest<Id>>, name: &str) -> BtStatus;
    /// Called once for an unfinished action on sleep, interrupt or removal.
    fn cancel(&mut self, id: Id, name: &str);
}

/// Distances are in world units. All periods count calls to [`NpcRuntime::tick`].
#[derive(Debug, Clone, Copy)]
pub struct NpcPolicy {
    /// Within this radius, request a tree tick every simulation step.
    pub near: f32,
    /// Sleeping NPCs enter at or below this distance from any observer.
    pub wake: f32,
    /// Active NPCs leave only beyond this distance from every observer.
    pub sleep: f32,
    /// Minimum interval between completed, unfocused background traversals.
    pub idle_period: u32,
    /// Number of unsampled steps for which a focus may still be used.
    pub max_sample_age: u32,
}

/// Independent limits for one simulation step. A zero disables that work.
#[derive(Debug, Clone, Copy, Default)]
pub struct TickBudget {
    pub max_senses: usize,
    pub max_ticks: usize,
    pub max_steps: usize,
    pub steps_per_tick: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickReport {
    pub active: usize,
    pub woke: usize,
    pub slept: usize,
    pub sensed: usize,
    pub ticks: usize,
    pub steps: usize,
    /// Ready NPCs skipped because of a budget limit. Excludes idle cooldowns.
    pub deferred: usize,
    /// Ticks that exhausted their slice before producing a status.
    pub unfinished: usize,
    pub running: usize,
    pub succeeded: usize,
    pub failed: usize,
}

struct Agent<'tree, Id> {
    execution: BtExecution<'tree>,
    active: bool,
    focus: Option<Interest<Id>>,
    sample_age: u32,
    cooldown: u32,
    waited: u64,
}

impl<Id: Copy> Agent<'_, Id> {
    fn interrupt(&mut self, id: Id, world: &mut impl NpcWorld<Id>) {
        if let Some(name) = self.execution.interrupt() {
            world.cancel(id, name);
        }
        self.cooldown = 0;
    }

    fn advance(
        &mut self,
        id: Id,
        world: &mut impl NpcWorld<Id>,
        limit: usize,
        report: &mut TickReport,
    ) -> Option<BtStatus> {
        self.waited = 0;
        report.ticks += 1;
        let focus = self.focus.as_ref();
        // BtExecution returns a status, not a step count. Single stepping
        // charges actual work and passes unused steps to the next NPC.
        for _ in 0..limit {
            report.steps += 1;
            let status = self.execution.tick(
                1,
                world,
                |w, name| w.condition(id, focus, name),
                |w, name| w.action(id, focus, name),
            );
            // Do not re-poll a running action or restart a completed tree.
            if status.is_some() {
                return status;
            }
        }
        None
    }
}

/// Persist this between simulation steps. Trees may be shared across agents.
/// IDs must have stable ordering (e.g. entity UUIDs or generational handles).
pub struct NpcRuntime<'tree, Id = u64> {
    policy: NpcPolicy,
    agents: BTreeMap<Id, Agent<'tree, Id>>,
    last_sensed: Option<Id>,
    ready: Vec<(Reverse<u64>, Id)>,
}

impl<'tree, Id: Copy + Ord> NpcRuntime<'tree, Id> {
    /// Requires finite distances `0 <= near <= wake <= sleep` and a positive idle period.
    pub fn new(policy: NpcPolicy) -> Option<Self> {
        if !(0.0 <= policy.near
            && policy.near <= policy.wake
            && policy.wake <= policy.sleep
            && policy.sleep.is_finite()
            && policy.idle_period > 0)
        {
            return None;
        }
        Some(Self {
            policy,
            agents: BTreeMap::new(),
            last_sensed: None,
            ready: Vec::new(),
        })
    }

    /// Duplicate IDs return false without replacing the existing cursor.
    pub fn register(&mut self, id: Id, tree: &'tree BehaviorTree) -> bool {
        let Entry::Vacant(slot) = self.agents.entry(id) else {
            return false;
        };
        slot.insert(Agent {
            execution: tree.execution(),
            active: false,
            focus: None,
            sample_age: 0,
            cooldown: 0,
            waited: 0,
        });
        true
    }

    /// Reset the traversal after an external state change. Retains the sample.
    pub fn interrupt(&mut self, id: Id, world: &mut impl NpcWorld<Id>) -> bool {
        let Some(agent) = self.agents.get_mut(&id) else {
            return false;
        };
        agent.interrupt(id, world);
        true
    }

    /// Call before destroying the host's action state or reusing an ID.
    pub fn remove(&mut self, id: Id, world: &mut impl NpcWorld<Id>) -> bool {
        let Some(mut agent) = self.agents.remove(&id) else {
            return false;
        };
        agent.interrupt(id, world);
        true
    }

    pub fn is_active(&self, id: Id) -> bool {
        self.agents.get(&id).is_some_and(|a| a.active)
    }

    pub fn interest(&self, id: Id) -> Option<&Interest<Id>> {
        self.agents.get(&id)?.focus.as_ref()
    }

    /// Refresh activation even at zero budget. Sample sensors round-robin,
    /// then run at most one slice per ready NPC, with aging to prevent starvation.
    pub fn tick(
        &mut self,
        observers: &[[f32; 3]],
        budget: TickBudget,
        world: &mut impl NpcWorld<Id>,
    ) -> TickReport {
        let mut report = TickReport::default();
        let policy = self.policy;
        self.ready.clear();

        // Two disjoint ranges continue after the previous sensor ID, even if
        // that NPC has since despawned. No scan of sleeping sensors is charged.
        let cursor = self.last_sensed;
        let ranges = [
            Some((cursor.map_or(Unbounded, Excluded), Unbounded)),
            cursor.map(|id| (Unbounded, Included(id))),
        ];
        for range in ranges.into_iter().flatten() {
            for (&id, agent) in self.agents.range_mut(range) {
                let radius = if agent.active {
                    policy.sleep
                } else {
                    policy.wake
                };
                let Some((origin, near)) = world
                    .position(id)
                    .and_then(|pos| proximity(pos, observers, radius, policy.near))
                else {
                    if agent.active {
                        agent.interrupt(id, world);
                        agent.active = false;
                        agent.focus = None;
                        agent.waited = 0;
                        report.slept += 1;
                    }
                    continue;
                };
                report.active += 1;
                if !agent.active {
                    agent.active = true;
                    report.woke += 1;
                }

                if report.sensed < budget.max_senses {
                    let mut senses = Senses {
                        npc: id,
                        origin,
                        best: None,
                    };
                    world.sense(id, &mut senses);
                    agent.focus = senses.best;
                    agent.sample_age = 0;
                    self.last_sensed = Some(id);
                    report.sensed += 1;
                } else if agent.sample_age >= policy.max_sample_age {
                    agent.focus = None;
                } else {
                    agent.sample_age += 1;
                }

                if near || agent.focus.is_some() {
                    agent.cooldown = 0;
                }
                if agent.cooldown > 0 {
                    agent.cooldown -= 1;
                    continue;
                }

                // A focus buys two steps of priority and proximity one. Each
                // deferred step earns one, so new arrivals cannot monopolize AI.
                let bonus = 2 * u64::from(agent.focus.is_some()) + u64::from(near);
                let priority = agent.waited.saturating_add(bonus);
                self.ready.push((Reverse(priority), id));
                agent.waited = agent.waited.saturating_add(1);
            }
        }

        // Partition in linear time. Only the potentially affordable prefix
        // needs sorting; a short traversal may leave budget for another NPC.
        let count = if budget.steps_per_tick == 0 {
            0
        } else {
            self.ready.len().min(budget.max_ticks).min(budget.max_steps)
        };
        if count > 0 && count < self.ready.len() {
            self.ready.select_nth_unstable(count);
        }
        self.ready[..count].sort_unstable();
        for &(_, id) in &self.ready[..count] {
            let limit = budget.steps_per_tick.min(budget.max_steps - report.steps);
            if limit == 0 {
                break;
            }
            let agent = self.agents.get_mut(&id).expect("ready NPC is registered");
            let status = agent.advance(id, world, limit, &mut report);
            match status {
                None => report.unfinished += 1,
                Some(BtStatus::Running) => report.running += 1,
                Some(BtStatus::Success) => report.succeeded += 1,
                Some(BtStatus::Failure) => report.failed += 1,
            }
            if matches!(status, Some(BtStatus::Success | BtStatus::Failure)) {
                agent.cooldown = policy.idle_period - 1;
            }
        }
        report.deferred = self.ready.len() - report.ticks;
        report
    }
}

fn proximity(
    position: [f32; 3],
    observers: &[[f32; 3]],
    radius: f32,
    near: f32,
) -> Option<([f32; 3], bool)> {
    // Invalid pairs cannot satisfy a finite radius. Empty observer sets sleep.
    let closest = observers
        .iter()
        .map(|&p| distance_squared(position, p))
        .fold(f64::INFINITY, f64::min);
    (closest <= f64::from(radius).powi(2)).then_some((position, closest <= f64::from(near).powi(2)))
}

#[cfg(test)]
mod tests;
