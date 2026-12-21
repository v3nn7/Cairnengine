//! Cairn editor theme and reusable widgets for RimGui.

use rimgui::{
    Col, Context, Vec2, Vec4, button_ex, collapsing_header_closable, collapsing_header_ex,
    drag_float, drag_float3, im_col32, text, text_colored,
};

const fn rgb(r: u8, g: u8, b: u8) -> Vec4 {
    Vec4::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

const CHROME: Vec4 = rgb(22, 26, 33);
const PANEL: Vec4 = rgb(34, 39, 48);
const INPUT: Vec4 = rgb(21, 26, 32);
const SURFACE: Vec4 = rgb(53, 62, 75);
const HOVER: Vec4 = rgb(58, 71, 83);
const SELECTED: Vec4 = rgb(38, 79, 74);
const ACCENT: Vec4 = rgb(113, 207, 183);
const BORDER: Vec4 = rgb(55, 65, 77);
const TEXT: Vec4 = rgb(234, 239, 244);
const MUTED: Vec4 = rgb(169, 180, 193);
const LIVE: Vec4 = rgb(146, 97, 49);

pub fn configure_theme(ctx: &mut Context) {
    let style = &mut ctx.style;
    style.window_rounding = 0.0;
    style.frame_rounding = 4.0;
    style.grab_rounding = 3.0;
    style.tab_rounding = 3.0;
    style.window_padding = Vec2::new(9.0, 7.0);
    style.frame_padding = Vec2::new(8.0, 4.0);
    style.item_spacing = Vec2::new(7.0, 5.0);
    style.window_border_size = 1.0;
    for (slot, color) in [
        (Col::WindowBg, PANEL),
        (Col::ChildBg, CHROME),
        (Col::PopupBg, PANEL),
        (Col::TitleBg, CHROME),
        (Col::TitleBgActive, CHROME),
        (Col::MenuBarBg, CHROME),
        (Col::Border, BORDER),
        (Col::Separator, BORDER),
        (Col::FrameBg, INPUT),
        (Col::FrameBgHovered, SURFACE),
        (Col::FrameBgActive, HOVER),
        (Col::Button, SURFACE),
        (Col::ButtonHovered, HOVER),
        (Col::ButtonActive, SELECTED),
        (Col::Header, SELECTED),
        (Col::HeaderHovered, HOVER),
        (Col::HeaderActive, SELECTED),
        (Col::Tab, CHROME),
        (Col::TabHovered, HOVER),
        (Col::TabSelected, SURFACE),
        (Col::SliderGrab, ACCENT),
        (Col::SliderGrabActive, ACCENT),
        (Col::CheckMark, ACCENT),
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
        im_col32(133, 144, 156, 255)
    } else {
        match icon {
            ObjectIcon::Camera => im_col32(156, 192, 242, 255),
            ObjectIcon::Light => im_col32(242, 190, 113, 255),
            ObjectIcon::Model => im_col32(134, 219, 194, 255),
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
    let clicked = rimgui::selectable_ex(
        ctx,
        &format!("##entity_{id}"),
        selected,
        Vec2::new(0.0, 24.0),
    );
    let end = ctx.get_item_rect_max();
    let atlas = ctx.fonts.clone();
    let draw = ctx.current_draw_list_mut();
    object_icon(
        draw,
        Vec2::new(draw_at.x + 11.0, draw_at.y + 12.0),
        icon,
        muted,
    );
    let start_text = Vec2::new(draw_at.x + 27.0, draw_at.y + 4.0);
    if end.x > start_text.x {
        draw.push_clip_rect(start_text, end, true);
        let color = if muted {
            im_col32(150, 162, 177, 255)
        } else {
            im_col32(234, 239, 244, 255)
        };
        draw.add_text_with_atlas(&atlas, start_text, color, name);
        draw.pop_clip_rect();
    }
    clicked
}

fn section(ctx: &mut Context, label: &str, icon: ObjectIcon, keep: Option<&mut bool>) -> bool {
    let header = format!("##section_{label}");
    let start = ctx.get_cursor_screen_pos();
    let height = ctx.get_frame_height();
    let width = ctx.get_content_region_avail().x;
    let closable = keep.is_some();
    ctx.push_style_color(Col::Header, SURFACE);
    ctx.push_style_color(Col::HeaderHovered, HOVER);
    let open = if let Some(keep) = keep {
        collapsing_header_closable(ctx, &header, keep, true)
    } else {
        collapsing_header_ex(ctx, &header, true)
    };
    ctx.pop_style_color(2);
    let text_pos = Vec2::new(
        start.x + 51.0,
        start.y + (height - ctx.fonts.font_size) * 0.5,
    );
    let end_x = start.x + width - if closable { height } else { 6.0 };
    if end_x > text_pos.x {
        let atlas = ctx.fonts.clone();
        let draw = ctx.current_draw_list_mut();
        object_icon(
            draw,
            Vec2::new(start.x + 37.0, start.y + height * 0.5),
            icon,
            false,
        );
        draw.push_clip_rect(text_pos, Vec2::new(end_x, start.y + height), true);
        draw.add_text_with_atlas(&atlas, text_pos, im_col32(234, 239, 244, 255), label);
        draw.pop_clip_rect();
    }
    if open {
        ctx.spacing();
    }
    open
}

pub fn component_header(ctx: &mut Context, label: &str, keep: &mut bool) -> bool {
    let icon = match label {
        "Mesh Renderer" | "Box Collider" => ObjectIcon::Mesh,
        "Camera" => ObjectIcon::Camera,
        "Light" => ObjectIcon::Light,
        _ => ObjectIcon::Component,
    };
    section(ctx, label, icon, Some(keep))
}

pub fn transform_header(ctx: &mut Context) -> bool {
    section(ctx, "Transform", ObjectIcon::Transform, None)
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
    let label_width = 66.0;
    let available = ctx.get_content_region_avail().x;
    if available < 238.0 {
        return drag_float3(ctx, label, values, speed, min, max);
    }
    let spacing = 5.0;
    let axis_width = 11.0;
    let width = ((available - label_width) / 3.0 - 2.0 * spacing - axis_width).floor();
    ctx.push_id_str(label);
    let origin = ctx.get_cursor_screen_pos();
    text(ctx, label);
    ctx.same_line_ex(0.0, 0.0);
    ctx.set_cursor_screen_pos(Vec2::new(
        origin.x + label_width,
        ctx.get_cursor_screen_pos().y,
    ));
    let mut changed = false;
    for (index, ((axis, tint), value)) in [
        ("X", im_col32(246, 145, 142, 255)),
        ("Y", im_col32(141, 206, 154, 255)),
        ("Z", im_col32(143, 191, 244, 255)),
    ]
    .into_iter()
    .zip(values)
    .enumerate()
    {
        if index != 0 {
            ctx.same_line_ex(0.0, spacing);
        }
        text_colored(ctx, tint, axis);
        ctx.same_line_ex(0.0, spacing);
        ctx.push_id_int(index as i32);
        ctx.set_next_item_width(width);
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
}

/// Draw the workspace title and live scene status around the playback controls.
pub fn workspace_bar(
    ctx: &mut Context,
    width: f32,
    scene: &str,
    playing: bool,
    paused: bool,
    dirty: bool,
) -> Option<TransportAction> {
    ctx.set_cursor_pos(Vec2::new(12.0, 8.0));
    let origin = ctx.get_cursor_screen_pos();
    if width >= 480.0 {
        text_colored(ctx, im_col32(132, 220, 196, 255), "Cairn");
        if width >= 640.0 {
            ctx.same_line_ex(0.0, 16.0);
            let name = if dirty {
                format!("{scene} *")
            } else {
                scene.to_owned()
            };
            let clip_min = ctx.get_cursor_screen_pos();
            let atlas = ctx.fonts.clone();
            let draw = ctx.current_draw_list_mut();
            draw.push_clip_rect(
                clip_min,
                Vec2::new(origin.x + width * 0.5 - 130.0, clip_min.y + 24.0),
                true,
            );
            draw.add_text_with_atlas(&atlas, clip_min, im_col32(225, 233, 241, 255), &name);
            draw.pop_clip_rect();
        }
        let (mode, dot) = match (playing, paused) {
            (true, true) => ("Paused", im_col32(243, 181, 115, 255)),
            (true, false) => ("Playing", im_col32(132, 220, 196, 255)),
            _ => ("Editing", im_col32(164, 180, 202, 255)),
        };
        let x = origin.x + width - ctx.calc_text_size(mode, false).x - 30.0;
        let atlas = ctx.fonts.clone();
        let draw = ctx.current_draw_list_mut();
        draw.add_circle_filled(Vec2::new(x - 9.0, origin.y + 8.0), 3.0, dot);
        draw.add_text_with_atlas(&atlas, Vec2::new(x, origin.y), dot, mode);
    }
    transport_controls(ctx, width, playing, paused)
}

fn transport_controls(
    ctx: &mut Context,
    width: f32,
    playing: bool,
    paused: bool,
) -> Option<TransportAction> {
    let size = Vec2::new(40.0, 28.0);
    let gap = 2.0;
    ctx.set_cursor_pos(Vec2::new(
        ((width - 3.0 * size.x - 2.0 * gap) * 0.5).max(0.0),
        2.0,
    ));
    let start = ctx.get_cursor_screen_pos();
    let dl = ctx.current_draw_list_mut();
    dl.add_rect_filled_ex(
        Vec2::new(start.x - 4.0, start.y - 3.0),
        Vec2::new(
            start.x + 3.0 * size.x + 2.0 * gap + 4.0,
            start.y + size.y + 3.0,
        ),
        im_col32(15, 20, 27, 255),
        7.0,
        rimgui::DrawFlags::NONE,
    );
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
        if active {
            ctx.push_style_color(Col::Button, LIVE);
        }
        if button_ex(ctx, &format!("##transport_{i}"), size) {
            result = Some(action);
        }
        if active {
            ctx.pop_style_color(1);
        }
        let tint = if active {
            im_col32(255, 230, 202, 255)
        } else {
            im_col32(225, 233, 241, 255)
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

/// Draw transform tools as a group, with text labels when the viewport has room.
pub fn viewport_tools(
    ctx: &mut Context,
    selected: Option<ViewportTool>,
    show_labels: bool,
) -> Option<ViewportTool> {
    let mut clicked = None;
    for (index, (tool, label, tip)) in [
        (ViewportTool::Move, "Move", "Move (W)"),
        (ViewportTool::Rotate, "Rotate", "Rotate (E)"),
        (ViewportTool::Scale, "Scale", "Scale (R)"),
    ]
    .into_iter()
    .enumerate()
    {
        if index != 0 {
            ctx.same_line_ex(0.0, 3.0);
        }
        let pos = ctx.get_cursor_screen_pos();
        let width = if show_labels {
            38.0 + ctx.calc_text_size(label, false).x
        } else {
            34.0
        };
        let active = selected == Some(tool);
        if active {
            ctx.push_style_color(Col::Button, SELECTED);
        }
        if button_ex(ctx, &format!("##viewport_{label}"), Vec2::new(width, 26.0)) {
            clicked = Some(tool);
        }
        if active {
            ctx.pop_style_color(1);
        }
        if ctx.is_item_hovered(rimgui::HoveredFlags::NONE) {
            rimgui::set_tooltip(ctx, tip);
        }

        let tint = if active {
            im_col32(151, 234, 211, 255)
        } else {
            im_col32(224, 233, 245, 255)
        };
        let atlas = ctx.fonts.clone();
        let text_y = pos.y + (26.0 - atlas.font_size) * 0.5;
        let p = |x, y| Vec2::new(pos.x + 17.0 + x, pos.y + 13.0 + y);
        let dl = ctx.current_draw_list_mut();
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
        if show_labels {
            dl.add_text_with_atlas(&atlas, Vec2::new(pos.x + 31.0, text_y), tint, label);
        }
    }
    clicked
}
