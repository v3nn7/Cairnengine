//! Small, clipped drawing primitives for the native editor. No additional textures or font assets.
use super::{MENU_HEIGHT, ObjectIcon, Workspace, dot, object_icon, palette, round_fill};
use rimgui::{Context, Vec2, im_col32 as c};

const WHITE: u32 = c(232, 232, 232, 255);
const QUIET: u32 = c(150, 150, 150, 255);
const MINT: u32 = c(76, 146, 214, 255);
const INK: u32 = c(42, 42, 42, 255);

fn rounded(dl: &mut rimgui::DrawList, x: f32, y: f32, w: f32, h: f32, col: u32, r: f32) {
    round_fill(dl, Vec2::new(x, y), Vec2::new(x + w, y + h), col, r);
}

/// Name and state of the scene on the left and the button of the assistant on the right. Returns
/// whether that button was pressed.
pub(super) fn state(ctx: &mut Context, bar: &Workspace) -> bool {
    let (word, color) = match (bar.playing, bar.paused, bar.dirty) {
        (true, true, _) => ("Paused", c(245, 198, 120, 255)),
        (true, false, _) => ("Playing", c(122, 190, 250, 255)),
        (false, _, true) => ("Unsaved changes", c(245, 198, 120, 255)),
        _ => ("Saved", QUIET),
    };
    let atlas = ctx.fonts.clone();
    let y = (MENU_HEIGHT + (32.0 - atlas.font_size) * 0.5).round();
    let size = Vec2::new(54.0, 22.0);
    let at = Vec2::new(bar.width - size.x - 8.0, MENU_HEIGHT + 5.0);
    ctx.set_cursor_screen_pos(at);
    let none = rimgui::ButtonFlags::NONE;
    let clicked = rimgui::invisible_button(ctx, "##open_assistant", size, none);
    let over = ctx.is_item_hovered(rimgui::HoveredFlags::NONE);
    if over {
        rimgui::set_tooltip(ctx, "Chat with the built-in assistant");
    }
    let fill = match (bar.assistant, over) {
        (true, _) => palette::PRESSED,
        (false, true) => c(103, 103, 103, 255),
        (false, false) => palette::BUTTON,
    };
    let dl = ctx.current_draw_list_mut();
    rounded(dl, at.x, at.y, size.x, size.y, fill, 3.0);
    sparkle(dl, Vec2::new(at.x + 16.0, at.y + 11.0), 6.0, WHITE);
    dl.add_text_with_atlas(&atlas, Vec2::new(at.x + 28.0, y), WHITE, "AI");
    if bar.busy {
        dot(
            dl,
            Vec2::new(at.x + size.x - 3.0, at.y + 3.0),
            3.5,
            c(255, 190, 92, 255),
        );
    }
    let name = atlas.calc_text_size(bar.scene).x;
    if name + 190.0 < bar.width * 0.5 {
        dl.add_text_with_atlas(&atlas, Vec2::new(12.0, y), WHITE, bar.scene);
        dot(dl, Vec2::new(name + 27.0, MENU_HEIGHT + 16.0), 2.8, color);
        dl.add_text_with_atlas(&atlas, Vec2::new(name + 36.0, y), color, word);
    }
    clicked
}

/// A star with four points and hollow sides.
fn sparkle(dl: &mut rimgui::DrawList, center: Vec2, size: f32, color: u32) {
    let waist = size * 0.3;
    for (x, y) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
        let tip = Vec2::new(center.x + x * size, center.y + y * size);
        let side = |s: f32| {
            let (a, b) = (x - y * s, y + x * s);
            Vec2::new(center.x + a * waist * 0.8, center.y + b * waist * 0.8)
        };
        dl.add_triangle_filled(tip, side(1.0), side(-1.0), color);
        dl.add_triangle_filled(center, side(1.0), side(-1.0), color);
    }
}

/// Compact two-line identity block. The title is clipped before its optional right-hand badge.
pub fn identity(ctx: &mut Context, kicker: &str, title: &str, detail: &str, icon: ObjectIcon) {
    let p = ctx.get_cursor_screen_pos();
    let w = ctx.get_content_region_avail().x.max(1.0);
    let dh = ctx.calc_text_size(detail, false).x;
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    rounded(
        dl,
        p.x + 10.0,
        p.y + 12.0,
        30.0,
        30.0,
        c(23, 23, 26, 255),
        5.0,
    );
    object_icon(dl, Vec2::new(p.x + 25.0, p.y + 27.0), icon, false);
    let show_badge = w > 190.0 && !detail.is_empty();
    let text_end = p.x + w - if show_badge { dh + 26.0 } else { 7.0 };
    if text_end > p.x + 50.0 {
        dl.push_clip_rect(
            Vec2::new(p.x + 49.0, p.y + 2.0),
            Vec2::new(text_end, p.y + 51.0),
            true,
        );
        dl.add_text_with_atlas(&atlas, Vec2::new(p.x + 49.0, p.y + 8.0), QUIET, kicker);
        dl.add_text_with_atlas(&atlas, Vec2::new(p.x + 49.0, p.y + 28.0), WHITE, title);
        dl.pop_clip_rect();
    }
    if show_badge {
        let bx = p.x + w - dh - 20.0;
        rounded(dl, bx, p.y + 16.0, dh + 14.0, 22.0, INK, 4.0);
        dl.add_text_with_atlas(&atlas, Vec2::new(bx + 7.0, p.y + 19.0), MINT, detail);
    }
    ctx.dummy(Vec2::new(w, 54.0));
}

/// Heading of a group of values.
pub fn eyebrow(ctx: &mut Context, label: &str, detail: &str) {
    let p = ctx.get_cursor_screen_pos();
    let w = ctx.get_content_region_avail().x;
    let mut letters = label.chars();
    let first = letters.next().map(String::from).unwrap_or_default();
    let label = first + &letters.as_str().to_lowercase();
    let atlas = ctx.fonts.clone();
    let y = p.y + 2.0;
    let dl = ctx.current_draw_list_mut();
    dl.add_text_with_atlas(&atlas, Vec2::new(p.x, y), WHITE, &label);
    dl.add_text_with_atlas(
        &atlas,
        Vec2::new(p.x + 1.0, y),
        c(232, 232, 232, 80),
        &label,
    );
    let x = p.x + w - atlas.calc_text_size(detail).x;
    if x > p.x + atlas.calc_text_size(&label).x + 12.0 {
        dl.add_text_with_atlas(&atlas, Vec2::new(x, y), QUIET, detail);
    }
    ctx.dummy(Vec2::new(w, atlas.font_size + 5.0));
}

/// Kind of projection below the axes in the corner of the scene.
pub fn view_badge(ctx: &mut Context, min: Vec2, max: Vec2, projection: &str) {
    if max.x - min.x < 265.0 || max.y - min.y < 130.0 {
        return;
    }
    let atlas = ctx.fonts.clone();
    let x = max.x - 44.0 - atlas.calc_text_size(projection).x * 0.5;
    let at = Vec2::new(x.round(), min.y + 84.0);
    let dl = ctx.current_draw_list_mut();
    let shade = Vec2::new(at.x + 1.0, at.y + 1.0);
    dl.add_text_with_atlas(&atlas, shade, c(20, 20, 20, 170), projection);
    dl.add_text_with_atlas(&atlas, at, WHITE, projection);
}

pub fn status(ctx: &mut Context, w: f32, path: &str, objects: usize, projection: &str, fps: f32) {
    let p = ctx.get_cursor_screen_pos();
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    let end = Vec2::new((w - 270.0).max(p.x + 2.0), p.y + 21.0);
    dl.push_clip_rect(p, end, true);
    dl.add_text_with_atlas(&atlas, Vec2::new(p.x + 2.0, p.y), QUIET, path);
    dl.pop_clip_rect();
    if w >= 630.0 {
        let unit = if objects == 1 { "object" } else { "objects" };
        let perf = if fps.is_finite() && fps >= 1.0 {
            format!("{fps:.0} FPS")
        } else {
            "FPS pending".into()
        };
        let s = format!("{objects} {unit}   /   {projection}   /   {perf}");
        dl.add_text_with_atlas(
            &atlas,
            Vec2::new(w - atlas.calc_text_size(&s).x - 12.0, p.y),
            QUIET,
            &s,
        );
    }
}
