//! Native viewport adapter for the precision transform constraints.
//! Selection, drawing and the preview use the same camera and geometry. A
//! complete gesture restores the old pose before taking one scene undo snapshot.
use super::next_41_precision_gizmos::{Drag, Edit, Geometry, Gizmo, Mode, Snap};
use super::{CenterTab, EditorState, LogLevel, TransformTool};
use cairn_scene::{FlyCamera, Scene};
use glam::{Vec2 as GVec2, Vec3};
use rimgui::{Context, DrawFlags, MouseButton, Rect, Vec2, im_col32 as c};

#[derive(Default)]
pub(super) struct PrecisionView {
    drag: Option<(Drag, TransformTool)>,
    pending: Option<(Edit, u64, TransformTool)>,
    warning: bool,
}
impl PrecisionView {
    pub(super) fn is_active(&self) -> bool {
        self.drag.is_some() || self.pending.is_some()
    }
    fn restore(&mut self, scene: &mut Scene) {
        self.pending = None;
        if let Some((drag, _)) = self.drag.take()
            && drag.cancel(scene).is_err()
        {
            self.warning = true;
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        ctx: &mut Context,
        scene: &mut Scene,
        camera: &FlyCamera,
        selected: u64,
        tool: TransformTool,
        rect: Rect,
        allow_press: bool,
        snap_enabled: bool,
    ) -> bool {
        let mode = match tool {
            TransformTool::Move => Mode::MoveWorld,
            TransformTool::Rotate => Mode::RotateLocal,
            TransformTool::Scale => Mode::ScaleLocal,
            TransformTool::View => {
                self.restore(scene);
                return false;
            }
        };
        if self
            .drag
            .as_ref()
            .is_some_and(|(d, initial)| d.entity_id() != selected || *initial != tool)
        {
            self.restore(scene);
        }
        let mouse = ctx.io.mouse_pos;
        let width = (rect.max.x - rect.min.x).max(1.0);
        let height = (rect.max.y - rect.min.y).max(1.0);
        let ray = || {
            camera.screen_ray(
                GVec2::new(
                    (mouse.x - rect.min.x) / width,
                    (mouse.y - rect.min.y) / height,
                ),
                width / height,
            )
        };
        let projection = camera.view_projection_matrix(width / height);
        let project = |p: Vec3| {
            let clip = projection * p.extend(1.0);
            if !clip.is_finite() || clip.w <= 0.05 {
                return None;
            }
            let n = clip.truncate() / clip.w;
            Some(Vec2::new(
                rect.min.x + (n.x * 0.5 + 0.5) * width,
                rect.min.y + (0.5 - n.y * 0.5) * height,
            ))
        };
        let left_down = ctx.io.mouse_down[MouseButton::Left as usize];
        let pressed = ctx.io.mouse_clicked[MouseButton::Left as usize];
        let mut consumed = self.is_active();
        let base = scene.world_position(selected);
        // Keep handles roughly 76 logical pixels long in either projection.
        let world_per_px = if camera.is_2d {
            2.0 * camera.ortho_half_height / height
        } else {
            let d = (base - camera.position)
                .dot(camera.forward())
                .max(camera.near);
            2.0 * d * (camera.fov_y_radians * 0.5).tan() / height
        };
        let Some(g) = Gizmo::new(
            scene,
            selected,
            mode,
            (world_per_px * 75.0).clamp(0.005, 100.0),
        ) else {
            self.restore(scene);
            return consumed;
        };
        let mut handles: [Vec<(Vec2, Vec2)>; 3] = std::array::from_fn(|_| Vec::new());
        let p = g.pivot();
        if let Some(origin) = project(p) {
            for (i, h) in handles.iter_mut().enumerate() {
                match g.geometry(i) {
                    Some(Geometry::Axis { direction, length }) => {
                        if let Some(end) = project(p + direction * length)
                            && (end.x - origin.x).hypot(end.y - origin.y) > 8.0
                        {
                            h.push((origin, end));
                        }
                    }
                    Some(Geometry::Ring { u, v }) => {
                        for i in 0..48 {
                            let a = i as f32 * std::f32::consts::TAU / 48.0;
                            let b = (i + 1) as f32 * std::f32::consts::TAU / 48.0;
                            if let (Some(a), Some(b)) = (
                                project(p + u * a.cos() + v * a.sin()),
                                project(p + u * b.cos() + v * b.sin()),
                            ) {
                                h.push((a, b));
                            }
                        }
                    }
                    None => {}
                }
            }
        }
        // Choose closest visible shaft or arc segment, excluding ambiguous pivot hits.
        let mut hovered = None;
        if allow_press && self.drag.is_none() && rect.contains(mouse) {
            let mut nearest = 10.0_f32;
            for (axis, segments) in handles.iter().enumerate() {
                for &(a, b) in segments {
                    let a = if tool != TransformTool::Rotate {
                        Vec2::new(a.x + (b.x - a.x) * 0.13, a.y + (b.y - a.y) * 0.13)
                    } else {
                        a
                    };
                    let d = distance(mouse, a, b);
                    if d < nearest {
                        nearest = d;
                        hovered = Some(axis);
                    }
                }
            }
        }
        if pressed
            && let Some(axis) = hovered
            && let Some(drag) = g.begin(axis, ray())
        {
            self.drag = Some((drag, tool));
            consumed = true;
        }
        let mut release = false;
        if let Some((drag, _)) = &mut self.drag {
            let snap = if snap_enabled {
                Snap::default()
            } else {
                Snap::OFF
            };
            if drag.update(scene, ray(), snap).is_err() {
                self.warning = true;
                self.restore(scene);
            } else if !left_down {
                release = true;
            }
        }
        const COLORS: [u32; 3] = [
            c(239, 93, 101, 255),
            c(102, 218, 153, 255),
            c(95, 163, 247, 255),
        ];
        let active = self.drag.as_ref().map(|(d, _)| d.axis());
        let dl = ctx.current_draw_list_mut();
        if let Some(origin) = project(p) {
            dl.add_circle_filled(origin, 3.8, c(247, 249, 250, 255));
        }
        for (i, segments) in handles.iter().enumerate() {
            let highlighted = active == Some(i) || active.is_none() && hovered == Some(i);
            let tint = if highlighted {
                c(255, 221, 115, 255)
            } else {
                COLORS[i]
            };
            let thick = if highlighted { 3.3 } else { 2.4 };
            for &(a, b) in segments {
                dl.add_line(a, b, c(14, 20, 24, 190), thick + 2.0);
                dl.add_line(a, b, tint, thick);
            }
            if tool != TransformTool::Rotate
                && let Some(&(a, b)) = segments.last()
            {
                if tool == TransformTool::Scale {
                    dl.add_rect_filled_ex(
                        Vec2::new(b.x - 5.0, b.y - 5.0),
                        Vec2::new(b.x + 5.0, b.y + 5.0),
                        tint,
                        1.5,
                        DrawFlags::NONE,
                    );
                } else {
                    let n = (b.x - a.x).hypot(b.y - a.y).max(1.0);
                    let ux = (b.x - a.x) / n;
                    let uy = (b.y - a.y) / n;
                    dl.add_triangle_filled(
                        Vec2::new(b.x + ux * 7.0, b.y + uy * 7.0),
                        Vec2::new(b.x - ux * 3.0 - uy * 5.0, b.y - uy * 3.0 + ux * 5.0),
                        Vec2::new(b.x - ux * 3.0 + uy * 5.0, b.y - uy * 3.0 - ux * 5.0),
                        tint,
                    );
                }
            }
        }
        if let Some((drag, mode)) = &self.drag {
            drag.guide(|line| {
                if let (Some(a), Some(b)) = (project(line.start), project(line.end)) {
                    dl.add_line(
                        a,
                        b,
                        c(255, 220, 112, (line.opacity.clamp(0.0, 1.0) * 255.0) as u8),
                        line.width_px,
                    );
                }
            });
            let delta = match mode {
                TransformTool::Rotate => format!("{:+.1} deg", drag.amount().to_degrees()),
                TransformTool::Scale => format!("{:.3}x", 1.0 + drag.amount()),
                _ => format!("{:+.3} m", drag.amount()),
            };
            let label = format!(
                "{}  {}{}",
                ["X", "Y", "Z"][drag.axis()],
                delta,
                if snap_enabled { "  SNAP" } else { "" }
            );
            let atlas = ctx.fonts.clone();
            let size = atlas.calc_text_size(&label);
            let x =
                (mouse.x + 16.0).clamp(rect.min.x, (rect.max.x - size.x - 18.0).max(rect.min.x));
            let y = (mouse.y + 18.0).clamp(rect.min.y, (rect.max.y - 26.0).max(rect.min.y));
            let dl = ctx.current_draw_list_mut();
            dl.add_rect_filled_ex(
                Vec2::new(x, y),
                Vec2::new(x + size.x + 12.0, y + 23.0),
                c(15, 21, 28, 240),
                5.0,
                DrawFlags::NONE,
            );
            dl.add_text_with_atlas(
                &atlas,
                Vec2::new(x + 6.0, y + 3.0),
                c(255, 221, 115, 255),
                &label,
            );
        }
        if release && let Some((drag, mode)) = self.drag.take() {
            let id = drag.entity_id();
            match drag.finish(scene) {
                Ok(Some(edit)) => self.pending = Some((edit, id, mode)),
                Ok(None) => {}
                Err(_) => self.warning = true,
            }
        }
        consumed
    }
}
fn distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (x, y) = (b.x - a.x, b.y - a.y);
    let l = x * x + y * y;
    let t = if l > 1.0e-5 {
        ((p.x - a.x) * x + (p.y - a.y) * y) / l
    } else {
        0.0
    }
    .clamp(0.0, 1.0);
    (p.x - a.x - x * t).hypot(p.y - a.y - y * t)
}

/// Cancel a preview before any incompatible action or when capture is lost.
pub(super) fn cancel(state: &mut EditorState) {
    state.precision_gizmo.restore(&mut state.scene);
    if std::mem::take(&mut state.precision_gizmo.warning) {
        state.log(
            LogLevel::Warn,
            "Transform target changed during capture; stale preview not replayed.",
        );
    }
}
/// Call after the frame's UI borrow, before other scene changes. The module
/// already restored the starting pose on release.
pub(super) fn commit_pending(state: &mut EditorState) {
    let valid = !state.is_playing && state.center_tab == CenterTab::Scene;
    let selection = state.selected_entity_id;
    let tool = state.active_tool;
    if !valid
        || state
            .precision_gizmo
            .drag
            .as_ref()
            .is_some_and(|(d, m)| selection != Some(d.entity_id()) || *m != tool)
    {
        cancel(state);
        return;
    }
    if std::mem::take(&mut state.precision_gizmo.warning) {
        state.log(
            LogLevel::Warn,
            "Transform target changed during capture; stale preview not replayed.",
        );
    }
    if let Some((edit, id, mode)) = state.precision_gizmo.pending.take()
        && selection == Some(id)
        && mode == tool
    {
        state.push_undo();
        if edit.apply(&mut state.scene).is_err() {
            state.log(LogLevel::Warn, "Transform target changed before commit.");
        }
    }
}
