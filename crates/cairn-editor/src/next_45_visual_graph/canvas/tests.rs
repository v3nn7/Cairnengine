use super::super::tests::fixture;
use super::*;
use rimgui::{Cond, WindowFlags, build_builtin_font_atlas};

/// Exercise the actual widget, including mouse capture and the current rimgui
/// draw list. No OS window, wgpu device or game loop required.
struct Editor {
    graph: VisualGraph,
    ctx: Context,
    origin: Vec2,
}

impl Editor {
    fn new() -> Self {
        let mut ctx = Context::new();
        build_builtin_font_atlas(&mut ctx.fonts, 1);
        ctx.io.display_size = Vec2::new(1050.0, 640.0);
        let mut editor = Self {
            graph: fixture(),
            ctx,
            origin: Vec2::ZERO,
        };
        editor.frame();
        editor.frame();
        editor
    }

    fn frame(&mut self) -> bool {
        let ctx = &mut self.ctx;
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(ctx.io.display_size, Cond::ALWAYS);
        assert!(ctx.begin_ex(
            "Graph",
            None,
            WindowFlags::NO_DECORATION | WindowFlags::NO_MOVE
        ));
        let changed = self.graph.show(ctx);
        self.origin = ctx.get_item_rect_min() + self.graph.canvas.pan;
        ctx.end();
        let data = ctx.render();
        assert!(data.valid && !data.vertices.is_empty());
        changed
    }

    fn mouse(&mut self, at: Vec2, event: Option<(MouseButton, bool)>) -> bool {
        let p = self.origin + at;
        self.ctx.add_mouse_pos_event(p.x, p.y);
        if let Some((button, down)) = event {
            self.ctx.add_mouse_button_event(button, down);
        }
        self.frame()
    }

    fn click(&mut self, p: Vec2) {
        self.mouse(p, Some((MouseButton::Left, true)));
        self.mouse(p, Some((MouseButton::Left, false)));
    }

    fn pin(&self, id: Id, key: Pin) -> Vec2 {
        self.graph
            .card(id)
            .pins
            .iter()
            .find(|p| p.pin == key)
            .unwrap()
            .at
    }
}

#[test]
fn pointer_selection_group_drag_box_and_pan_leave_the_asset_alone() {
    use MouseButton::*;
    let mut ui = Editor::new();
    let before = ui.graph.script().clone();
    let a = ui.graph.positions[&0];
    let b = ui.graph.positions[&1];
    let header = Vec2::new(40.0, 14.0);
    let delta = Vec2::new(18.0, 13.0);
    let origin = ui.origin;
    ui.click(a + header);
    assert_eq!(ui.graph.selection(), [0]);
    assert_eq!(ui.origin, origin, "inspector must not shift the canvas");
    ui.ctx.add_key_event(Key::LeftCtrl, true);
    ui.click(b + header);
    assert_eq!(ui.graph.selection(), [0, 1]);
    ui.ctx.add_key_event(Key::LeftCtrl, false);
    ui.mouse(a + header, Some((Left, true)));
    ui.mouse(a + header + delta, None);
    ui.mouse(a + header + delta, Some((Left, false)));
    assert_eq!(ui.graph.positions[&0], a + delta);
    assert_eq!(ui.graph.positions[&1], b + delta);
    ui.click(Vec2::new(12.0, 12.0));
    assert!(ui.graph.selection().is_empty());
    ui.mouse(Vec2::new(12.0, 12.0), Some((Left, true)));
    ui.mouse(Vec2::new(548.0, 158.0), Some((Left, false)));
    assert_eq!(ui.graph.selection(), [1, 0]);
    let start = Vec2::new(40.0, 400.0);
    ui.mouse(start, Some((Middle, true)));
    ui.mouse(start + delta, Some((Middle, false)));
    assert_eq!(ui.graph.canvas.pan, delta);
    assert_eq!(ui.graph.script(), &before);
    assert_eq!(ui.graph.revision(), 0);
}

#[test]
fn wire_preview_cancel_invalid_drop_and_release_use_real_pins() {
    use MouseButton::*;
    let mut ui = Editor::new();
    let socket = ui.pin(2, Pin::Socket(2, Port::A));
    let flow = ui.pin(4, Pin::Node(4));
    let float = ui.pin(1, Pin::Node(1));
    ui.mouse(socket, Some((Left, true)));
    ui.mouse(flow, None);
    assert!(matches!(
        ui.graph.canvas.drag,
        Some(Drag::Wire {
            hover: Some((_, Err(_))),
            ..
        })
    ));
    assert!(!ui.mouse(flow, Some((Left, false))));
    assert!(matches!(
        ui.graph.canvas.feedback,
        Some(EditError::Invalid(_))
    ));
    ui.mouse(socket, Some((Left, true)));
    assert!(!ui.mouse(Vec2::new(-50.0, -50.0), Some((Left, false))));
    ui.mouse(float, Some((Left, true)));
    ui.ctx.add_key_event(Key::Escape, true);
    ui.mouse(socket, None);
    ui.ctx.add_key_event(Key::Escape, false);
    assert!(!ui.mouse(socket, Some((Left, false))));
    assert_eq!(ui.graph.revision(), 0);
    assert!(!ui.mouse(float, Some((Left, true))));
    assert!(!ui.mouse(socket, None));
    assert!(ui.mouse(socket, Some((Left, false))));
    assert_eq!(ui.graph.script().execute().unwrap().logs, ["result: 6"]);
    let value = ui.pin(3, Pin::Socket(3, Port::Value));
    assert!(ui.mouse(value, Some((Right, true))));
    ui.mouse(value, Some((Right, false)));
    assert_eq!(ui.graph.script().execute().unwrap().logs, ["result"]);
}

#[test]
fn overlapping_cards_use_front_to_back_hit_testing() {
    let mut graph = fixture();
    graph.set_position(1, graph.positions[&0]).unwrap();
    let center = graph.positions[&0] + Vec2::new(90.0, 20.0);
    assert_eq!(graph.hit(center), Hit::Card(1));
    graph.press(center, Selection::Replace);
    assert_eq!(graph.selection(), [1]);
    graph.press(center, Selection::Toggle);
    assert!(graph.selection().is_empty());
}

#[test]
fn toolbar_builds_a_typed_script_from_an_empty_document() {
    let mut ui = Editor::new();
    ui.graph = VisualGraph::new(VisualScript::new());
    ui.frame();
    let row = [
        "+ Float",
        "+ Log",
        "+ Add",
        "+ Multiply",
        "+ Branch",
        "+ Set Y",
        "Set entry",
        "Delete",
    ];
    let button_pos = |name| {
        let mut p = ui.ctx.style.window_padding;
        p.y += ui.ctx.get_frame_height() * 0.5;
        for label in row {
            let width = ui.ctx.calc_text_size(label, false).x + 2.0 * ui.ctx.style.frame_padding.x;
            if label == name {
                return p + Vec2::new(width * 0.5, 0.0);
            }
            p.x = (p.x + width + 5.0).floor();
        }
        unreachable!()
    };
    let buttons = row.map(button_pos);
    let click = |ui: &mut Editor, i: usize| {
        ui.click(buttons[i] - ui.origin);
    };
    click(&mut ui, 0); // Float #0
    assert_eq!(ui.graph.selection(), [0]);
    click(&mut ui, 2); // Add #1
    click(&mut ui, 3); // Multiply #2
    click(&mut ui, 5); // Set Y #3
    click(&mut ui, 1); // Log #4
    assert_eq!(ui.graph.script().len(), 5);
    click(&mut ui, 5); // A log cannot supply Y.
    assert_eq!(ui.graph.script().len(), 5);
    assert!(matches!(
        ui.graph.canvas.feedback,
        Some(EditError::Invalid(_))
    ));
    ui.graph.select(0, Selection::Replace).unwrap();
    ui.graph.select(3, Selection::Add).unwrap();
    ui.graph.select(4, Selection::Add).unwrap();
    click(&mut ui, 4); // Branch #5
    click(&mut ui, 6); // Set entry
    assert_eq!(ui.graph.script().entry(), Some(5));
    assert!(ui.graph.validation().diagnostics.is_empty());
    assert_eq!(
        ui.graph.script().execute().unwrap().position_updates[0].y,
        4.0
    );
    click(&mut ui, 7);
    assert_eq!(ui.graph.script().len(), 5);
    assert_eq!(ui.graph.script().entry(), None);
}
