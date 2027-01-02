//! rimgui panel contents. All coordinates are local to the host's content region.
use super::{Editor, Input, Node, NodeId, PortType};
use anyhow::{Result, bail};
use cairn_rimgui::drag as drag_float;
use cairn_rimgui::toggle as checkbox;
use rimgui::{
    ButtonFlags, Context, MouseButton, Rect, Vec2, button, color_edit4, im_col32 as c,
    invisible_button, separator, text, text_colored, text_disabled,
};
use std::collections::BTreeMap;

#[path = "draw.rs"]
mod draw;
const WIDTH: f32 = 174.0;
const GAP: f32 = 84.0;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Card(NodeId),
    Background,
}

#[derive(Clone, Copy)]
enum Hit {
    Out(NodeId),
    In(NodeId, Input),
    Card(NodeId),
    Background,
}

fn title(node: &Node) -> &'static str {
    match node {
        Node::Constant { .. } => "Scalar",
        Node::Color { .. } => "Color",
        Node::Add { .. } => "Add",
        Node::Multiply { .. } => "Multiply",
        Node::Lerp { .. } => "Lerp",
        Node::Output { .. } => "PBR Output",
    }
}

fn height(node: &Node) -> f32 {
    match node {
        Node::Output { .. } => 178.0,
        Node::Lerp { .. } => 110.0,
        Node::Add { .. } | Node::Multiply { .. } => 86.0,
        _ => 59.0,
    }
}

pub(super) fn inlet(pos: Vec2, node: &Node, index: usize) -> Vec2 {
    let step = if matches!(node, Node::Output { .. }) {
        36.0
    } else {
        24.0
    };
    pos + Vec2::new(0.0, 45.0 + index as f32 * step)
}

pub(super) fn outlet(pos: Vec2) -> Vec2 {
    pos + Vec2::new(WIDTH, 42.0)
}

impl Editor {
    pub(super) fn arrange(&mut self) {
        let mut columns = BTreeMap::<usize, Vec<NodeId>>::new();
        let mut ids = self.compiled.active.clone();
        ids.extend(
            self.compiled
                .samples
                .keys()
                .filter(|id| !self.compiled.active.contains(id)),
        );
        for id in ids {
            columns
                .entry(self.compiled.samples[&id].depth)
                .or_default()
                .push(id);
        }
        let last = columns.keys().next_back().copied().unwrap_or(0);
        columns
            .entry(last + 1)
            .or_default()
            .push(self.graph.output_node().unwrap());
        let step = |id| height(self.graph.node(id).unwrap()) + 16.0;
        let column_height = |ids: &[NodeId]| ids.iter().copied().map(step).sum::<f32>();
        let total = columns
            .values()
            .map(|c| column_height(c))
            .fold(0.0, f32::max);
        self.pan = Vec2::ZERO;
        self.custom_layout = false;
        self.positions.clear();
        for (col, ids) in columns {
            // Keep the middle of the canvas free for direct scalar-to-surface links.
            let mut y = if col > last {
                18.0 + ((total - column_height(&ids)) * 0.5).min(135.0)
            } else {
                18.0
            };
            for id in ids {
                let x = 28.0 + (col - 1) as f32 * (WIDTH + GAP);
                self.positions.insert(id, Vec2::new(x, y.round()));
                y += step(id);
            }
        }
    }

    pub(super) fn place_new(&mut self, id: NodeId) {
        if !self.custom_layout {
            self.arrange();
            return;
        }
        // Preserve moved cards. Pick the first free row in a visible column.
        let column = (self.compiled.samples[&id].depth - 1).min(1);
        let mut pos = Vec2::new(28.0 + column as f32 * (WIDTH + GAP), 18.0) - self.pan;
        let h = height(self.graph.node(id).unwrap());
        let mut occupied = self
            .positions
            .iter()
            .filter(|(_, p)| (p.x - pos.x).abs() < WIDTH + 16.0)
            .map(|(&other, p)| (p.y, p.y + height(self.graph.node(other).unwrap())))
            .collect::<Vec<_>>();
        occupied.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (top, bottom) in occupied {
            if top > pos.y + h + 16.0 {
                break;
            }
            pos.y = pos.y.max(bottom + 16.0);
        }
        self.positions.insert(id, pos);
    }

    fn hit(&self, point: Vec2) -> Hit {
        let near = |p| (point - p).length_sqr() <= 11.0 * 11.0;
        // Match the paint order: the selected card is always on top.
        for id in std::iter::once(self.selected).chain(
            self.positions
                .keys()
                .rev()
                .copied()
                .filter(|&id| id != self.selected),
        ) {
            let node = self.graph.node(id).unwrap();
            let pos = self.positions[&id];
            if self.compiled.output_type(id).is_some() && near(outlet(pos)) {
                return Hit::Out(id);
            }
            for (index, &port) in Input::of(node).iter().enumerate() {
                if near(inlet(pos, node, index)) {
                    return Hit::In(id, port);
                }
            }
            if Rect::from_pos_size(pos, Vec2::new(WIDTH, height(node))).contains(point) {
                return Hit::Card(id);
            }
        }
        Hit::Background
    }

    fn press(&mut self, hit: Hit) -> Result<()> {
        self.drag = None;
        match hit {
            Hit::Out(id) => {
                self.selected = id;
                self.pending_source = (self.pending_source != Some(id)).then_some(id);
            }
            Hit::In(id, port) => {
                self.selected = id;
                if let Some(src) = self.pending_source.take() {
                    self.wire(id, port, Some(src))?;
                } else if matches!(self.graph.node(id), Some(Node::Output { .. })) {
                    self.wire(id, port, None)?;
                } else {
                    bail!("Choose an output first to replace a required operand.");
                }
            }
            Hit::Card(id) => {
                self.pending_source = None;
                self.selected = id;
                self.drag = Some(Drag::Card(id));
            }
            Hit::Background => {
                self.pending_source = None;
                self.drag = Some(Drag::Background);
            }
        }
        Ok(())
    }

    pub(super) fn canvas(&mut self, ctx: &mut Context, size: Vec2) {
        let bounds = Rect::from_pos_size(ctx.get_cursor_screen_pos(), size);
        let released_inside = invisible_button(
            ctx,
            "##material_canvas",
            size,
            ButtonFlags::MOUSE_BUTTON_LEFT,
        );
        let point = ctx.io.mouse_pos - bounds.min - self.pan;
        // Support both dragging and two successive socket clicks.
        let drop_wire = released_inside
            && self.pending_source.is_some()
            && matches!(self.hit(point), Hit::In(..));
        if ctx.is_item_clicked(MouseButton::Left) || drop_wire {
            self.message = self.press(self.hit(point)).err().map(|e| e.to_string());
        } else if ctx.is_item_active() && ctx.io.mouse_down[MouseButton::Left.index()] {
            if self.drag.is_some() && ctx.io.mouse_delta != Vec2::ZERO {
                self.custom_layout = true;
            }
            match self.drag {
                Some(Drag::Card(id)) => {
                    if let Some(pos) = self.positions.get_mut(&id) {
                        *pos += ctx.io.mouse_delta;
                    }
                }
                Some(Drag::Background) => self.pan += ctx.io.mouse_delta,
                None => {}
            }
        } else {
            self.drag = None;
        }
        self.paint(ctx, bounds);
    }

    fn insert_math(&mut self, op: &str) -> Result<NodeId> {
        let Some((&first, _)) = self.compiled.samples.first_key_value() else {
            bail!("Add a scalar or color first.");
        };
        let a = if self.compiled.output_type(self.selected).is_some() {
            self.selected
        } else {
            first
        };
        let b = self
            .compiled
            .samples
            .iter()
            .find(|(id, s)| **id != a && s.kind == self.compiled.samples[&a].kind)
            .map_or(a, |(&id, _)| id);
        self.add(match op {
            "Add" => Node::Add { a, b },
            "Multiply" => Node::Multiply { a, b },
            "Lerp" => {
                let Some((&t, _)) = self
                    .compiled
                    .samples
                    .iter()
                    .find(|(_, s)| s.kind == PortType::Scalar)
                else {
                    bail!("Add a scalar for the Lerp factor first.")
                };
                Node::Lerp { a, b, t }
            }
            _ => unreachable!("toolbar action"),
        })
    }

    fn toolbar(&mut self, ctx: &mut Context, width: f32) -> bool {
        let mut row = 0.0;
        let mut place = |ctx: &mut Context, label: &str| {
            let needed =
                ctx.calc_text_size(label, false).x + 2.0 * ctx.style.frame_padding.x + 12.0;
            if row > 0.0 && row + needed < width {
                ctx.same_line_ex(0.0, 6.0);
            } else {
                row = 0.0;
            }
            row += needed;
        };
        for op in ["Scalar", "Color", "Add", "Multiply", "Lerp"] {
            let label = format!("+ {op}");
            place(ctx, &label);
            if button(ctx, &label) {
                let result = match op {
                    "Scalar" => self.add(Node::Constant { value: 0.5 }),
                    "Color" => self.add(Node::Color {
                        rgba: [0.2, 0.45, 0.8, 1.0],
                    }),
                    _ => self.insert_math(op),
                };
                self.message = result.err().map(|e| e.to_string());
            }
        }
        place(ctx, "Arrange");
        if button(ctx, "Arrange") {
            self.arrange();
        }
        place(ctx, "Remove");
        if button(ctx, "Remove") {
            self.message = self
                .remove(self.selected)
                .err()
                .map(|_| "Keep the PBR output and rewire consumers before removing a node.".into());
        }
        place(ctx, "WGSL   ");
        checkbox(ctx, "WGSL", &mut self.show_code);
        place(ctx, "Apply");
        button(ctx, "Apply")
    }

    fn controls(&mut self, ctx: &mut Context, width: f32) {
        let id = self.selected;
        let mut node = self.graph.node(id).unwrap().clone();
        let label = format!("{} #{id}", title(&node));
        ctx.push_id_int(id as i32);
        let changed = match &mut node {
            Node::Constant { value } => {
                ctx.set_next_item_width((width - 120.0).clamp(95.0, 360.0));
                drag_float(ctx, &label, value, 0.005, -16.0, 16.0)
            }
            Node::Color { rgba } => {
                ctx.set_next_item_width((width - 120.0).clamp(150.0, 420.0));
                color_edit4(ctx, &label, rgba)
            }
            _ => {
                let links = Input::of(&node)
                    .iter()
                    .map(|port| {
                        let src = port
                            .source(&node)
                            .map_or("default".to_owned(), |n| format!("#{n}"));
                        format!("{port:?} = {src}")
                    })
                    .collect::<Vec<_>>()
                    .join("    ");
                text(ctx, &format!("{label}     {links}"));
                false
            }
        };
        ctx.pop_id();
        if changed {
            self.message = self.set_parameter(id, node).err().map(|e| e.to_string());
        }
    }

    /// Draw inside a host window. True means the user clicked Apply this frame.
    /// No scene data, files, GPU resources or shared inspector state are modified here.
    #[must_use]
    pub fn show(&mut self, ctx: &mut Context) -> bool {
        ctx.push_id_str("cairn_material_graph_43");
        let width = ctx.get_content_region_avail().x.max(64.0);
        let apply = self.toolbar(ctx, width);
        separator(ctx);
        self.controls(ctx, width);
        if let Some(error) = &self.message {
            text_colored(ctx, c(255, 163, 119, 255), error);
        } else if let Some(src) = self.pending_source {
            text_colored(
                ctx,
                c(124, 218, 203, 255),
                &format!("Wiring #{src}    Choose an input or click empty space to cancel."),
            );
        } else {
            text_disabled(
                ctx,
                "Click output then input to connect. Click a PBR input to reset. Drag cards or background to move.",
            );
        }
        let height = (ctx.get_content_region_avail().y - 87.0).clamp(185.0, 900.0);
        if self.show_code {
            if ctx.begin_child("##material_wgsl", Vec2::new(width, height)) {
                text(ctx, self.compiled.wgsl());
            }
            ctx.end_child();
        } else {
            self.canvas(ctx, Vec2::new(width, height));
        }
        self.preview_bar(ctx, width);
        ctx.pop_id();
        apply
    }
}
