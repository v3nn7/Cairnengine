use super::*;
use cairn_rimgui::drag as drag_float;
use rimgui::{button, input_text, text_colored, text_disabled};

#[derive(Clone, Copy)]
enum Tool {
    Float,
    Log,
    Add,
    Multiply,
    Branch,
    SetY,
    Entry,
    Delete,
    Home,
}

impl VisualGraph {
    pub(super) fn toolbar(&mut self, ctx: &mut Context) {
        let width = ctx.get_content_region_avail().x;
        let mut used = 0.0;
        for (label, tool) in [
            ("+ Float", Tool::Float),
            ("+ Log", Tool::Log),
            ("+ Add", Tool::Add),
            ("+ Multiply", Tool::Multiply),
            ("+ Branch", Tool::Branch),
            ("+ Set Y", Tool::SetY),
            ("Set entry", Tool::Entry),
            ("Delete", Tool::Delete),
            ("Home", Tool::Home),
        ] {
            let size = ctx.calc_text_size(label, false).x + 2.0 * ctx.style.frame_padding.x;
            if used > 0.0 && used + 5.0 + size <= width {
                ctx.same_line_ex(0.0, 5.0);
                used += 5.0;
            } else {
                used = 0.0;
            }
            used += size;
            if button(ctx, label) {
                self.canvas.feedback = self.tool(tool).err();
            }
        }

        // Reserve one row so switching property controls cannot shift the canvas during a drag.
        let row_end = ctx.get_cursor_screen_pos()
            + Vec2::new(0.0, ctx.get_frame_height() + ctx.style.item_spacing.y);
        if let [id] = *self.selection() {
            self.property(ctx, id);
        }
        let issue = match &self.canvas.drag {
            Some(Drag::Wire {
                hover: Some((_, Err(err))),
                ..
            }) => Some(err.clone()),
            _ => self.canvas.feedback.clone().or_else(|| {
                self.report
                    .diagnostics
                    .first()
                    .cloned()
                    .map(EditError::Invalid)
            }),
        };
        if let Some(err) = issue {
            text_colored(ctx, ERROR, &err.to_string());
        } else if self.selected.len() > 1 {
            let ids = self
                .selected
                .iter()
                .take(3)
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>();
            text_colored(
                ctx,
                SELECTED,
                &format!(
                    "{} selected   |   {}   |   Branch order = condition, true, false",
                    self.selected.len(),
                    ids.join(" / ")
                ),
            );
        } else {
            text_disabled(
                ctx,
                "Ctrl + click to select   |   Drag pins to connect   |   Right-click socket to unlink   |   Middle drag to pan",
            );
        }
        ctx.set_cursor_screen_pos(row_end);
    }

    fn tool(&mut self, tool: Tool) -> Result<(), EditError> {
        let ids = self.selection();
        let node = match tool {
            Tool::Float => Node::ConstFloat { value: 1.0 },
            Tool::Log => Node::Log {
                message: "Log".into(),
                value: None,
                next: None,
            },
            Tool::Add | Tool::Multiply => {
                let (a, b) = match *ids {
                    [a, b] => (a, b),
                    [a] => (a, a),
                    _ => {
                        return Err(EditError::Selection(
                            "Select A and B with Ctrl, or one float for both inputs",
                        ));
                    }
                };
                if matches!(tool, Tool::Add) {
                    Node::Add { a, b }
                } else {
                    Node::Multiply { a, b }
                }
            }
            Tool::Branch => {
                let [condition, when_true, when_false] = *ids else {
                    return Err(EditError::Selection(
                        "Ctrl-click condition, true and false in that order",
                    ));
                };
                Node::Branch {
                    condition,
                    when_true,
                    when_false,
                }
            }
            Tool::SetY => {
                let [y] = *ids else {
                    return Err(EditError::Selection("Select a float for Y"));
                };
                Node::SetEntityY {
                    entity_id: 0,
                    y,
                    next: None,
                }
            }
            Tool::Entry => {
                let [id] = *ids else {
                    return Err(EditError::Selection("Select one entry node"));
                };
                return self.set_entry(Some(id));
            }
            Tool::Delete => return self.delete_selected(),
            Tool::Home => {
                self.canvas.pan = Vec2::ZERO;
                return Ok(());
            }
        };
        let mut i = 0;
        let mut pos = slot(i) - self.canvas.pan;
        while self
            .positions
            .values()
            .any(|p| (p.x - pos.x).abs() < WIDTH + 16.0 && (p.y - pos.y).abs() < 126.0)
        {
            i += 1;
            pos = slot(i) - self.canvas.pan;
        }
        let id = self.insert(node, pos)?;
        self.canvas.reveal = Some(id);
        self.select(id, Selection::Replace)
    }

    fn property(&mut self, ctx: &mut Context, id: Id) {
        let mut node = self.script.nodes()[&id].clone();
        if !matches!(
            node,
            Node::ConstFloat { .. } | Node::Log { .. } | Node::SetEntityY { .. }
        ) {
            return;
        }
        ctx.push_id_int(id as i32);
        ctx.set_next_item_width(148.0);
        let edited = match &mut node {
            Node::ConstFloat { value } => drag_float(ctx, "Float", value, 0.05, 0.0, 0.0),
            Node::Log { message, .. } => input_text(ctx, "Message", message, 0),
            Node::SetEntityY { entity_id, .. } => {
                // Keep intermediate text (including an empty field) out of the asset.
                if !matches!(self.canvas.entity_input, Some((owner, _)) if owner == id) {
                    self.canvas.entity_input = Some((id, entity_id.to_string()));
                }
                let (_, buf) = self.canvas.entity_input.as_mut().unwrap();
                if input_text(ctx, "Entity ID", buf, 21) {
                    if let Ok(next) = buf.parse() {
                        *entity_id = next;
                        true
                    } else {
                        self.canvas.feedback = Some(EditError::Selection(
                            "Entity ID must be an unsigned 64-bit integer",
                        ));
                        false
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        ctx.pop_id();
        if edited {
            self.canvas.feedback = self.replace(id, node).err();
        }
        ctx.same_line_ex(0.0, 14.0);
    }
}
