//! rimgui adapter. All geometry below is in graph space until painting.
mod paint;
#[cfg(test)]
mod tests;
mod toolbar;

use super::*;
use rimgui::{
    ButtonFlags, Context, DrawFlags, DrawList, HoveredFlags, Key, MouseButton, Rect, im_col32,
    invisible_button, port::path_bezier::add_bezier_cubic,
};

const WIDTH: f32 = 202.0;
const HEADER: f32 = 30.0;
const ROW: f32 = 24.0;
const FLOAT: u32 = im_col32(90, 200, 239, 255);
const FLOW: u32 = im_col32(242, 183, 90, 255);
const MUTED: u32 = im_col32(167, 180, 199, 255);
const TEXT: u32 = im_col32(232, 237, 246, 255);
const ERROR: u32 = im_col32(255, 112, 103, 255);
const SELECTED: u32 = im_col32(127, 226, 175, 255);

#[derive(Default)]
pub(super) struct Canvas {
    pan: Vec2,
    drag: Option<Drag>,
    feedback: Option<EditError>,
    reveal: Option<Id>,
    entity_input: Option<(Id, String)>,
}

impl Canvas {
    pub(super) fn cancel(&mut self) {
        self.drag = None;
        self.feedback = None;
        self.reveal = None;
        self.entity_input = None;
    }
}

enum Drag {
    Move,
    Pan,
    Box(Vec2),
    Wire {
        start: Pin,
        hover: Option<(Pin, Result<(), EditError>)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Background,
    Card(Id),
    Pin(Pin),
}

#[derive(Clone, Copy)]
struct Jack {
    pin: Pin,
    at: Vec2,
    right: bool,
    ty: Option<Type>,
    target: Option<Id>,
}

impl Jack {
    fn color(self) -> u32 {
        match self.ty {
            Some(Type::Float) => FLOAT,
            Some(Type::Flow) => FLOW,
            None => MUTED,
        }
    }

    fn label(self) -> &'static str {
        match self.pin {
            Pin::Node(_) => match self.ty {
                Some(Type::Flow) => "In",
                Some(Type::Float) => "Float",
                None => "?",
            },
            Pin::Socket(_, port) => match port {
                Port::A => "A",
                Port::B => "B",
                Port::Y => "Y",
                Port::Condition => "Condition",
                Port::WhenTrue => "True",
                Port::WhenFalse => "False",
                Port::Next => "Next",
                Port::Value => "Value",
            },
        }
    }
}

struct Card {
    bounds: Rect,
    pins: Vec<Jack>,
}

impl VisualGraph {
    fn card(&self, id: Id) -> Card {
        let pos = self.positions[&id];
        let ty = self.report.node_types.get(&id).copied();
        let mut rows = [0, 0];
        let mut pins = Vec::with_capacity(4);
        let mut push = |pin: Pin, ty: Option<Type>, target: Option<Id>| {
            // Flow is sent to a node, floats are read from it. Unresolved
            // branches temporarily use the float layout, keeping pin IDs stable.
            let right = matches!(pin, Pin::Node(_)) != (ty == Some(Type::Flow));
            let row = &mut rows[usize::from(right)];
            let at = pos
                + Vec2::new(
                    if right { WIDTH } else { 0.0 },
                    HEADER + 6.0 + (*row as f32 + 0.5) * ROW,
                );
            pins.push(Jack {
                pin,
                at,
                right,
                ty,
                target,
            });
            *row += 1;
        };
        push(Pin::Node(id), ty, None);
        for (port, target) in self.script.nodes()[&id].ports() {
            push(Pin::Socket(id, port), port.expected_type(ty), target);
        }
        let height = HEADER + 12.0 + ROW * rows[0].max(rows[1]) as f32;
        Card {
            bounds: Rect::from_pos_size(pos, Vec2::new(WIDTH, height)),
            pins,
        }
    }

    fn hit(&self, at: Vec2) -> Hit {
        for &id in self.order.iter().rev() {
            let pos = self.positions[&id];
            let max = Vec2::new(WIDTH, HEADER + 12.0 + 3.0 * ROW);
            if !Rect::from_pos_size(pos, max).expand(10.0).contains(at) {
                continue;
            }
            let card = self.card(id);
            for jack in card.pins {
                if (jack.at - at).length_sqr() <= 100.0 {
                    return Hit::Pin(jack.pin);
                }
            }
            if card.bounds.contains(at) {
                return Hit::Card(id);
            }
        }
        Hit::Background
    }

    fn press(&mut self, at: Vec2, mode: Selection) {
        self.canvas.cancel();
        self.canvas.drag = match self.hit(at) {
            Hit::Pin(start) => Some(Drag::Wire { start, hover: None }),
            Hit::Card(id) => {
                if mode != Selection::Replace || !self.selected.contains(&id) {
                    // The hit comes from this document's own draw order.
                    let _ = self.select(id, mode);
                }
                if self.selected.contains(&id) {
                    self.order.retain(|&other| other != id);
                    self.order.push(id);
                    Some(Drag::Move)
                } else {
                    None
                }
            }
            Hit::Background => {
                if mode == Selection::Replace {
                    self.clear_selection();
                }
                Some(Drag::Box(at))
            }
        };
    }

    fn drag(&mut self, at: Vec2, delta: Vec2, released: bool, inside: bool) {
        let Some(mut drag) = self.canvas.drag.take() else {
            return;
        };
        match &mut drag {
            Drag::Pan => self.canvas.pan += delta,
            Drag::Move => {
                for id in &self.selected {
                    if let Some(pos) = self.positions.get_mut(id) {
                        *pos += delta;
                    }
                }
            }
            Drag::Box(start) if released => {
                let rect = Rect::new(start.min(at), start.max(at));
                if (*start - at).length_sqr() >= 9.0 {
                    for &id in &self.order {
                        if rect.overlaps(self.card(id).bounds) && !self.selected.contains(&id) {
                            self.selected.push(id);
                        }
                    }
                }
            }
            Drag::Box(_) => {}
            Drag::Wire { start, hover } => {
                if inside && let Hit::Pin(pin) = self.hit(at) {
                    if released {
                        self.canvas.feedback = self.connect(*start, pin).err();
                    } else if hover.as_ref().map(|x| x.0) != Some(pin) {
                        // Only validate on entering a different pin, never at frame rate.
                        *hover = Some((pin, self.preview(*start, pin)));
                    }
                } else {
                    *hover = None;
                }
            }
        }
        if !released {
            self.canvas.drag = Some(drag);
        }
    }

    /// Draw inside the active rimgui window. Returns true on script edits only.
    pub fn show(&mut self, ctx: &mut Context) -> bool {
        let before = self.revision();
        self.toolbar(ctx);
        let viewport =
            Rect::from_pos_size(ctx.get_cursor_screen_pos(), ctx.get_content_region_avail());
        if viewport.max.x <= viewport.min.x || viewport.max.y <= viewport.min.y {
            self.canvas.cancel();
            return self.revision() != before;
        }
        if let Some(id) = self.canvas.reveal.take() {
            let card = self.card(id);
            let rect = Rect::from_pos_size(card.bounds.min + self.canvas.pan, card.bounds.size());
            if !Rect::from_pos_size(Vec2::ZERO, viewport.size()).contains_rect(rect.expand(10.0)) {
                self.canvas.pan = viewport.size() * 0.5 - card.bounds.center();
            }
        }
        invisible_button(
            ctx,
            "##visual_script_graph",
            viewport.max - viewport.min,
            ButtonFlags::MOUSE_BUTTON_MASK,
        );
        let inside = ctx.is_item_hovered(HoveredFlags::NONE);
        let io = &ctx.io;
        let at = io.mouse_pos - viewport.min - self.canvas.pan;
        let left = MouseButton::Left as usize;
        let middle = MouseButton::Middle as usize;
        if !io.app_focused || io.is_key_pressed(Key::Escape, false) || !valid_pointer(io.mouse_pos)
        {
            self.canvas.drag = None;
        } else if self.canvas.drag.is_some() {
            let button = if matches!(self.canvas.drag, Some(Drag::Pan)) {
                middle
            } else {
                left
            };
            if io.mouse_down[button] || io.mouse_released[button] {
                self.drag(at, io.mouse_delta, io.mouse_released[button], inside);
            } else {
                self.canvas.drag = None;
            }
        } else if inside {
            if io.mouse_clicked[middle] {
                self.canvas.drag = Some(Drag::Pan);
            } else if io.mouse_clicked[left] {
                self.press(
                    at,
                    if io.key_ctrl {
                        Selection::Toggle
                    } else if io.key_shift {
                        Selection::Add
                    } else {
                        Selection::Replace
                    },
                );
            } else if io.mouse_clicked[MouseButton::Right as usize] {
                if let Hit::Pin(Pin::Socket(id, port)) = self.hit(at) {
                    self.canvas.feedback = self.disconnect(id, port).err();
                }
            } else if !io.want_text_input
                && ctx.is_window_focused(rimgui::FocusedFlags::NONE)
                && io.is_key_pressed(Key::Delete, false)
            {
                self.canvas.feedback = self.delete_selected().err();
            }
        }
        self.paint(ctx, viewport);
        self.revision() != before
    }
}

fn valid_pointer(pos: Vec2) -> bool {
    pos.x.is_finite() && pos.y.is_finite() && pos.x > -f32::MAX && pos.y > -f32::MAX
}
