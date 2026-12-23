//! Small, clipped drawing primitives for the native editor. No additional textures or font assets.
use super::{ObjectIcon, object_icon};
use rimgui::{Context, DrawFlags as F, Vec2, im_col32 as c};

const WHITE: u32 = c(232, 239, 244, 255);
const QUIET: u32 = c(144, 164, 179, 255);
const MINT: u32 = c(123, 224, 193, 255);
const INK: u32 = c(15, 21, 28, 255);
const EDGE: u32 = c(52, 68, 78, 255);

fn rounded(dl: &mut rimgui::DrawList, x: f32, y: f32, w: f32, h: f32, col: u32, r: f32) {
    dl.add_rect_filled_ex(Vec2::new(x, y), Vec2::new(x + w, y + h), col, r, F::NONE);
}

pub(super) fn brand(
    ctx: &mut Context,
    width: f32,
    scene: &str,
    playing: bool,
    paused: bool,
    dirty: bool,
) {
    let p = ctx.get_cursor_screen_pos();
    let x = p.x;
    let y = p.y;
    let narrow = width < 780.0;
    let status = if playing {
        if paused { "PAUSED" } else { "PLAY MODE" }
    } else if dirty {
        "UNSAVED"
    } else {
        "EDIT MODE"
    };
    let col = if playing || dirty {
        c(245, 198, 120, 255)
    } else {
        MINT
    };
    let status_w = ctx.calc_text_size(status, false).x + 32.0;
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    // A three-piece cairn, deliberately legible at 1x.
    rounded(dl, x, y - 2.0, 29.0, 29.0, c(28, 66, 59, 255), 6.0);
    for (dx, dy, w, col) in [
        (7.0, 17.0, 17.0, MINT),
        (8.0, 12.0, 13.0, c(146, 229, 205, 255)),
        (12.0, 7.0, 8.0, c(186, 247, 226, 255)),
    ] {
        rounded(dl, x + dx, y + dy, w, 3.8, col, 1.9);
    }
    dl.add_text_with_atlas(&atlas, Vec2::new(x + 39.0, y + 3.0), WHITE, "CAIRN");
    if !narrow {
        dl.add_text_with_atlas(&atlas, Vec2::new(x + 89.0, y + 3.0), QUIET, "ENGINE");
        dl.add_line(
            Vec2::new(x + 155.0, y + 2.0),
            Vec2::new(x + 155.0, y + 22.0),
            EDGE,
            1.0,
        );
        dl.push_clip_rect(
            Vec2::new(x + 172.0, y),
            Vec2::new((width * 0.5 - 88.0).max(x + 172.0), y + 25.0),
            true,
        );
        dl.add_text_with_atlas(&atlas, Vec2::new(x + 172.0, y + 3.0), WHITE, scene);
        dl.pop_clip_rect();
    }
    let sx = width - status_w - 15.0;
    rounded(dl, sx, y - 1.0, status_w, 25.0, c(24, 38, 44, 255), 12.5);
    dl.add_circle_filled(Vec2::new(sx + 11.0, y + 11.5), 3.0, col);
    dl.add_text_with_atlas(&atlas, Vec2::new(sx + 20.0, y + 3.0), col, status);
}

/// Compact two-line identity block. The title is clipped before its optional right-hand badge.
pub fn identity(ctx: &mut Context, kicker: &str, title: &str, detail: &str, icon: ObjectIcon) {
    let p = ctx.get_cursor_screen_pos();
    let w = ctx.get_content_region_avail().x.max(1.0);
    let dh = ctx.calc_text_size(detail, false).x;
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    rounded(dl, p.x, p.y, w, 54.0, c(30, 40, 49, 255), 5.0);
    rounded(dl, p.x, p.y + 9.0, 2.0, 35.0, MINT, 1.0);
    rounded(
        dl,
        p.x + 10.0,
        p.y + 12.0,
        30.0,
        30.0,
        c(24, 35, 42, 255),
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

pub fn eyebrow(ctx: &mut Context, label: &str, detail: &str) {
    let p = ctx.get_cursor_screen_pos();
    let w = ctx.get_content_region_avail().x;
    let dw = ctx.calc_text_size(detail, false).x;
    let lw = ctx.calc_text_size(label, false).x;
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    dl.add_text_with_atlas(&atlas, p, QUIET, label);
    let x = p.x + w - dw;
    if x > p.x + lw + 26.0 {
        dl.add_line(
            Vec2::new(p.x + lw + 10.0, p.y + 8.0),
            Vec2::new(x - 8.0, p.y + 8.0),
            EDGE,
            1.0,
        );
        dl.add_text_with_atlas(&atlas, Vec2::new(x, p.y), QUIET, detail);
    }
    ctx.dummy(Vec2::new(w, 17.0));
}

/// Non-interactive information badges: never steal selection clicks from the scene.
pub fn view_badge(
    ctx: &mut Context,
    min: Vec2,
    max: Vec2,
    projection: &str,
    selection: Option<&str>,
) {
    let w = max.x - min.x;
    if w < 265.0 || max.y - min.y < 90.0 {
        return;
    }
    let x = min.x + 12.0;
    let y = max.y - 33.0;
    let sw = ctx.calc_text_size(projection, false).x + 28.0;
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    rounded(dl, x, y, sw, 23.0, c(13, 20, 27, 222), 5.0);
    dl.add_circle_filled(Vec2::new(x + 10.0, y + 11.5), 2.7, MINT);
    dl.add_text_with_atlas(&atlas, Vec2::new(x + 18.0, y + 4.0), WHITE, projection);
    if let Some(name) = selection.filter(|_| w > 390.0) {
        let section = min.x + sw + 31.0;
        let width = (max.x - section - 35.0).clamp(0.0, 180.0);
        if width > 50.0 {
            dl.push_clip_rect(
                Vec2::new(section, y),
                Vec2::new(section + width, y + 23.0),
                true,
            );
            dl.add_text_with_atlas(&atlas, Vec2::new(section + 1.0, y + 5.0), INK, name);
            dl.add_text_with_atlas(&atlas, Vec2::new(section, y + 4.0), WHITE, name);
            dl.pop_clip_rect();
        }
    }
}

pub fn status(ctx: &mut Context, w: f32, path: &str, objects: usize, projection: &str, fps: f32) {
    let p = ctx.get_cursor_screen_pos();
    let atlas = ctx.fonts.clone();
    let dl = ctx.current_draw_list_mut();
    rounded(dl, p.x, p.y + 3.0, 3.0, 12.0, MINT, 1.5);
    dl.add_text_with_atlas(&atlas, Vec2::new(p.x + 10.0, p.y), QUIET, "DOCUMENT");
    dl.push_clip_rect(
        Vec2::new(p.x + 91.0, p.y),
        Vec2::new((w - 270.0).max(p.x + 92.0), p.y + 21.0),
        true,
    );
    dl.add_text_with_atlas(&atlas, Vec2::new(p.x + 91.0, p.y), WHITE, path);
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
