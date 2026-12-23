use super::*;

const BG: u32 = im_col32(20, 23, 30, 255);
const CARD: u32 = im_col32(33, 39, 50, 255);
const BORDER: u32 = im_col32(65, 77, 94, 255);

impl VisualGraph {
    pub(super) fn paint(&self, ctx: &mut Context, viewport: Rect) {
        let origin = viewport.min + self.canvas.pan;
        let mouse = ctx.io.mouse_pos;
        // Borrow the atlas and the window draw list separately. Cloning the
        // font here would copy its entire glyph map every frame.
        let list = ctx.current_window().draw_list_idx;
        let atlas = &ctx.fonts;
        let dl = &mut ctx.draw_lists[list];
        dl.push_clip_rect(viewport.min, viewport.max, true);
        dl.add_rect_filled(viewport.min, viewport.max, BG);
        let grid = im_col32(32, 37, 47, 255);
        let mut x = viewport.min.x + self.canvas.pan.x.rem_euclid(32.0);
        while x < viewport.max.x {
            dl.add_line(
                Vec2::new(x, viewport.min.y),
                Vec2::new(x, viewport.max.y),
                grid,
                1.0,
            );
            x += 32.0;
        }
        let mut y = viewport.min.y + self.canvas.pan.y.rem_euclid(32.0);
        while y < viewport.max.y {
            dl.add_line(
                Vec2::new(viewport.min.x, y),
                Vec2::new(viewport.max.x, y),
                grid,
                1.0,
            );
            y += 32.0;
        }

        let cards: BTreeMap<_, _> = self.order.iter().map(|&id| (id, self.card(id))).collect();
        let invalid = |pin| {
            self.report.diagnostics.iter().any(|d| {
                d.socket
                    .is_some_and(|(id, port)| pin == Pin::Socket(id, port))
            })
        };
        for card in cards.values() {
            for jack in &card.pins {
                if let Some(target) = jack.target.and_then(|id| cards.get(&id)) {
                    let color = if invalid(jack.pin) {
                        ERROR
                    } else {
                        jack.color()
                    };
                    wire(
                        dl,
                        origin + jack.at,
                        origin + target.pins[0].at,
                        jack.right,
                        color,
                    );
                }
            }
        }
        let find_pin = |pin| {
            let id = match pin {
                Pin::Node(id) | Pin::Socket(id, _) => id,
            };
            cards.get(&id)?.pins.iter().find(|j| j.pin == pin)
        };
        if let Some(Drag::Wire { start, hover }) = &self.canvas.drag
            && let Some(jack) = find_pin(*start)
        {
            let (end, color) = match hover {
                Some((pin, result)) => (
                    find_pin(*pin).map_or(mouse, |p| origin + p.at),
                    if result.is_ok() { SELECTED } else { ERROR },
                ),
                None => (mouse, MUTED),
            };
            wire(dl, origin + jack.at, end, jack.right, color);
        }

        for id in &self.order {
            let card = &cards[id];
            let min = origin + card.bounds.min;
            let max = origin + card.bounds.max;
            if !viewport.overlaps(Rect::new(min, max).expand(9.0)) {
                continue;
            }
            let selected = self.selected.contains(id);
            let color = card.pins[0].color();
            let entry = self.script.entry() == Some(*id);
            dl.add_rect_filled_ex(min, max, CARD, 5.0, DrawFlags::NONE);
            dl.add_rect_filled(
                min + Vec2::ONE,
                Vec2::new(max.x - 1.0, min.y + HEADER),
                im_col32(44, 52, 65, 255),
            );
            dl.add_rect_filled(
                min + Vec2::new(1.0, 1.0),
                min + Vec2::new(5.0, HEADER),
                color,
            );
            dl.add_rect_ex(
                min,
                max,
                if selected { SELECTED } else { BORDER },
                5.0,
                DrawFlags::NONE,
                if selected { 2.0 } else { 1.0 },
            );

            let title = match &self.script.nodes()[id] {
                Node::ConstFloat { value } => format!("Float  {value}"),
                Node::Add { .. } => "Add".into(),
                Node::Multiply { .. } => "Multiply".into(),
                Node::Branch { .. } => "Branch".into(),
                Node::Log { message, .. } => format!(
                    "Log  {}",
                    message
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(24)
                        .collect::<String>()
                ),
                Node::SetEntityY { entity_id, .. } => format!("Set Y  @{entity_id}"),
            };
            let limit = max.x - if entry { 58.0 } else { 6.0 };
            dl.push_clip_rect(min, Vec2::new(limit, min.y + HEADER), true);
            dl.add_text_with_atlas(
                atlas,
                min + Vec2::new(12.0, 7.0),
                TEXT,
                &format!("#{id}  {title}"),
            );
            dl.pop_clip_rect();
            if entry {
                dl.add_text_with_atlas(
                    atlas,
                    min + Vec2::new(WIDTH - 52.0, 7.0),
                    SELECTED,
                    "ENTRY",
                );
            }
            for jack in &card.pins {
                let at = origin + jack.at;
                let color = if invalid(jack.pin) {
                    ERROR
                } else {
                    jack.color()
                };
                let label_x = if jack.right { -54.0 } else { 13.0 };
                dl.add_text_with_atlas(atlas, at + Vec2::new(label_x, -8.0), color, jack.label());
                dl.add_circle_filled(at, 6.0, color);
                if matches!(jack.pin, Pin::Socket(..)) && jack.target.is_none() {
                    dl.add_circle_filled(at, 4.0, BG);
                }
            }
        }
        if let Some(Drag::Box(start)) = &self.canvas.drag {
            let a = origin + *start;
            dl.add_rect_filled(a.min(mouse), a.max(mouse), im_col32(127, 226, 175, 28));
            dl.add_rect(a.min(mouse), a.max(mouse), SELECTED);
        }
        dl.pop_clip_rect();
    }
}

fn wire(dl: &mut DrawList, a: Vec2, b: Vec2, right: bool, color: u32) {
    let (from, to) = if right { (a, b) } else { (b, a) };
    let tangent = Vec2::new(((to.x - from.x).abs() * 0.5).clamp(40.0, 160.0), 0.0);
    add_bezier_cubic(dl, from, from + tangent, to - tangent, to, color, 2.5);
}
