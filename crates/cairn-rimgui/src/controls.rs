//! Controls in the look of the editor: flat grey panels with tab strips, square fields with their
//! names on the left, and blue for what is selected. The ones that replace a plain RimGui control
//! keep its behavior and only draw it differently.
use super::{ObjectIcon, object_icon};
use rimgui::{
    ButtonFlags, Col, Context, DrawFlags, DrawList, HoveredFlags, Vec2, Vec4, im_col32 as c,
};
use std::f32::consts::{FRAC_PI_2, PI};

/// Colors that several parts of the editor share.
pub mod palette {
    use rimgui::im_col32 as c;
    /// Gaps between panels, the menu bar and the border of fields.
    pub const DARK: u32 = c(25, 25, 25, 255);
    pub const STRIP: u32 = c(40, 40, 40, 255);
    pub const PANEL: u32 = c(56, 56, 56, 255);
    pub const FIELD: u32 = c(42, 42, 42, 255);
    pub const HEADER: u32 = c(62, 62, 62, 255);
    pub const BUTTON: u32 = c(88, 88, 88, 255);
    pub const HOVER: u32 = c(69, 69, 69, 255);
    pub const SELECTED: u32 = c(44, 93, 135, 255);
    pub const PRESSED: u32 = c(70, 96, 124, 255);
    pub const BLUE: u32 = c(76, 146, 214, 255);
    pub const TEXT: u32 = c(210, 210, 210, 255);
    pub const BRIGHT: u32 = c(238, 238, 238, 255);
    pub const QUIET: u32 = c(150, 150, 150, 255);
}
use palette::*;

const CLEAR: Vec4 = Vec4 {
    x: 0.0,
    y: 0.0,
    z: 0.0,
    w: 0.0,
};

/// Height of the row of tabs on top of a panel.
pub const STRIP_HEIGHT: f32 = 24.0;
/// Share of a panel that the names of its values take.
const NAMES: f32 = 0.40;

fn outline(dl: &mut DrawList, min: Vec2, max: Vec2, radius: f32) {
    let r = radius.min((max.x - min.x) * 0.5).min((max.y - min.y) * 0.5);
    let steps = (r * 0.9).ceil().clamp(4.0, 16.0) as usize;
    for (x, y, from) in [
        (min.x + r, min.y + r, PI),
        (max.x - r, min.y + r, -FRAC_PI_2),
        (max.x - r, max.y - r, 0.0),
        (min.x + r, max.y - r, FRAC_PI_2),
    ] {
        dl.path_arc_to(Vec2::new(x, y), r, from, from + FRAC_PI_2, steps);
    }
}

/// A filled rectangle whose corners stay round at any size.
pub fn round_fill(dl: &mut DrawList, min: Vec2, max: Vec2, color: u32, radius: f32) {
    if max.x - min.x < 1.0 || max.y - min.y < 1.0 {
        return;
    }
    if radius < 1.0 {
        return dl.add_rect_filled(min, max, color);
    }
    outline(dl, min, max, radius);
    dl.path_fill_convex(color);
}

pub fn round_line(dl: &mut DrawList, min: Vec2, max: Vec2, color: u32, radius: f32, thick: f32) {
    // Centered on pixels, a thin line stays sharp.
    let half = Vec2::new(0.5, 0.5);
    outline(dl, min + half, max - half, radius);
    dl.path_stroke(color, DrawFlags::CLOSED, thick);
}

pub fn dot(dl: &mut DrawList, center: Vec2, radius: f32, color: u32) {
    dl.add_circle_filled_ex(center, radius, color, 20);
}

/// Text in the middle of a line of the given height.
pub(super) fn label_at(ctx: &mut Context, x: f32, top: f32, height: f32, color: u32, text: &str) {
    let atlas = ctx.fonts.clone();
    let y = (top + (height - atlas.font_size) * 0.5).round();
    let dl = ctx.current_draw_list_mut();
    dl.add_text_with_atlas(&atlas, Vec2::new(x.round(), y), color, text);
}

fn shown(label: &str) -> &str {
    label.split("##").next().unwrap_or_default()
}

/// Writes the name of a value on the left and leaves the rest of the line to its field.
/// Returns the id for that field.
fn name(ctx: &mut Context, label: &str) -> String {
    let text = shown(label).to_owned();
    if text.is_empty() {
        return label.to_owned();
    }
    let at = ctx.get_cursor_screen_pos();
    let width = ctx.get_content_region_avail().x;
    let own = (width * NAMES).clamp(64.0, 190.0);
    let high = ctx.get_frame_height();
    let dl = ctx.current_draw_list_mut();
    dl.push_clip_rect(at, Vec2::new(at.x + own - 6.0, at.y + high), true);
    label_at(ctx, at.x, at.y, high, TEXT, &text);
    ctx.current_draw_list_mut().pop_clip_rect();
    ctx.set_cursor_screen_pos(Vec2::new(at.x + own, at.y));
    ctx.set_next_item_width((width - own).max(24.0));
    format!("##{label}")
}

/// Checkbox with its name on the right.
pub fn toggle(ctx: &mut Context, label: &str, on: &mut bool) -> bool {
    let at = ctx.get_cursor_screen_pos();
    let high = ctx.get_frame_height();
    for slot in [
        Col::FrameBg,
        Col::FrameBgHovered,
        Col::FrameBgActive,
        Col::CheckMark,
    ] {
        ctx.push_style_color(slot, CLEAR);
    }
    let pressed = rimgui::checkbox(ctx, label, on);
    ctx.pop_style_color(4);
    if ctx.current_window().skip_items {
        return pressed;
    }
    let over = ctx.is_item_hovered(HoveredFlags::NONE);
    check(
        ctx,
        Vec2::new(at.x + 2.0, at.y + ((high - 15.0) * 0.5).round()),
        *on,
        over,
    );
    pressed
}

fn check(ctx: &mut Context, at: Vec2, on: bool, over: bool) {
    let end = Vec2::new(at.x + 15.0, at.y + 15.0);
    let dl = ctx.current_draw_list_mut();
    round_fill(dl, at, end, FIELD, 3.0);
    let edge = if over {
        c(101, 101, 101, 255)
    } else {
        c(33, 33, 33, 255)
    };
    round_line(dl, at, end, edge, 3.0, 1.0);
    if on {
        let p = |x: f32, y: f32| Vec2::new(at.x + x, at.y + y);
        let tick = [p(3.4, 7.8), p(6.4, 10.8), p(11.8, 4.4)];
        dl.add_polyline(&tick, BRIGHT, DrawFlags::NONE, 1.9);
    }
}

/// Checkbox whose name stands on the left, like the other values of a component.
pub fn property_toggle(ctx: &mut Context, label: &str, on: &mut bool) -> bool {
    let id = name(ctx, label);
    toggle(ctx, &id, on)
}

/// A thin track with a knob, and the value in a field beside it.
pub fn slider(ctx: &mut Context, label: &str, value: &mut f32, min: f32, max: f32) -> bool {
    const FIELD_WIDTH: f32 = 58.0;
    let id = name(ctx, label);
    let at = ctx.get_cursor_screen_pos();
    let width = ctx.calc_item_width();
    let high = ctx.get_frame_height();
    let track = (width - FIELD_WIDTH - 8.0).max(0.0);
    let mut changed = false;
    if track >= 40.0 {
        for slot in [
            Col::SliderGrab,
            Col::SliderGrabActive,
            Col::FrameBg,
            Col::FrameBgHovered,
            Col::FrameBgActive,
            Col::Text,
            Col::Border,
        ] {
            ctx.push_style_color(slot, CLEAR);
        }
        ctx.set_next_item_width(track);
        changed = rimgui::slider_float(ctx, &id, value, min, max);
        ctx.pop_style_color(7);
        if ctx.current_window().skip_items {
            return changed;
        }
        let active = ctx.is_item_active() || ctx.is_item_hovered(HoveredFlags::NONE);
        let share = ((*value - min) / (max - min).max(1e-9)).clamp(0.0, 1.0);
        let y = at.y + (high * 0.5).round();
        let x = at.x + 6.0 + (track - 12.0) * share;
        let dl = ctx.current_draw_list_mut();
        let (from, to) = (
            Vec2::new(at.x + 2.0, y - 1.0),
            Vec2::new(at.x + track - 2.0, y + 1.0),
        );
        dl.add_rect_filled(from, to, c(94, 94, 94, 255));
        let knob = if active {
            c(234, 234, 234, 255)
        } else {
            c(153, 153, 153, 255)
        };
        dot(dl, Vec2::new(x, y), 5.6, knob);
        ctx.same_line_ex(0.0, 8.0);
        ctx.set_next_item_width(width - track - 8.0);
    } else {
        ctx.set_next_item_width(width);
    }
    let speed = ((max - min) / 300.0).max(0.001);
    rimgui::drag_float(ctx, &format!("{id}_value"), value, speed, min, max) || changed
}

pub fn drag(
    ctx: &mut Context,
    label: &str,
    value: &mut f32,
    speed: f32,
    min: f32,
    max: f32,
) -> bool {
    let id = name(ctx, label);
    rimgui::drag_float(ctx, &id, value, speed, min, max)
}

pub fn drag3(
    ctx: &mut Context,
    label: &str,
    value: &mut [f32; 3],
    speed: f32,
    min: f32,
    max: f32,
) -> bool {
    let id = name(ctx, label);
    rimgui::drag_float3(ctx, &id, value, speed, min, max)
}

pub fn color(ctx: &mut Context, label: &str, value: &mut [f32; 3]) -> bool {
    let id = name(ctx, label);
    // Leaves room for the swatch behind the three fields.
    let width = ctx.calc_item_width();
    ctx.set_next_item_width((width - ctx.get_frame_height() - 6.0).max(24.0));
    rimgui::color_edit3(ctx, &id, value)
}

/// Starts a list of choices. Close it with `rimgui::end_combo` if it is open.
pub fn begin_combo(ctx: &mut Context, label: &str, now: &str) -> bool {
    let id = name(ctx, label);
    rimgui::begin_combo(ctx, &id, now)
}

/// Full-width list row. Returns whether it was clicked.
pub fn row(ctx: &mut Context, label: &str, selected: bool, height: f32) -> bool {
    let clicked = bare_row(ctx, &format!("##row_{label}"), selected, height);
    let (min, max) = (ctx.get_item_rect_min(), ctx.get_item_rect_max());
    let color = if selected { BRIGHT } else { TEXT };
    ctx.current_draw_list_mut().push_clip_rect(min, max, true);
    label_at(ctx, min.x + 6.0, min.y, max.y - min.y, color, shown(label));
    ctx.current_draw_list_mut().pop_clip_rect();
    clicked
}

pub fn selectable(ctx: &mut Context, label: &str, selected: bool) -> bool {
    row(ctx, label, selected, 20.0)
}

/// Only the highlight of a row, from one side of the panel to the other. The caller draws the
/// contents.
pub(super) fn bare_row(ctx: &mut Context, id: &str, selected: bool, height: f32) -> bool {
    for slot in [Col::Header, Col::HeaderHovered, Col::HeaderActive] {
        ctx.push_style_color(slot, CLEAR);
    }
    let clicked = rimgui::selectable_ex(ctx, id, selected, Vec2::new(0.0, height));
    ctx.pop_style_color(3);
    let over = ctx.is_item_hovered(HoveredFlags::NONE);
    if selected || over {
        let (min, max) = (ctx.get_item_rect_min(), ctx.get_item_rect_max());
        let window = ctx.current_window();
        let (left, right) = (window.pos.x + 1.0, window.pos.x + window.size.x - 1.0);
        let fill = if selected { SELECTED } else { HOVER };
        let dl = ctx.current_draw_list_mut();
        dl.push_clip_rect(Vec2::new(left, min.y), Vec2::new(right, max.y), true);
        dl.add_rect_filled(Vec2::new(left, min.y), Vec2::new(right, max.y), fill);
        dl.pop_clip_rect();
    }
    clicked
}

/// The triangle before a row with children. Returns whether it was clicked.
pub fn fold(ctx: &mut Context, id: &str, open: bool) -> bool {
    let at = ctx.get_cursor_screen_pos();
    let clicked = rimgui::invisible_button(ctx, id, Vec2::new(14.0, 20.0), ButtonFlags::NONE);
    let over = ctx.is_item_hovered(HoveredFlags::NONE);
    let color = if over { BRIGHT } else { QUIET };
    triangle(ctx, Vec2::new(at.x + 7.0, at.y + 10.0), open, color);
    clicked
}

fn triangle(ctx: &mut Context, center: Vec2, open: bool, color: u32) {
    let p = |x: f32, y: f32| Vec2::new(center.x + x, center.y + y);
    let [a, b, d] = if open {
        [p(-4.0, -2.0), p(4.0, -2.0), p(0.0, 3.0)]
    } else {
        [p(-2.0, -4.0), p(3.0, 0.0), p(-2.0, 4.0)]
    };
    ctx.current_draw_list_mut()
        .add_triangle_filled(a, b, d, color);
}

/// A toolbar button that stays pressed while it is on.
pub fn chip(ctx: &mut Context, label: &str, on: bool) -> bool {
    let wide = ctx.calc_text_size(label, true).x;
    let at = ctx.get_cursor_screen_pos();
    let size = Vec2::new(wide + 16.0, 20.0);
    let clicked = rimgui::invisible_button(ctx, label, size, ButtonFlags::NONE);
    let over = ctx.is_item_hovered(HoveredFlags::NONE);
    let dl = ctx.current_draw_list_mut();
    let fill = match (on, over) {
        (true, _) => PRESSED,
        (false, true) => BUTTON,
        (false, false) => PANEL,
    };
    round_fill(dl, at, at + size, fill, 3.0);
    label_at(
        ctx,
        at.x + 8.0,
        at.y,
        size.y,
        if on { BRIGHT } else { TEXT },
        shown(label),
    );
    clicked
}

/// The tabs on top of a panel. They take the whole first line of the window. Returns the one that
/// was clicked.
pub fn tabs(ctx: &mut Context, id: &str, labels: &[&str], on: usize) -> Option<usize> {
    let window = ctx.current_window();
    let (from, wide) = (window.pos, window.size.x);
    let padding = ctx.style.window_padding;
    let base = Vec2::new(from.x + wide, from.y + STRIP_HEIGHT);
    let dl = ctx.current_draw_list_mut();
    dl.push_clip_rect(from, base, false);
    dl.add_rect_filled(from, base, STRIP);
    let mut clicked = None;
    let mut x = from.x;
    for (i, label) in labels.iter().enumerate() {
        let size = Vec2::new(ctx.calc_text_size(label, false).x + 24.0, STRIP_HEIGHT);
        let at = Vec2::new(x, from.y);
        ctx.set_cursor_screen_pos(at);
        if rimgui::invisible_button(ctx, &format!("##{id}_{i}"), size, ButtonFlags::NONE) {
            clicked = Some(i);
        }
        let over = ctx.is_item_hovered(HoveredFlags::NONE);
        let dl = ctx.current_draw_list_mut();
        if i == on {
            dl.add_rect_filled(at, at + size, PANEL);
            dl.add_rect_filled(at, Vec2::new(at.x + size.x, at.y + 2.0), BLUE);
        } else if over {
            dl.add_rect_filled(at, at + size, c(48, 48, 48, 255));
        }
        let color = if i == on || over { BRIGHT } else { QUIET };
        label_at(
            ctx,
            x + 12.0,
            from.y + 1.0,
            STRIP_HEIGHT - 1.0,
            color,
            label,
        );
        x += size.x + 1.0;
    }
    ctx.current_draw_list_mut().pop_clip_rect();
    ctx.set_cursor_screen_pos(Vec2::new(from.x + padding.x, base.y + padding.y));
    clicked
}

/// A darker line of tools below the tabs. Continue with the tools; the next line is free again
/// after `toolbar_end`.
pub fn toolbar_begin(ctx: &mut Context) {
    let window = ctx.current_window();
    let (from, wide) = (window.pos, window.size.x);
    let top = from.y + STRIP_HEIGHT;
    let dl = ctx.current_draw_list_mut();
    dl.add_rect_filled(
        Vec2::new(from.x, top),
        Vec2::new(from.x + wide, top + 25.0),
        c(60, 60, 60, 255),
    );
    dl.add_rect_filled(
        Vec2::new(from.x, top + 25.0),
        Vec2::new(from.x + wide, top + 26.0),
        c(35, 35, 35, 255),
    );
    ctx.set_cursor_screen_pos(Vec2::new(from.x + 6.0, top + 3.0));
}

pub fn toolbar_end(ctx: &mut Context) {
    let from = ctx.current_window().pos;
    ctx.set_cursor_screen_pos(Vec2::new(from.x + 1.0, from.y + STRIP_HEIGHT + 26.0));
}

/// The bar that names a component. `keep` turns false when its cross is clicked. Returns whether
/// the component is unfolded.
pub(super) fn component(
    ctx: &mut Context,
    label: &str,
    icon: ObjectIcon,
    keep: Option<&mut bool>,
) -> bool {
    let window = ctx.current_window();
    let (left, wide) = (window.pos.x + 1.0, window.size.x - 2.0);
    let at = ctx.get_cursor_screen_pos();
    let high = 24.0;
    for slot in [
        Col::Header,
        Col::HeaderHovered,
        Col::HeaderActive,
        Col::Text,
    ] {
        ctx.push_style_color(slot, CLEAR);
    }
    let header = format!("##section_{label}");
    let removable = keep.is_some();
    let open = match keep {
        Some(keep) => rimgui::collapsing_header_closable(ctx, &header, keep, true),
        None => rimgui::collapsing_header_ex(ctx, &header, true),
    };
    ctx.pop_style_color(4);
    if ctx.current_window().skip_items {
        return open;
    }
    let over = ctx.io.mouse_pos.y >= at.y
        && ctx.io.mouse_pos.y < at.y + high
        && ctx.io.mouse_pos.x >= left
        && ctx.io.mouse_pos.x < left + wide;
    let (from, to) = (Vec2::new(left, at.y), Vec2::new(left + wide, at.y + high));
    let dl = ctx.current_draw_list_mut();
    dl.push_clip_rect(from, to, true);
    dl.add_rect_filled(from, to, if over { HOVER } else { HEADER });
    dl.add_rect_filled(from, Vec2::new(to.x, from.y + 1.0), c(26, 26, 26, 255));
    triangle(ctx, Vec2::new(left + 12.0, at.y + 12.0), open, TEXT);
    object_icon(
        ctx.current_draw_list_mut(),
        Vec2::new(left + 31.0, at.y + 12.5),
        icon,
        false,
    );
    label_at(ctx, left + 46.0, at.y, high, BRIGHT, label);
    // Once more beside itself reads as bold.
    label_at(
        ctx,
        left + 46.0 + 1.0,
        at.y,
        high,
        c(238, 238, 238, 90),
        label,
    );
    if removable {
        let m = Vec2::new(to.x - 14.0, at.y + 12.5);
        let color = if over { BRIGHT } else { QUIET };
        let dl = ctx.current_draw_list_mut();
        for s in [1.0, -1.0] {
            let (a, b) = (
                Vec2::new(m.x - 3.5, m.y - 3.5 * s),
                Vec2::new(m.x + 3.5, m.y + 3.5 * s),
            );
            dl.add_line(a, b, color, 1.4);
        }
    }
    ctx.current_draw_list_mut().pop_clip_rect();
    ctx.set_cursor_screen_pos(Vec2::new(at.x, at.y + high + 4.0));
    open
}

/// Background of tools that float over the scene.
pub fn floating_bar(ctx: &mut Context, at: Vec2, size: Vec2) {
    let dl = ctx.current_draw_list_mut();
    round_fill(dl, at, at + size, PANEL, 4.0);
    round_line(dl, at, at + size, DARK, 4.0, 1.0);
}
