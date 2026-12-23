//! Small procedural scenes used in both the picker and quick-start cards.
//! All drawing is local to the Hub. No thumbnails need loading from disk.

use cairn_tools::ProjectTemplate;
use rimgui::{DrawList, Rect, Vec2, im_col32};

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    im_col32(r, g, b, 255)
}

/// An isometric box, anchored at the centre of the top face.
pub fn block(dl: &mut DrawList, p: Vec2, r: f32, h: f32, [top, left, right]: [u32; 3]) {
    let a = p - Vec2::new(r, 0.0);
    let b = p - Vec2::new(0.0, r * 0.48);
    let c = p + Vec2::new(r, 0.0);
    let d = p + Vec2::new(0.0, r * 0.48);
    let down = Vec2::new(0.0, h);
    dl.add_convex_poly_filled(&[a, d, d + down, a + down], left);
    dl.add_convex_poly_filled(&[d, c, c + down, d + down], right);
    dl.add_convex_poly_filled(&[a, b, c, d], top);
}

pub fn preview(dl: &mut DrawList, rect: Rect, template: ProjectTemplate) {
    use ProjectTemplate::*;
    let (sky, glow, far, near) = match template {
        Cairn3DDemo => (
            rgb(38, 36, 96),
            rgb(173, 145, 254),
            rgb(87, 77, 158),
            rgb(51, 49, 104),
        ),
        Empty3DWorld => (
            rgb(13, 55, 76),
            rgb(103, 215, 213),
            rgb(37, 117, 132),
            rgb(25, 73, 94),
        ),
        Playground => (
            rgb(97, 44, 85),
            rgb(255, 175, 117),
            rgb(179, 90, 101),
            rgb(102, 54, 81),
        ),
    };
    dl.push_clip_rect(rect.min, rect.max, true);
    let w = rect.width();
    let h = rect.height();
    let point = |x, y| rect.min + Vec2::new(w * x, h * y);
    dl.add_rect_filled_multi_color(rect.min, rect.max, sky, sky, glow, glow);
    let sun = point(0.70, 0.51);
    for (radius, alpha) in [(0.42, 12), (0.31, 20), (0.19, 228)] {
        dl.add_circle_filled_ex(sun, h * radius, im_col32(255, 247, 222, alpha), 40);
    }
    for (i, x) in [0.07, 0.21, 0.28, 0.43, 0.58, 0.82, 0.93]
        .iter()
        .enumerate()
    {
        let p = point(*x, 0.07 + (i * 5 % 7) as f32 * 0.055);
        dl.add_circle_filled(
            p,
            if i % 2 == 0 { 1.3 } else { 0.9 },
            im_col32(245, 247, 255, 160),
        );
    }
    // Two layered silhouettes framing the horizon.
    for (heights, color) in [
        ([0.54, 0.40, 0.61, 0.49, 0.66, 0.55, 0.63, 0.36, 0.56], far),
        ([0.44, 0.65, 0.56, 0.71, 0.72, 0.66, 0.72, 0.62, 0.42], near),
    ] {
        for (i, pair) in heights.windows(2).enumerate() {
            let x = i as f32 / 8.0;
            let x2 = x + 0.125;
            dl.add_convex_poly_filled(
                &[
                    point(x, pair[0]),
                    point(x2, pair[1]),
                    point(x2, 1.0),
                    point(x, 1.0),
                ],
                color,
            );
        }
    }
    let floor = rgb(21, 24, 46);
    dl.add_rect_filled_multi_color(point(0.0, 0.73), rect.max, near, near, floor, floor);
    let wire = im_col32(213, 232, 255, 58);
    for n in -9..=9 {
        let x = n as f32 * 0.09;
        dl.add_line(point(0.5 + x * 0.35, 0.73), point(0.5 + x, 1.0), wire, 1.0);
    }
    for y in [0.74, 0.78, 0.85, 0.96] {
        dl.add_line(point(0.0, y), point(1.0, y), wire, 1.0);
    }
    match template {
        Cairn3DDemo => {
            let stone = [rgb(219, 212, 255), rgb(55, 52, 123), rgb(151, 137, 249)];
            for (x, y, r, height) in [
                (0.25, 0.52, 0.10, 0.25),
                (0.36, 0.27, 0.16, 0.53),
                (0.48, 0.44, 0.12, 0.39),
                (0.56, 0.61, 0.09, 0.18),
            ] {
                block(dl, point(x, y), h * r, h * height, stone);
            }
        }
        Empty3DWorld => {
            let p = point(0.48, 0.47);
            let r = h * 0.23;
            let color = rgb(188, 255, 251);
            let side = Vec2::new(r, 0.0);
            let depth = Vec2::new(0.0, r * 0.48);
            let down = Vec2::new(0.0, r);
            let corners = [p - side, p - depth, p + side, p + depth];
            for (i, &a) in corners.iter().enumerate() {
                let b = corners[(i + 1) % 4];
                dl.add_line(a, b, color, 1.5);
                dl.add_line(a, a + down, if i == 1 { wire } else { color }, 1.5);
                dl.add_line(a + down, b + down, if i < 2 { wire } else { color }, 1.5);
            }
        }
        Playground => {
            let coral = [rgb(255, 212, 152), rgb(169, 66, 81), rgb(255, 122, 88)];
            block(dl, point(0.32, 0.69), h * 0.16, h * 0.15, coral);
            block(dl, point(0.53, 0.54), h * 0.23, h * 0.25, coral);
            block(dl, point(0.68, 0.72), h * 0.12, h * 0.10, coral);
            block(
                dl,
                point(0.39, 0.28),
                h * 0.11,
                h * 0.11,
                [rgb(255, 253, 215), rgb(255, 151, 33), rgb(255, 207, 81)],
            );
        }
    }
    dl.pop_clip_rect();
}
