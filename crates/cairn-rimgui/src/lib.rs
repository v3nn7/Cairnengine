//! Cairn editor theme and reusable widgets for RimGui.

mod chrome;
mod controls;
pub use chrome::{eyebrow, identity, status, view_badge};
pub use controls::{
    STRIP_HEIGHT, begin_combo, chip, color, dot, drag, drag3, floating_bar, fold, palette,
    property_toggle, round_fill, round_line, row, selectable, slider, tabs, toggle, toolbar_begin,
    toolbar_end,
};

use rimgui::{Col, Context, Vec2, Vec4, button_ex, drag_float, im_col32, text_colored};

const fn rgb(r: u8, g: u8, b: u8) -> Vec4 {
    Vec4::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

const DARK: Vec4 = rgb(25, 25, 25);
const PANEL: Vec4 = rgb(56, 56, 56);
const FIELD: Vec4 = rgb(42, 42, 42);
const BUTTON: Vec4 = rgb(88, 88, 88);
const HOVER: Vec4 = rgb(103, 103, 103);
const SELECTED: Vec4 = rgb(44, 93, 135);
const ACCENT: Vec4 = rgb(76, 146, 214);
const BORDER: Vec4 = rgb(33, 33, 33);
const TEXT: Vec4 = rgb(210, 210, 210);
const MUTED: Vec4 = rgb(150, 150, 150);

pub fn configure_theme(ctx: &mut Context) {
    let style = &mut ctx.style;
    style.window_rounding = 0.0;
    style.child_rounding = 0.0;
    style.popup_rounding = 3.0;
    style.frame_rounding = 3.0;
    style.grab_rounding = 3.0;
    style.scrollbar_rounding = 5.0;
    style.scrollbar_size = 11.0;
    style.tab_rounding = 0.0;
    style.window_padding = Vec2::new(8.0, 6.0);
    style.frame_padding = Vec2::new(6.0, 3.0);
    style.item_spacing = Vec2::new(6.0, 4.0);
    style.window_border_size = 0.0;
    style.frame_border_size = 1.0;
    for (slot, color) in [
        (Col::WindowBg, PANEL),
        (Col::ChildBg, PANEL),
        (Col::PopupBg, rgb(48, 48, 48)),
        (Col::TitleBg, rgb(40, 40, 40)),
        (Col::TitleBgActive, rgb(40, 40, 40)),
        (Col::MenuBarBg, DARK),
        (Col::Border, BORDER),
        (Col::Separator, BORDER),
        (Col::FrameBg, FIELD),
        (Col::FrameBgHovered, rgb(48, 48, 48)),
        (Col::FrameBgActive, FIELD),
        (Col::Button, BUTTON),
        (Col::ButtonHovered, HOVER),
        (Col::ButtonActive, rgb(70, 96, 124)),
        (Col::Header, SELECTED),
        (Col::HeaderHovered, rgb(69, 69, 69)),
        (Col::HeaderActive, SELECTED),
        (Col::Tab, rgb(40, 40, 40)),
        (Col::TabHovered, rgb(69, 69, 69)),
        (Col::TabSelected, PANEL),
        (Col::TabSelectedOverline, ACCENT),
        (Col::ScrollbarBg, rgb(53, 53, 53)),
        (Col::ScrollbarGrab, rgb(95, 95, 95)),
        (Col::ScrollbarGrabHovered, rgb(112, 112, 112)),
        (Col::SeparatorHovered, ACCENT),
        (Col::NavCursor, ACCENT),
        (Col::SliderGrab, rgb(153, 153, 153)),
        (Col::SliderGrabActive, rgb(234, 234, 234)),
        (Col::CheckMark, rgb(238, 238, 238)),
        (Col::Text, TEXT),
        (Col::TextDisabled, MUTED),
    ] {
        style.colors[slot as usize] = color;
    }
}

#[derive(Clone, Copy)]
pub enum ObjectIcon {
    Mesh,
    Model,
    Camera,
    Light,
    Empty,
    Transform,
    Component,
}

/// Draw small vector glyphs without relying on glyph availability in the editor font.
fn object_icon(draw: &mut rimgui::DrawList, center: Vec2, icon: ObjectIcon, muted: bool) {
    let tint = if muted {
        im_col32(128, 129, 139, 255)
    } else {
        match icon {
            ObjectIcon::Camera => im_col32(156, 192, 242, 255),
            ObjectIcon::Light => im_col32(242, 190, 113, 255),
            ObjectIcon::Model => im_col32(122, 178, 226, 255),
            ObjectIcon::Transform => im_col32(183, 166, 242, 255),
            _ => im_col32(171, 187, 209, 255),
        }
    };
    let p = |x, y| Vec2::new(center.x + x, center.y + y);
    let line = |draw: &mut rimgui::DrawList, points: &[Vec2]| {
        draw.add_polyline(points, tint, rimgui::DrawFlags::NONE, 1.4);
    };
    match icon {
        ObjectIcon::Mesh | ObjectIcon::Model => {
            line(
                draw,
                &[
                    p(0.0, -7.0),
                    p(7.0, -3.5),
                    p(7.0, 4.0),
                    p(0.0, 7.5),
                    p(-7.0, 4.0),
                    p(-7.0, -3.5),
                    p(0.0, -7.0),
                ],
            );
            line(draw, &[p(-7.0, -3.5), p(0.0, 0.0), p(7.0, -3.5)]);
            line(draw, &[p(0.0, 0.0), p(0.0, 7.5)]);
        }
        ObjectIcon::Camera => {
            draw.add_rect_ex(
                p(-7.0, -4.5),
                p(3.0, 4.5),
                tint,
                1.5,
                rimgui::DrawFlags::NONE,
                1.4,
            );
            line(
                draw,
                &[p(3.0, -1.5), p(7.0, -4.5), p(7.0, 4.5), p(3.0, 1.5)],
            );
        }
        ObjectIcon::Light => {
            draw.add_circle(center, 3.8, tint);
            for (dx, dy) in [
                (1.0, 0.0),
                (0.0, 1.0),
                (-1.0, 0.0),
                (0.0, -1.0),
                (0.71, 0.71),
                (0.71, -0.71),
                (-0.71, 0.71),
                (-0.71, -0.71),
            ] {
                draw.add_line(p(dx * 5.7, dy * 5.7), p(dx * 8.0, dy * 8.0), tint, 1.1);
            }
        }
        ObjectIcon::Empty => {
            draw.add_circle(center, 6.0, tint);
            draw.add_circle_filled(center, 1.8, tint);
        }
        ObjectIcon::Transform => {
            line(draw, &[p(-6.0, 5.0), p(0.0, 0.0), p(7.0, 4.0)]);
            line(draw, &[p(0.0, 0.0), p(0.0, -7.0)]);
            line(draw, &[p(-2.2, -4.6), p(0.0, -7.0), p(2.2, -4.6)]);
        }
        ObjectIcon::Component => {
            draw.add_rect_ex(
                p(-6.0, -6.0),
                p(6.0, 6.0),
                tint,
                2.0,
                rimgui::DrawFlags::NONE,
                1.4,
            );
            line(draw, &[p(-3.0, -1.5), p(3.0, -1.5)]);
            line(draw, &[p(-3.0, 2.0), p(3.0, 2.0)]);
        }
    }
}

pub fn hierarchy_row(
    ctx: &mut Context,
    id: u64,
    name: &str,
    icon: ObjectIcon,
    selected: bool,
    muted: bool,
) -> bool {
    let draw_at = ctx.get_cursor_screen_pos();
    let clicked = controls::bare_row(ctx, &format!("##entity_{id}"), selected, 20.0);
    let end = ctx.get_item_rect_max();
    let atlas = ctx.fonts.clone();
    let draw = ctx.current_draw_list_mut();
    object_icon(
        draw,
        Vec2::new(draw_at.x + 9.0, draw_at.y + 10.0),
        icon,
        muted,
    );
    let start_text = Vec2::new(
        draw_at.x + 23.0,
        (draw_at.y + (20.0 - atlas.font_size) * 0.5).round(),
    );
    if end.x > start_text.x {
        draw.push_clip_rect(start_text, end, true);
        let color = if muted {
            im_col32(150, 151, 161, 255)
        } else {
            im_col32(238, 238, 242, 255)
        };
        draw.add_text_with_atlas(&atlas, start_text, color, name);
        draw.pop_clip_rect();
    }
    clicked
}

pub fn component_header(ctx: &mut Context, label: &str, keep: &mut bool) -> bool {
    let icon = match label {
        "Mesh Renderer" | "Box Collider" => ObjectIcon::Mesh,
        "Camera" => ObjectIcon::Camera,
        "Light" => ObjectIcon::Light,
        _ => ObjectIcon::Component,
    };
    controls::component(ctx, label, icon, Some(keep))
}

pub fn transform_header(ctx: &mut Context) -> bool {
    controls::component(ctx, "Transform", ObjectIcon::Transform, None)
}

/// The icon at the start of the line that names an object.
pub fn object_line(ctx: &mut Context, icon: ObjectIcon) {
    let at = ctx.get_cursor_screen_pos();
    let high = ctx.get_frame_height();
    let middle = Vec2::new(at.x + 10.0, at.y + high * 0.5);
    object_icon(ctx.current_draw_list_mut(), middle, icon, false);
    ctx.set_cursor_screen_pos(Vec2::new(at.x + 25.0, at.y));
}

/// Edit three coordinates with distinct axis labels and one aligned property name.
pub fn transform_row(
    ctx: &mut Context,
    label: &str,
    values: &mut [f32; 3],
    speed: f32,
    min: f32,
    max: f32,
) -> bool {
    const AXIS: f32 = 14.0;
    const GAP: f32 = 4.0;
    let at = ctx.get_cursor_screen_pos();
    let width = ctx.get_content_region_avail().x;
    let high = ctx.get_frame_height();
    let own = (width * 0.26).clamp(54.0, 110.0);
    let each = ((width - own) / 3.0).floor();
    controls::label_at(ctx, at.x, at.y, high, palette::TEXT, label);
    ctx.push_id_str(label);
    let mut changed = false;
    for (index, (axis, value)) in ["X", "Y", "Z"].into_iter().zip(values).enumerate() {
        let x = at.x + own + each * index as f32;
        controls::label_at(ctx, x + 2.0, at.y, high, palette::QUIET, axis);
        if index > 0 {
            ctx.same_line_ex(0.0, 0.0);
        }
        ctx.set_cursor_screen_pos(Vec2::new(x + AXIS, at.y));
        ctx.push_id_int(index as i32);
        ctx.set_next_item_width((each - AXIS - GAP).max(20.0));
        changed |= drag_float(ctx, "##value", value, speed, min, max);
        ctx.pop_id();
    }
    ctx.pop_id();
    changed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportAction {
    TogglePlay,
    TogglePause,
    Step,
    /// Opens the assistant, or leaves it.
    Assistant,
}

/// The menus above the line with playback.
pub const MENU_HEIGHT: f32 = 24.0;
pub const BAR_HEIGHT: f32 = MENU_HEIGHT + 32.0;

/// What the bar at the top says about the scene.
pub struct Workspace<'a> {
    pub width: f32,
    pub scene: &'a str,
    pub playing: bool,
    pub paused: bool,
    pub dirty: bool,
    pub assistant: bool,
    /// The assistant is at work.
    pub busy: bool,
}

/// Draws playback, the state of the scene and the way to the assistant beside the menus.
pub fn workspace_bar(ctx: &mut Context, bar: &Workspace) -> Option<TransportAction> {
    let asked = chrome::state(ctx, bar);
    let middle = ((bar.width - 102.0) * 0.5).round();
    let action = transport_controls(ctx, middle, bar.playing, bar.paused);
    asked.then_some(TransportAction::Assistant).or(action)
}

fn transport_controls(
    ctx: &mut Context,
    left: f32,
    playing: bool,
    paused: bool,
) -> Option<TransportAction> {
    let size = Vec2::new(34.0, 22.0);
    let gap = 0.0;
    ctx.set_cursor_screen_pos(Vec2::new(left, MENU_HEIGHT + 5.0));
    ctx.push_style_color(Col::Button, PANEL);
    let mut result = None;
    for (i, (action, label, active)) in [
        (
            TransportAction::TogglePlay,
            if playing { "Stop" } else { "Play" },
            playing,
        ),
        (
            TransportAction::TogglePause,
            if paused { "Resume" } else { "Pause" },
            paused,
        ),
        (TransportAction::Step, "Step one frame", false),
    ]
    .into_iter()
    .enumerate()
    {
        if i != 0 {
            ctx.same_line_ex(0.0, gap);
        }
        let pos = ctx.get_cursor_screen_pos();
        let enabled = i == 0 || (playing && (i == 1 || paused));
        ctx.begin_disabled(!enabled);
        if active {
            ctx.push_style_color(Col::Button, rgb(70, 96, 124));
        }
        if button_ex(ctx, &format!("##transport_{i}"), size) && enabled {
            result = Some(action);
        }
        if active {
            ctx.pop_style_color(1);
        }
        ctx.end_disabled();
        let tint = if !enabled {
            im_col32(113, 121, 136, 255)
        } else if active {
            im_col32(255, 230, 202, 255)
        } else {
            im_col32(226, 226, 232, 255)
        };
        let point = |x, y| Vec2::new(pos.x + size.x * 0.5 + x, pos.y + size.y * 0.5 + y);
        let dl = ctx.current_draw_list_mut();
        match i {
            0 if playing => dl.add_rect_filled(point(-5.0, -5.0), point(5.0, 5.0), tint),
            1 if !paused => {
                dl.add_rect_filled(point(-5.0, -5.0), point(-2.0, 5.0), tint);
                dl.add_rect_filled(point(2.0, -5.0), point(5.0, 5.0), tint);
            }
            _ => {
                if i == 2 {
                    dl.add_rect_filled(point(5.0, -6.0), point(7.0, 6.0), tint);
                }
                dl.add_triangle_filled(point(-5.0, -6.0), point(4.0, 0.0), point(-5.0, 6.0), tint);
            }
        }
        if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
            rimgui::set_tooltip(ctx, label);
        }
    }
    ctx.pop_style_color(1);
    result
}

/// Compact object type and identifier line for the Inspector.
pub fn object_metadata(ctx: &mut Context, kind: &str, id: u64) {
    text_colored(ctx, im_col32(137, 219, 194, 255), kind);
    ctx.same_line_ex(0.0, 12.0);
    rimgui::text_disabled(ctx, &format!("#{id:04}"));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewportTool {
    Move,
    Rotate,
    Scale,
}

/// Size of the panel with the transform tools.
pub const TOOLS: Vec2 = Vec2 { x: 34.0, y: 94.0 };

/// Transform tools below each other on a small panel over the scene.
pub fn viewport_tools(
    ctx: &mut Context,
    at: Vec2,
    selected: Option<ViewportTool>,
) -> Option<ViewportTool> {
    let mut clicked = None;
    const SIDE: f32 = TOOLS.x - 6.0;
    controls::floating_bar(ctx, at, TOOLS);
    for (index, (tool, tip)) in [
        (ViewportTool::Move, "Move (W)"),
        (ViewportTool::Rotate, "Rotate (E)"),
        (ViewportTool::Scale, "Scale (R)"),
    ]
    .into_iter()
    .enumerate()
    {
        let pos = Vec2::new(at.x + 3.0, at.y + 3.0 + index as f32 * (SIDE + 2.0));
        ctx.set_cursor_screen_pos(pos);
        let size = Vec2::new(SIDE, SIDE);
        if rimgui::invisible_button(ctx, tip, size, rimgui::ButtonFlags::NONE) {
            clicked = Some(tool);
        }
        let over = ctx.is_item_hovered(rimgui::HoveredFlags::NONE);
        if over {
            rimgui::set_tooltip(ctx, tip);
        }
        let on = selected == Some(tool);
        let tint = im_col32(226, 226, 226, 255);
        let p = |x, y| Vec2::new(pos.x + SIDE * 0.5 + x, pos.y + SIDE * 0.5 + y);
        let dl = ctx.current_draw_list_mut();
        if on || over {
            let fill = if on {
                palette::PRESSED
            } else {
                palette::BUTTON
            };
            round_fill(dl, pos, pos + size, fill, 3.0);
        }
        match tool {
            ViewportTool::Move => {
                dl.add_line(p(-8.0, 0.0), p(8.0, 0.0), tint, 1.5);
                dl.add_line(p(0.0, -8.0), p(0.0, 8.0), tint, 1.5);
                for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    dl.add_triangle_filled(
                        p(dx * 9.0, dy * 9.0),
                        p(dx * 4.5 - dy * 2.7, dy * 4.5 + dx * 2.7),
                        p(dx * 4.5 + dy * 2.7, dy * 4.5 - dx * 2.7),
                        tint,
                    );
                }
            }
            ViewportTool::Rotate => {
                let arc: [Vec2; 20] = std::array::from_fn(|i| {
                    let a = 0.42 - i as f32 * 0.275;
                    p(a.cos() * 7.0, a.sin() * 7.0)
                });
                dl.add_polyline(&arc, tint, rimgui::DrawFlags::NONE, 1.6);
                dl.add_triangle_filled(p(8.0, 4.0), p(4.0, 0.5), p(8.5, -1.5), tint);
            }
            ViewportTool::Scale => {
                dl.add_rect_ex(
                    p(-7.0, -7.0),
                    p(6.0, 6.0),
                    tint,
                    1.7,
                    rimgui::DrawFlags::NONE,
                    1.2,
                );
                dl.add_line(p(-4.0, 4.0), p(5.5, -5.5), tint, 1.5);
                dl.add_rect_filled(p(3.0, -8.5), p(8.5, -3.0), tint);
            }
        }
    }
    clicked
}
