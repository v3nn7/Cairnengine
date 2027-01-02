use super::*;
use rimgui::{Cond, WindowFlags, build_builtin_font_atlas};

/// Drives the real widget with pointer events. Needs no window or GPU.
struct Bench {
    ctx: Context,
    editor: BlockEditor,
    blocks: BlocksComponent,
    edits: usize,
    canvas: Vec2,
}
impl Bench {
    fn new(stacks: Vec<Stack>) -> Self {
        let mut ctx = Context::new();
        build_builtin_font_atlas(&mut ctx.fonts, 1);
        ctx.io.display_size = Vec2::new(1200.0, 700.0);
        ctx.add_focus_event(true);
        let mut bench = Self {
            ctx,
            editor: BlockEditor::default(),
            blocks: BlocksComponent {
                stacks,
                ..Default::default()
            },
            edits: 0,
            canvas: Vec2::ZERO,
        };
        bench.frame();
        bench.frame();
        bench
    }
    fn frame(&mut self) {
        let ctx = &mut self.ctx;
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(ctx.io.display_size, Cond::ALWAYS);
        let flags = WindowFlags::NO_DECORATION | WindowFlags::NO_MOVE;
        assert!(ctx.begin_ex("Blocks", None, flags));
        let names = ["Door".to_owned()];
        let next = self.editor.show(ctx, 1, &self.blocks, &names);
        self.canvas = ctx.get_item_rect_min();
        ctx.end();
        assert!(ctx.render().valid);
        if let Some(next) = next {
            self.blocks = next;
            self.edits += 1;
        }
    }
    fn mouse(&mut self, at: Vec2, button: Option<(MouseButton, bool)>) {
        self.ctx.add_mouse_pos_event(at.x, at.y);
        if let Some((button, down)) = button {
            self.ctx.add_mouse_button_event(button, down);
        }
        self.frame();
    }
    fn click(&mut self, at: Vec2) {
        self.mouse(at, None);
        self.mouse(at, Some((MouseButton::Left, true)));
        self.mouse(at, Some((MouseButton::Left, false)));
        self.frame();
    }
    fn drag(&mut self, from: Vec2, to: Vec2) {
        self.mouse(from, None);
        self.mouse(from, Some((MouseButton::Left, true)));
        self.mouse((from + to) * 0.5, None);
        self.mouse(to, None);
        self.mouse(to, None);
        self.mouse(to, Some((MouseButton::Left, false)));
        self.frame();
    }
    /// Screen position of canvas coordinates.
    fn board(&self, x: f32, y: f32) -> Vec2 {
        self.canvas + Vec2::new(CATEGORIES + PALETTE + x, y) + self.editor.pan
    }
    fn zone(&self, wanted: impl Fn(&Zone) -> bool) -> Rect {
        let mut scene = Scene::new(&self.ctx.fonts);
        for (i, s) in self.blocks.stacks.iter().enumerate() {
            scene.stack(&s.blocks, self.board(s.at[0], s.at[1]), Some(i));
        }
        scene.zones.into_iter().find(|(_, z)| wanted(z)).unwrap().0
    }
    fn slot(&self, path: Path, i: usize) -> Vec2 {
        let same = |z: &Zone| matches!(z, Zone::Slot(p, n, _) if *p == path && *n == i);
        self.zone(same).center()
    }
    /// A point of the block outside its slots.
    fn handle(&self, path: Path) -> Vec2 {
        self.zone(|z| matches!(z, Zone::Block(p) if *p == path)).min + Vec2::new(5.0, 9.0)
    }
    /// Center of a palette block after opening its category.
    fn palette(&mut self, op: Op) -> Vec2 {
        let category = op.spec().category;
        let index = Category::ALL.iter().position(|c| *c == category).unwrap();
        self.editor.category = index;
        self.editor.scroll = 0.0;
        self.frame();
        let scene = Scene::new(&self.ctx.fonts);
        let mut y = SHELF_TOP / SHELF;
        for &other in Op::ALL.iter().filter(|o| o.spec().category == category) {
            if other == op {
                break;
            }
            y += scene.size(&Block::new(other)).y + SHELF_GAP;
        }
        let hat = if op.spec().shape == Shape::Hat {
            skin::HAT
        } else {
            0.0
        };
        let at = Vec2::new(SHELF_X / SHELF + 5.0, y + 9.0 + hat) * SHELF;
        self.canvas + Vec2::new(CATEGORIES, 0.0) + at
    }
    fn ops(&self, stack: usize) -> Vec<Op> {
        self.blocks.stacks[stack]
            .blocks
            .iter()
            .map(|b| b.op)
            .collect()
    }
}
fn stack(at: [f32; 2], ops: &[Op]) -> Stack {
    Stack {
        at,
        blocks: ops.iter().map(|&op| Block::new(op)).collect(),
    }
}

#[test]
fn builds_a_script_from_the_palette_by_dragging() {
    let mut b = Bench::new(vec![]);
    let from = b.palette(Op::WhenStart);
    let to = b.board(20.0, 20.0);
    b.drag(from, to);
    assert_eq!(b.ops(0), [Op::WhenStart]);
    // Drop near the lower edge of the hat; it snaps.
    let from = b.palette(Op::Forever);
    let below = {
        let r = b.zone(|z| matches!(z, Zone::Block(p) if *p == Path::root(0, 0)));
        Vec2::new(r.min.x, r.max.y) + Vec2::new(12.0, 16.0)
    };
    b.drag(from, below);
    assert_eq!(b.ops(0), [Op::WhenStart, Op::Forever]);
    let from = b.palette(Op::Turn);
    let inside = b.handle(Path::root(0, 1)) + Vec2::new(20.0, 34.0);
    b.drag(from, inside);
    assert_eq!(b.blocks.stacks.len(), 1);
    assert_eq!(b.blocks.stacks[0].blocks[1].body[0].op, Op::Turn);
    assert_eq!(b.edits, 3, "one edit per drag");
}

#[test]
fn dragging_out_detaches_the_tail_and_the_palette_deletes() {
    let mut b = Bench::new(vec![stack([0.0; 2], &[Op::WhenStart, Op::Show, Op::Hide])]);
    let from = b.handle(Path::root(0, 1));
    let to = b.board(300.0, 300.0);
    b.drag(from, to);
    assert_eq!(b.ops(0), [Op::WhenStart]);
    assert_eq!(b.ops(1), [Op::Show, Op::Hide]);
    let from = b.handle(Path::root(1, 0));
    let to = b.canvas + Vec2::new(200.0, 300.0);
    b.drag(from, to);
    assert_eq!(b.blocks.stacks.len(), 1);
}

#[test]
fn slots_take_typed_numbers_menus_and_blocks() {
    let mut b = Bench::new(vec![stack([0.0; 2], &[Op::WhenKey, Op::ChangeAxis])]);
    let axis = Path::root(0, 1);
    b.click(b.slot(axis.clone(), 1));
    assert!(b.editor.edit.is_some());
    for ch in "2.5".chars() {
        b.ctx.add_input_character(ch);
    }
    b.frame();
    b.ctx.add_key_event(Key::Enter, true);
    b.frame();
    b.ctx.add_key_event(Key::Enter, false);
    b.frame();
    assert_eq!(b.blocks.stacks[0].blocks[1].args[1], Arg::Num(2.5));

    b.click(b.slot(axis.clone(), 0));
    assert!(b.editor.pick.is_some());
    // The second option is y.
    b.frame();
    let at = b.ctx.io.mouse_pos + Vec2::new(20.0, 40.0);
    b.click(at);
    assert_eq!(b.blocks.stacks[0].blocks[1].args[0], Arg::from("y"));

    let from = b.palette(Op::Random);
    let to = b.slot(axis, 1);
    b.drag(from, to);
    let Arg::Block(inner) = &b.blocks.stacks[0].blocks[1].args[1] else {
        panic!("{:?}", b.blocks);
    };
    assert_eq!(inner.op, Op::Random);
}

#[test]
fn a_click_or_escape_changes_nothing() {
    let start = vec![stack([0.0; 2], &[Op::WhenStart, Op::Show])];
    let mut b = Bench::new(start.clone());
    b.click(b.handle(Path::root(0, 1)));
    let from = b.handle(Path::root(0, 1));
    let away = b.board(400.0, 300.0);
    b.mouse(from, Some((MouseButton::Left, true)));
    b.mouse(away, None);
    b.mouse(away, None);
    assert!(matches!(b.editor.gesture, Gesture::Drag { .. }));
    b.ctx.add_key_event(Key::Escape, true);
    b.frame();
    b.mouse(away, Some((MouseButton::Left, false)));
    assert_eq!((b.blocks.stacks.clone(), b.edits), (start, 0));
}

#[test]
fn clicks_search_and_shortcuts_build_without_dragging() {
    let mut b = Bench::new(vec![]);
    for op in [Op::WhenStart, Op::Forever] {
        let at = b.palette(op);
        b.click(at);
    }
    // The search looks through every category.
    b.editor.search = "turn degrees".into();
    assert_eq!(b.editor.shelf_ops(), [Op::Turn]);
    b.frame();
    b.click(b.canvas + Vec2::new(CATEGORIES + SHELF_X + 5.0, SHELF_TOP + 9.0));
    assert_eq!(b.ops(0), [Op::WhenStart, Op::Forever]);
    assert_eq!(b.blocks.stacks[0].blocks[1].body[0].op, Op::Turn);

    let forever = b.handle(Path::root(0, 1));
    b.click(forever);
    let key = |b: &mut Bench, key: Key, ctrl: bool| {
        b.ctx.io.key_ctrl = ctrl;
        b.ctx.add_key_event(key, true);
        b.frame();
        b.ctx.add_key_event(key, false);
        b.frame();
        b.ctx.io.key_ctrl = false;
    };
    key(&mut b, Key::C, true);
    let free = b.board(300.0, 250.0);
    b.mouse(free, None);
    key(&mut b, Key::V, true);
    assert_eq!(b.ops(1), [Op::Forever]);
    key(&mut b, Key::Delete, false);
    assert_eq!(b.blocks.stacks.len(), 1);
    // The clipboard also works on another object.
    b.editor.owner = Some(99);
    b.frame();
    key(&mut b, Key::V, true);
    assert_eq!(b.blocks.stacks[1].blocks[0].body[0].op, Op::Turn);
}

#[test]
fn zoom_keeps_the_pointer_and_dragging_exact() {
    let mut b = Bench::new(vec![stack([40.0, 60.0], &[Op::WhenStart, Op::Show])]);
    let corner = b.canvas + Vec2::new(CATEGORIES + PALETTE, 0.0);
    let at = b.board(200.0, 200.0);
    b.mouse(at, None);
    let before = (at - corner) - b.editor.pan;
    b.ctx.io.key_ctrl = true;
    b.ctx.add_mouse_wheel_event(0.0, -3.0);
    b.frame();
    b.ctx.io.key_ctrl = false;
    let z = b.editor.zoom;
    assert!(z < 0.8);
    let after = (at - corner) * (1.0 / z) - b.editor.pan;
    assert!((after - before).length_sqr() < 0.01);
    let screen = |p: Vec2| corner + (p - corner) * z;
    let from = screen(b.handle(Path::root(0, 1)));
    let to = from + Vec2::new(100.0, 150.0) * z;
    b.drag(from, to);
    let moved = b.blocks.stacks[1].at;
    let hat = Scene::new(&b.ctx.fonts).size(&Block::new(Op::WhenStart)).y;
    assert!(
        (moved[0] - 140.0).abs() < 1.0 && (moved[1] - 210.0 - hat).abs() < 1.0,
        "{moved:?}"
    );
}
