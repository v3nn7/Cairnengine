use super::*;
use cairn_components::comp_blocks::{BlocksComponent, Stack};
use cairn_components::comp_health::HealthComponent;
use cairn_scene::scene::{CameraComponent, RigidbodyComponent};

fn block(op: Op, args: impl IntoIterator<Item = Arg>) -> Block {
    Block::new(op).with(args)
}
fn var(name: &str) -> Arg {
    block(Op::Variable, [name.into()]).into()
}
fn set(name: &str, value: impl Into<Arg>) -> Block {
    block(Op::SetVariable, [name.into(), value.into()])
}
fn add(name: &str, value: f64) -> Block {
    block(Op::ChangeVariable, [name.into(), value.into()])
}
struct Game {
    scene: Scene,
    play: BlockPlay,
    keys: HashSet<String>,
    player: Option<u64>,
    said: Vec<String>,
}
impl Game {
    fn new() -> Self {
        let mut scene = Scene::default_demo();
        scene.entities.clear();
        Self {
            scene,
            play: BlockPlay::default(),
            keys: HashSet::new(),
            player: None,
            said: Vec::new(),
        }
    }
    fn cube(&mut self, name: &str, at: Vec3, stacks: Vec<Vec<Block>>) -> u64 {
        let id = self.scene.add_cube(name, at);
        let stacks = stacks.into_iter().map(|blocks| Stack {
            at: [0.0; 2],
            blocks,
        });
        self.entity(id).blocks = Some(BlocksComponent {
            enabled: true,
            stacks: stacks.collect(),
        });
        id
    }
    fn entity(&mut self, id: u64) -> &mut Entity {
        self.scene.entities.iter_mut().find(|e| e.id == id).unwrap()
    }
    fn ticks(&mut self, n: u32) -> BlockEffects {
        let mut last = BlockEffects::default();
        for _ in 0..n {
            let input = PlayInput {
                dt: 1.0 / 60.0,
                ..Default::default()
            };
            last = self
                .play
                .step(&mut self.scene, self.player, &input, &self.keys);
            self.said.extend(last.said.iter().cloned());
        }
        last
    }
    fn var(&self, name: &str) -> f64 {
        self.play.variable(name).map_or(0.0, Value::num)
    }
}

#[test]
fn loops_yield_every_round_at_any_frame_rate() {
    for hz in [30.0, 60.0, 144.0] {
        let mut g = Game::new();
        let step = block(Op::ChangeAxis, ["x".into(), 0.1.into()]);
        let id = g.cube(
            "Runner",
            Vec3::ZERO,
            vec![vec![
                Block::new(Op::WhenStart),
                block(Op::Repeat, [30.0.into()]).body(vec![step]),
                set("done", 1.0),
            ]],
        );
        let input = PlayInput {
            dt: 1.0 / hz,
            ..Default::default()
        };
        // A quarter of a second is 15 rounds.
        for _ in 0..(hz / 4.0) as u32 {
            g.play.step(&mut g.scene, None, &input, &g.keys);
        }
        let x = g.entity(id).position.x;
        assert!((x - 1.5).abs() < 0.21, "{hz} Hz moved {x}");
        assert_eq!(g.var("done"), 0.0);
        for _ in 0..hz as u32 {
            g.play.step(&mut g.scene, None, &input, &g.keys);
        }
        assert!((g.entity(id).position.x - 3.0).abs() < 1e-4);
        assert_eq!(g.var("done"), 1.0);
    }
}

#[test]
fn control_flow_waits_and_nested_values() {
    let mut g = Game::new();
    let big = block(Op::Greater, [var("n"), 2.0.into()]);
    g.cube(
        "Logic",
        Vec3::ZERO,
        vec![vec![
            Block::new(Op::WhenStart),
            block(Op::RepeatUntil, [big.clone().into()]).body(vec![add("n", 1.0)]),
            block(Op::IfElse, [block(Op::Not, [big.into()]).into()]).body(vec![set("branch", 1.0)]),
            block(Op::Wait, [0.5.into()]),
            block(
                Op::Say,
                [block(Op::Join, ["n is ".into(), var("n")]).into()],
            ),
            block(Op::Stop, ["this script".into()]),
            set("never", 1.0),
        ]],
    );
    g.ticks(20);
    assert_eq!((g.var("n"), g.var("branch")), (3.0, 0.0));
    assert!(g.said.is_empty());
    g.ticks(30);
    assert_eq!(g.said, ["Logic: n is 3"]);
    assert_eq!(g.var("never"), 0.0);
}

#[test]
fn keys_messages_and_waiting_for_receivers() {
    let mut g = Game::new();
    g.cube(
        "Sender",
        Vec3::ZERO,
        vec![vec![
            block(Op::WhenKey, ["K".into()]),
            block(Op::BroadcastWait, ["go".into()]),
            set("after", var("worked")),
        ]],
    );
    g.cube(
        "Worker",
        Vec3::ZERO,
        vec![vec![
            block(Op::WhenMessage, ["GO".into()]),
            block(Op::Wait, [0.2.into()]),
            add("worked", 1.0),
        ]],
    );
    g.ticks(30);
    assert_eq!(g.var("worked"), 0.0);
    g.keys.insert("K".into());
    g.ticks(5);
    assert_eq!((g.var("worked"), g.var("after")), (0.0, 0.0));
    g.ticks(15);
    assert_eq!((g.var("worked"), g.var("after")), (1.0, 1.0));
}

#[test]
fn touch_hat_fires_on_contact_and_objects_can_be_deleted() {
    let mut g = Game::new();
    let player = g.scene.add_empty("Main Camera", None);
    g.entity(player).position = Vec3::new(5.0, 1.7, 0.0);
    g.entity(player).camera_component = Some(CameraComponent::default());
    g.entity(player).health = Some(HealthComponent::new(100.0));
    g.player = Some(player);
    g.cube(
        "Coin",
        Vec3::Y,
        vec![vec![
            block(Op::WhenTouch, ["player".into()]),
            add("score", 1.0),
            block(Op::ChangeHealth, ["player".into(), (-25.0).into()]),
            Block::new(Op::Delete),
        ]],
    );
    g.ticks(3);
    assert_eq!(g.var("score"), 0.0);
    g.entity(player).position.x = 0.7;
    g.ticks(5);
    assert_eq!(g.var("score"), 1.0);
    assert_eq!(g.entity(player).health.as_ref().unwrap().hp, 75.0);
    assert_eq!(g.scene.entities.len(), 1);
}

#[test]
fn clones_run_their_own_hat_and_are_capped() {
    let mut g = Game::new();
    let id = g.cube(
        "Bullet",
        Vec3::ZERO,
        vec![
            vec![
                Block::new(Op::WhenStart),
                add("starts", 1.0),
                Block::new(Op::Clone),
            ],
            vec![
                Block::new(Op::WhenClone),
                block(Op::ChangeAxis, ["y".into(), 2.0.into()]),
                block(Op::SetSize, [50.0.into()]),
                block(Op::Wait, [0.1.into()]),
                Block::new(Op::Delete),
            ],
        ],
    );
    g.ticks(3);
    assert_eq!((g.scene.entities.len(), g.var("starts")), (2, 1.0));
    let copy = g.scene.entities.iter().find(|e| e.id != id).unwrap();
    assert_eq!((copy.position.y, copy.scale.x), (2.0, 0.5));
    assert_eq!(copy.name, "Bullet");
    assert_eq!(g.entity(id).scale.x, 1.0);
    g.ticks(12);
    assert_eq!(g.scene.entities.len(), 1);

    let mut g = Game::new();
    let forever = Block::new(Op::Forever).body(vec![Block::new(Op::Clone)]);
    g.cube(
        "Flood",
        Vec3::ZERO,
        vec![vec![Block::new(Op::WhenStart), forever]],
    );
    g.ticks(MAX_CLONES as u32 + 50);
    assert_eq!(g.scene.entities.len(), MAX_CLONES + 1);
}

#[test]
fn motion_glide_target_and_launch() {
    let mut g = Game::new();
    let target = g.scene.add_cube("Target", Vec3::new(10.0, 0.0, 0.0));
    g.entity(target).tag = "Goal".into();
    let id = g.cube(
        "Mover",
        Vec3::ZERO,
        vec![vec![
            Block::new(Op::WhenStart),
            block(Op::PointAt, ["goal".into()]),
            block(Op::Move, [2.0.into()]),
            block(Op::Glide, [0.5.into(), 2.0.into(), 4.0.into(), 0.0.into()]),
            block(Op::Push, [0.0.into(), 7.0.into(), 0.0.into()]),
        ]],
    );
    g.entity(id).rigidbody = Some(RigidbodyComponent::default());
    g.ticks(1);
    assert!((g.entity(id).position - Vec3::X * 2.0).length() < 1e-4);
    g.ticks(15);
    assert!((g.entity(id).position.y - 2.0).abs() < 0.2);
    let effects = g.ticks(15);
    assert!((g.entity(id).position.y - 4.0).abs() < 1e-4);
    assert_eq!(effects.launches, [(id, Vec3::Y * 7.0)]);
}

#[test]
fn bad_numbers_and_missing_targets_never_poison_the_scene() {
    let mut g = Game::new();
    let zero = block(Op::Divide, [1.0.into(), 0.0.into()]);
    let huge = block(Op::Multiply, [1e200.into(), 1e200.into()]);
    let id = g.cube(
        "Odd",
        Vec3::ONE,
        vec![vec![
            Block::new(Op::WhenStart),
            block(Op::SetAxis, ["x".into(), zero.into()]),
            block(Op::SetAxis, ["y".into(), huge.into()]),
            block(Op::ChangeAxis, ["z".into(), 1e30.into()]),
            block(Op::GoToTarget, ["nobody".into()]),
            block(Op::SetSize, ["text".into()]),
            set("random", block(Op::Random, [3.0.into(), 1.0.into()])),
        ]],
    );
    g.ticks(2);
    assert_eq!(g.entity(id).position, Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(g.entity(id).scale, Vec3::splat(0.01));
    assert!((1.0..=3.0).contains(&g.var("random")));
    // Straight-line work is bounded, so a tick always ends.
    let lines = vec![add("lines", 1.0); MAX_BLOCKS as usize + 10];
    let stack = std::iter::once(Block::new(Op::WhenStart))
        .chain(lines)
        .collect();
    g.cube("Long", Vec3::ZERO, vec![stack]);
    g.ticks(1);
    assert_eq!(g.var("lines"), f64::from(MAX_BLOCKS));
}

#[test]
fn stop_everything_ends_scripts_that_already_ran() {
    let mut g = Game::new();
    let count = Block::new(Op::Forever).body(vec![add("count", 1.0)]);
    g.cube(
        "Counter",
        Vec3::ZERO,
        vec![vec![Block::new(Op::WhenStart), count]],
    );
    let stop = block(Op::Stop, ["everything".into()]);
    let hats = vec![vec![
        Block::new(Op::WhenStart),
        block(Op::Wait, [0.1.into()]),
        stop,
    ]];
    g.cube("Stopper", Vec3::ZERO, hats);
    g.ticks(20);
    let count = g.var("count");
    assert!(count > 0.0);
    g.ticks(20);
    assert_eq!(g.var("count"), count);
}
