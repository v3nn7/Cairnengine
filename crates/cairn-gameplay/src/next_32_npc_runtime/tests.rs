use super::*;
use crate::behavior_tree::BtNode;

const EYES: &[[f32; 3]] = &[[0.0; 3]];
const POLICY: NpcPolicy = NpcPolicy {
    near: 2.0,
    wake: 5.0,
    sleep: 7.0,
    idle_period: 3,
    max_sample_age: 1,
};
const FULL: TickBudget = TickBudget {
    max_senses: 16,
    max_ticks: 16,
    max_steps: 64,
    steps_per_tick: 16,
};

#[derive(Default)]
struct World {
    positions: BTreeMap<u64, [f32; 3]>,
    signals: BTreeMap<u64, Vec<Interest>>,
    sensed: Vec<u64>,
    conditions: Vec<u64>,
    actions: Vec<(u64, String)>,
    cancelled: Vec<(u64, String)>,
}

impl NpcWorld for World {
    fn position(&self, id: u64) -> Option<[f32; 3]> {
        self.positions.get(&id).copied()
    }

    fn sense(&mut self, id: u64, senses: &mut Senses) {
        self.sensed.push(id);
        if let Some(signals) = self.signals.get(&id) {
            for s in signals {
                senses.offer(s.source, s.position, s.strength);
            }
        }
    }

    fn condition(&mut self, id: u64, focus: Option<&Interest>, name: &str) -> bool {
        self.conditions.push(id);
        match name {
            "focus" => focus.is_some(),
            "ready" => true,
            _ => false,
        }
    }

    fn action(&mut self, id: u64, focus: Option<&Interest>, name: &str) -> BtStatus {
        self.actions.push((id, name.into()));
        match name {
            "walk" => BtStatus::Running,
            "inspect" => {
                assert!(focus.is_some());
                BtStatus::Success
            }
            _ => BtStatus::Success,
        }
    }

    fn cancel(&mut self, id: u64, name: &str) {
        self.cancelled.push((id, name.into()));
    }
}

fn setup<'tree>(tree: &'tree BehaviorTree, ids: &[u64]) -> (NpcRuntime<'tree>, World) {
    let mut runtime = NpcRuntime::new(POLICY).unwrap();
    let mut world = World::default();
    for &id in ids {
        assert!(runtime.register(id, tree));
        world.positions.insert(id, [0.0; 3]);
    }
    (runtime, world)
}

fn signal(source: Option<u64>, x: f32, strength: f32) -> Interest {
    Interest {
        source,
        position: [x, 0.0, 0.0],
        strength,
    }
}

#[test]
fn exact_limits_resume_independent_cursors_including_parent_steps() {
    let tree = BehaviorTree::new(BtNode::sequence(vec![
        BtNode::action("prepare"),
        BtNode::action("finish"),
    ]));
    let (mut runtime, mut world) = setup(&tree, &[2, 1]);
    let budget = TickBudget {
        max_steps: 3,
        steps_per_tick: 2,
        ..FULL
    };
    let first = runtime.tick(EYES, budget, &mut world);
    assert_eq!((first.ticks, first.steps, first.unfinished), (2, 3, 2));
    assert_eq!(world.actions, [(1, "prepare".into())]);
    assert!(!runtime.register(1, &tree));
    let second = runtime.tick(EYES, budget, &mut world);
    assert_eq!(
        (second.succeeded, second.unfinished, second.steps),
        (1, 1, 3)
    );
    assert!(runtime.remove(1, &mut world));
    let third = runtime.tick(EYES, FULL, &mut world);
    assert_eq!((third.steps, third.succeeded), (2, 1));
    assert_eq!(
        world.actions,
        [
            (1, "prepare".into()),
            (1, "finish".into()),
            (2, "prepare".into()),
            (2, "finish".into()),
        ]
    );
    assert_eq!(tree.tick_count(), 0);
}

#[test]
fn zero_limits_pause_traversal_and_partial_budget_is_reused() {
    let tree = BehaviorTree::new(BtNode::action("walk"));
    let (mut runtime, mut world) = setup(&tree, &[3, 1, 2]);
    for budget in [
        TickBudget {
            max_ticks: 0,
            ..FULL
        },
        TickBudget {
            max_steps: 0,
            ..FULL
        },
        TickBudget {
            steps_per_tick: 0,
            ..FULL
        },
    ] {
        let r = runtime.tick(EYES, budget, &mut world);
        assert_eq!((r.ticks, r.steps, r.deferred), (0, 0, 3));
    }
    assert!(world.actions.is_empty());
    let r = runtime.tick(
        EYES,
        TickBudget {
            max_steps: 2,
            ..FULL
        },
        &mut world,
    );
    assert_eq!((r.running, r.steps, r.deferred), (2, 2, 1));
    let r = runtime.tick(
        EYES,
        TickBudget {
            max_ticks: 1,
            ..FULL
        },
        &mut world,
    );
    assert_eq!((r.running, r.steps, r.deferred), (1, 1, 2));
    assert_eq!(
        world.actions,
        [(1, "walk".into()), (2, "walk".into()), (3, "walk".into())]
    );
}

#[test]
fn sleep_interrupt_and_despawn_cancel_once_and_restart_from_root() {
    let tree = BehaviorTree::new(BtNode::sequence(vec![
        BtNode::condition("ready"),
        BtNode::action("walk"),
    ]));
    let (mut runtime, mut world) = setup(&tree, &[1]);
    world.signals.insert(1, vec![signal(None, 1.0, 0.4)]);
    assert_eq!(runtime.tick(EYES, FULL, &mut world).running, 1);
    assert_eq!(runtime.tick(EYES, FULL, &mut world).steps, 1);
    assert_eq!(world.conditions, [1]);
    assert!(runtime.interest(1).is_some());
    assert_eq!(
        runtime.tick(&[], TickBudget::default(), &mut world).slept,
        1
    );
    assert_eq!(runtime.tick(&[], FULL, &mut world).slept, 0);
    assert!(runtime.interest(1).is_none());
    assert_eq!(world.cancelled.len(), 1);
    assert_eq!(runtime.tick(EYES, FULL, &mut world).woke, 1);
    assert!(runtime.interrupt(1, &mut world));
    assert!(runtime.interrupt(1, &mut world));
    assert_eq!(world.cancelled.len(), 2);
    runtime.tick(EYES, FULL, &mut world);
    assert!(runtime.remove(1, &mut world));
    assert!(!runtime.remove(1, &mut world));
    assert_eq!(world.conditions, [1, 1, 1]);
    assert_eq!(world.cancelled, vec![(1, String::from("walk")); 3]);
    assert_eq!(runtime.tick(EYES, FULL, &mut world), TickReport::default());
}

#[test]
fn nearest_valid_observer_controls_hysteresis_and_idle_rate() {
    let tree = BehaviorTree::new(BtNode::action("idle"));
    let (mut runtime, mut world) = setup(&tree, &[1]);
    let eyes = &[[100.0; 3], [f32::NAN; 3], [0.0; 3]];
    world.positions.insert(1, [0.0, 3.0, 4.0]);
    assert_eq!(runtime.tick(eyes, FULL, &mut world).woke, 1);
    world.positions.insert(1, [7.0, 0.0, 0.0]);
    for _ in 0..2 {
        let r = runtime.tick(eyes, FULL, &mut world);
        assert_eq!((r.active, r.ticks, r.deferred), (1, 0, 0));
    }
    assert_eq!(runtime.tick(eyes, FULL, &mut world).ticks, 1);
    world.positions.insert(1, [2.0, 0.0, 0.0]);
    assert_eq!(runtime.tick(eyes, FULL, &mut world).ticks, 1);
    world.positions.insert(1, [7.1, 0.0, 0.0]);
    assert_eq!(runtime.tick(eyes, FULL, &mut world).slept, 1);
    world.positions.insert(1, [6.0, 0.0, 0.0]);
    assert_eq!(runtime.tick(eyes, FULL, &mut world).sensed, 0);
    assert!(!runtime.is_active(1));
    world.positions.insert(1, [f32::INFINITY; 3]);
    assert_eq!(runtime.tick(eyes, FULL, &mut world).active, 0);
    world.positions.remove(&1);
    assert_eq!(runtime.tick(eyes, FULL, &mut world).active, 0);
}

#[test]
fn perception_promotes_background_work_and_expires_without_fresh_samples() {
    let tree = BehaviorTree::new(BtNode::sequence(vec![
        BtNode::condition("focus"),
        BtNode::action("inspect"),
    ]));
    let (mut runtime, mut world) = setup(&tree, &[1]);
    world.positions.insert(1, [4.0, 0.0, 0.0]);
    assert_eq!(runtime.tick(EYES, FULL, &mut world).failed, 1);
    let best = signal(Some(2), 5.0, 0.8);
    world.signals.insert(
        1,
        vec![
            signal(Some(1), 4.0, 1.0), // self
            signal(None, f32::NAN, 1.0),
            signal(None, 4.0, f32::INFINITY),
            signal(None, 4.0, 0.0),
            signal(Some(4), 4.0, 0.7),
            signal(Some(5), 3.0, 0.8),
            signal(Some(3), 8.0, 0.8),
            best,
        ],
    );
    for _ in 0..2 {
        assert_eq!(runtime.tick(EYES, FULL, &mut world).succeeded, 1);
        assert_eq!(runtime.interest(1), Some(&best));
        world.signals.get_mut(&1).unwrap().reverse();
    }
    let blind = TickBudget {
        max_senses: 0,
        ..FULL
    };
    assert_eq!(runtime.tick(EYES, blind, &mut world).succeeded, 1);
    assert_eq!(runtime.tick(EYES, blind, &mut world).ticks, 0);
    assert_eq!(runtime.interest(1), None);
    world.signals.insert(1, vec![signal(None, 3.0, 2.0)]);
    assert_eq!(runtime.tick(EYES, FULL, &mut world).succeeded, 1);
    assert_eq!(runtime.interest(1), Some(&signal(None, 3.0, 1.0)));
    world.signals.clear();
    runtime.tick(EYES, FULL, &mut world);
    assert_eq!(runtime.interest(1), None);
}

#[test]
fn sensing_rotates_after_despawn_and_does_not_spend_tree_budget() {
    let tree = BehaviorTree::new(BtNode::action("idle"));
    let (mut runtime, mut world) = setup(&tree, &[5, 1, 4, 2, 3]);
    world.positions.insert(2, [10.0; 3]);
    let budget = TickBudget {
        max_senses: 2,
        ..TickBudget::default()
    };
    assert_eq!(runtime.tick(EYES, budget, &mut world).sensed, 2);
    runtime.remove(3, &mut world);
    runtime.tick(EYES, budget, &mut world);
    runtime.tick(EYES, budget, &mut world);
    assert_eq!(world.sensed, [1, 3, 4, 5, 1, 4]);
    assert!(world.actions.is_empty());
}

#[test]
fn age_bounds_priority_and_order_is_independent_of_registration() {
    let tree = BehaviorTree::new(BtNode::action("walk"));
    let run = |ids: &[u64]| {
        let (mut runtime, mut world) = setup(&tree, ids);
        world.positions.insert(2, [4.0, 0.0, 0.0]); // background
        world.positions.insert(3, [4.0, 0.0, 0.0]); // focused
        world.signals.insert(3, vec![signal(None, 4.0, 0.9)]);
        for _ in 0..16 {
            let r = runtime.tick(
                EYES,
                TickBudget {
                    max_ticks: 1,
                    ..FULL
                },
                &mut world,
            );
            assert_eq!((r.ticks, r.steps, r.deferred), (1, 1, 2));
        }
        world
            .actions
            .into_iter()
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    };
    let order = run(&[1, 2, 3]);
    assert_eq!(order, run(&[3, 2, 1]));
    assert_eq!(order[0], 3);
    for window in order.windows(6) {
        assert!((1..=3).all(|id| window.contains(&id)));
    }
}

#[test]
fn reject_invalid_policy_and_avoid_distance_overflow() {
    for p in [
        NpcPolicy {
            near: f32::NAN,
            ..POLICY
        },
        NpcPolicy {
            near: -0.1,
            ..POLICY
        },
        NpcPolicy {
            wake: 1.0,
            ..POLICY
        },
        NpcPolicy {
            sleep: 4.0,
            ..POLICY
        },
        NpcPolicy {
            sleep: f32::INFINITY,
            ..POLICY
        },
        NpcPolicy {
            idle_period: 0,
            ..POLICY
        },
    ] {
        assert!(NpcRuntime::<u64>::new(p).is_none());
    }
    assert_eq!(
        proximity([f32::MAX; 3], &[[-f32::MAX; 3]], f32::MAX, 1.0),
        None
    );
}
