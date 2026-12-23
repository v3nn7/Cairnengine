//! Procedural vector icons rendered onto [`rimgui::DrawList`] for Cairn Hub.
//!
//! All icon primitives are resolution-independent and derive their geometry
//! solely from `center`, `radius` / `size`, and `color` (packed RGBA8 `u32` via
//! [`rimgui::im_col32`]).

use rimgui::{DrawFlags, DrawList, Vec2, im_col32, im_col32_a, im_col32_b, im_col32_g, im_col32_r};

/// Scales the alpha channel of a packed `IM_COL32` color by `factor` in `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn scale_alpha(color: u32, factor: f32) -> u32 {
    let r = im_col32_r(color);
    let g = im_col32_g(color);
    let b = im_col32_b(color);
    let a = ((im_col32_a(color) as f32) * factor.clamp(0.0, 1.0)).round() as u8;
    im_col32(r, g, b, a)
}

/// A shared 16 px grid for navigation and project actions.
#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    None,
    Grid,
    Add,
    Folder,
    Layers,
    People,
    Update,
    Launch,
    Theme,
    Search,
    Pin,
    Play,
    Close,
    Check,
    Sort,
    Arrow,
    Back,
}

impl Icon {
    pub fn draw(self, dl: &mut DrawList, center: Vec2, color: u32) {
        let p = |x, y| center.floor() + Vec2::new(x, y);
        let line = |dl: &mut DrawList, a, b| dl.add_line(a, b, color, 1.75);
        match self {
            Self::None => {}
            Self::Grid => {
                for x in [-7.0, 1.0] {
                    for y in [-7.0, 1.0] {
                        dl.add_rect_filled_ex(
                            p(x, y),
                            p(x + 6.0, y + 6.0),
                            color,
                            1.5,
                            DrawFlags::ROUND_CORNERS_ALL,
                        );
                    }
                }
            }
            Self::Add => {
                line(dl, p(-6.0, 0.0), p(6.0, 0.0));
                line(dl, p(0.0, -6.0), p(0.0, 6.0));
            }
            Self::Folder => draw_folder_icon(dl, center, 17.0, color),
            Self::Layers => draw_versions_icon(dl, center, 19.0, color),
            Self::People => draw_collab_icon(dl, center, 21.0, color),
            Self::Update => draw_update_icon(dl, center, 17.0, color),
            Self::Launch => {
                line(dl, p(-5.0, 5.0), p(5.0, -5.0));
                line(dl, p(-4.0, -5.0), p(6.0, -5.0));
                line(dl, p(5.0, -5.0), p(5.0, 4.0));
            }
            Self::Theme => {
                dl.add_circle_ex(center, 7.0, color, 24, 1.25);
                let half: [Vec2; 13] = std::array::from_fn(|i| {
                    let angle = std::f32::consts::PI * (i as f32 / 12.0 + 0.5);
                    p(6.0 * angle.cos(), 6.0 * angle.sin())
                });
                dl.add_convex_poly_filled(&half, color);
            }
            Self::Search => {
                dl.add_circle_ex(p(-1.5, -1.5), 5.5, color, 20, 1.5);
                line(dl, p(2.0, 2.0), p(6.0, 6.0));
            }
            Self::Pin => {
                line(dl, p(0.0, -7.0), p(7.0, 0.0));
                line(dl, p(1.0, -6.0), p(-3.0, -3.0));
                line(dl, p(6.0, -1.0), p(3.0, 3.0));
                line(dl, p(-5.0, -5.0), p(5.0, 5.0));
                line(dl, p(0.0, 0.0), p(-6.0, 6.0));
            }
            Self::Play => dl.add_triangle_filled(p(-4.0, -6.0), p(6.0, 0.0), p(-4.0, 6.0), color),
            Self::Close => {
                line(dl, p(-4.0, -4.0), p(4.0, 4.0));
                line(dl, p(-4.0, 4.0), p(4.0, -4.0));
            }
            Self::Check => {
                line(dl, p(-6.0, 0.0), p(-2.0, 4.0));
                line(dl, p(-2.0, 4.0), p(6.0, -4.0));
            }
            Self::Sort => {
                for (n, len) in [13.0, 9.0, 5.0].iter().enumerate() {
                    let y = n as f32 * 4.0 - 4.0;
                    line(dl, p(-6.0, y), p(len - 6.0, y));
                }
            }
            Self::Arrow | Self::Back => {
                let dir = if self == Self::Arrow { 1.0 } else { -1.0 };
                line(dl, p(-6.0 * dir, 0.0), p(6.0 * dir, 0.0));
                line(dl, p(1.0 * dir, -5.0), p(6.0 * dir, 0.0));
                line(dl, p(1.0 * dir, 5.0), p(6.0 * dir, 0.0));
            }
        }
    }
}

/// Computes the axis-aligned bounding box `(min, max)` of a triangle's three vertices.
#[inline]
#[must_use]
pub fn triangle_bounds(p1: Vec2, p2: Vec2, p3: Vec2) -> (Vec2, Vec2) {
    let min = Vec2::new(p1.x.min(p2.x).min(p3.x), p1.y.min(p2.y).min(p3.y));
    let max = Vec2::new(p1.x.max(p2.x).max(p3.x), p1.y.max(p2.y).max(p3.y));
    (min, max)
}

/// Computes `[apex, bottom_right, bottom_left]` vertices for the Cairn logo capstone triangle.
///
/// All vertices lie strictly within `[center.x - radius, center.x + radius]` and
/// `[center.y - radius, center.y + radius]`. Returns `[center; 3]` if `radius <= 0.0`.
#[inline]
#[must_use]
pub fn cairn_capstone_triangle(center: Vec2, radius: f32) -> [Vec2; 3] {
    if radius <= 0.0 {
        return [center, center, center];
    }
    let apex = Vec2::new(center.x, center.y - radius * 0.86);
    let base_y = center.y - radius * 0.22;
    let half_w = radius * 0.34;
    let bottom_right = Vec2::new(center.x + half_w, base_y);
    let bottom_left = Vec2::new(center.x - half_w, base_y);
    [apex, bottom_right, bottom_left]
}

/// Computes `[top_left, bottom_right, bottom_left]` vertices for the folder tab bevel triangle.
///
/// All vertices lie strictly within the `size x size` square centered at `center`.
#[inline]
#[must_use]
pub fn folder_tab_bridge_triangle(center: Vec2, size: f32) -> [Vec2; 3] {
    if size <= 0.0 {
        return [center, center, center];
    }
    let x0 = center.x - size * 0.44;
    let y0 = center.y - size * 0.38;
    let tab_end_x = x0 + size * 0.36;
    let slope_end_x = x0 + size * 0.50;
    let tab_top_y = y0 + size * 0.04;
    let body_top_y = y0 + size * 0.18;
    [
        Vec2::new(tab_end_x, tab_top_y),
        Vec2::new(slope_end_x, body_top_y),
        Vec2::new(tab_end_x, body_top_y),
    ]
}

/// Computes `[apex, bottom_right, bottom_left]` vertices for the update icon's upward arrowhead.
///
/// All vertices lie strictly within the `size x size` square centered at `center`.
#[inline]
#[must_use]
pub fn update_arrow_triangle(center: Vec2, size: f32) -> [Vec2; 3] {
    if size <= 0.0 {
        return [center, center, center];
    }
    let apex = Vec2::new(center.x, center.y - size * 0.24);
    let base_y = center.y - size * 0.02;
    let half_w = size * 0.19;
    [
        apex,
        Vec2::new(center.x + half_w, base_y),
        Vec2::new(center.x - half_w, base_y),
    ]
}

/// Draws the stacked-stone Cairn emblem centered at `center` within `radius`.
pub fn draw_cairn_logo(dl: &mut DrawList, center: Vec2, radius: f32, color: u32) {
    if radius <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    // Subtle framing ring around the stone stack.
    dl.add_circle_ex(center, radius * 0.96, scale_alpha(color, 0.28), 40, 1.0);

    // Top triangular capstone.
    let [apex, br, bl] = cairn_capstone_triangle(center, radius);
    dl.add_triangle_filled(apex, br, bl, color);

    // Middle balanced stone.
    let mid_half_w = radius * 0.54;
    let mid_min = Vec2::new(center.x - mid_half_w, center.y - radius * 0.12);
    let mid_max = Vec2::new(center.x + mid_half_w, center.y + radius * 0.24);
    dl.add_rect_filled_ex(
        mid_min,
        mid_max,
        scale_alpha(color, 0.88),
        (radius * 0.16).max(1.0),
        DrawFlags::ROUND_CORNERS_ALL,
    );

    // Wide foundation stone.
    let base_half_w = radius * 0.76;
    let base_min = Vec2::new(center.x - base_half_w, center.y + radius * 0.34);
    let base_max = Vec2::new(center.x + base_half_w, center.y + radius * 0.74);
    dl.add_rect_filled_ex(
        base_min,
        base_max,
        scale_alpha(color, 0.74),
        (radius * 0.18).max(1.0),
        DrawFlags::ROUND_CORNERS_ALL,
    );
}

/// Draws a two-tone folder icon centered at `center` with overall extent `size`.
pub fn draw_folder_icon(dl: &mut DrawList, center: Vec2, size: f32, color: u32) {
    if size <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    let half_w = size * 0.44;
    let half_h = size * 0.38;
    let x0 = center.x - half_w;
    let x1 = center.x + half_w;
    let y0 = center.y - half_h;
    let y1 = center.y + half_h;
    let rounding = (size * 0.10).max(1.0);
    let tab_col = scale_alpha(color, 0.72);

    // Folder top-left tab and sloped shoulder.
    dl.add_rect_filled_ex(
        Vec2::new(x0, y0),
        Vec2::new(x0 + size * 0.38, y0 + size * 0.20),
        tab_col,
        (size * 0.08).max(1.0),
        DrawFlags::ROUND_CORNERS_TOP,
    );
    let [t1, t2, t3] = folder_tab_bridge_triangle(center, size);
    dl.add_triangle_filled(t1, t2, t3, tab_col);

    // Main folder pocket.
    dl.add_rect_filled_ex(
        Vec2::new(x0, y0 + size * 0.16),
        Vec2::new(x1, y1),
        color,
        rounding,
        DrawFlags::ROUND_CORNERS_ALL,
    );
}

/// Draws a Git branch icon (trunk, angled branch, and three commit nodes) centered at `center`.
pub fn draw_git_icon(dl: &mut DrawList, center: Vec2, size: f32, color: u32) {
    if size <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    let stroke = (size * 0.10).max(1.2);
    let node_r = (size * 0.11).max(1.5);

    let trunk_top = Vec2::new(center.x - size * 0.22, center.y - size * 0.28);
    let trunk_bot = Vec2::new(center.x - size * 0.22, center.y + size * 0.28);
    let branch_node = Vec2::new(center.x + size * 0.22, center.y - size * 0.10);
    let branch_elbow = Vec2::new(center.x + size * 0.04, center.y + size * 0.14);

    // Trunk and branch segments.
    dl.add_line(trunk_top, trunk_bot, color, stroke);
    dl.add_line(branch_node, branch_elbow, color, stroke);
    dl.add_line(branch_elbow, trunk_bot, color, stroke);

    // Commit nodes with crisp outer ring accents.
    for node in [trunk_top, trunk_bot, branch_node] {
        dl.add_circle_filled_ex(node, node_r, color, 12);
        dl.add_circle_ex(node, node_r + 0.75, scale_alpha(color, 0.45), 12, 1.0);
    }
}

/// Draws a two-person collaboration icon centered at `center` with overall extent `size`.
pub fn draw_collab_icon(dl: &mut DrawList, center: Vec2, size: f32, color: u32) {
    if size <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    let back_col = scale_alpha(color, 0.68);

    // Secondary person (offset right and slightly smaller).
    let back_head = Vec2::new(center.x + size * 0.19, center.y - size * 0.13);
    dl.add_circle_filled_ex(back_head, (size * 0.12).max(1.2), back_col, 16);
    dl.add_rect_filled_ex(
        Vec2::new(center.x + size * 0.02, center.y + size * 0.05),
        Vec2::new(center.x + size * 0.39, center.y + size * 0.31),
        back_col,
        (size * 0.14).max(1.0),
        DrawFlags::ROUND_CORNERS_TOP,
    );

    // Primary person (foreground left).
    let front_head = Vec2::new(center.x - size * 0.13, center.y - size * 0.18);
    dl.add_circle_filled_ex(front_head, (size * 0.15).max(1.5), color, 16);
    dl.add_rect_filled_ex(
        Vec2::new(center.x - size * 0.38, center.y + size * 0.03),
        Vec2::new(center.x + size * 0.12, center.y + size * 0.34),
        color,
        (size * 0.16).max(1.0),
        DrawFlags::ROUND_CORNERS_TOP,
    );
}

/// Draws a stacked-layers versions icon centered at `center` with overall extent `size`.
pub fn draw_versions_icon(dl: &mut DrawList, center: Vec2, size: f32, color: u32) {
    if size <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    let rounding = (size * 0.06).max(1.0);

    // Top active version card.
    dl.add_rect_filled_ex(
        Vec2::new(center.x - size * 0.36, center.y - size * 0.32),
        Vec2::new(center.x + size * 0.36, center.y - size * 0.12),
        color,
        rounding,
        DrawFlags::ROUND_CORNERS_ALL,
    );

    // Middle archived version card.
    dl.add_rect_filled_ex(
        Vec2::new(center.x - size * 0.28, center.y - size * 0.04),
        Vec2::new(center.x + size * 0.28, center.y + size * 0.14),
        scale_alpha(color, 0.78),
        rounding,
        DrawFlags::ROUND_CORNERS_ALL,
    );

    // Bottom archived version card.
    dl.add_rect_filled_ex(
        Vec2::new(center.x - size * 0.20, center.y + size * 0.22),
        Vec2::new(center.x + size * 0.20, center.y + size * 0.38),
        scale_alpha(color, 0.56),
        rounding,
        DrawFlags::ROUND_CORNERS_ALL,
    );
}

/// Draws a circular update badge with an upward arrow centered at `center`.
pub fn draw_update_icon(dl: &mut DrawList, center: Vec2, size: f32, color: u32) {
    if size <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    // Outer circle outline.
    dl.add_circle_ex(center, (size * 0.42).max(1.0), color, 24, 1.25);

    // Upward arrow shaft + filled triangle head.
    let stroke = (size * 0.10).max(1.2);
    dl.add_line(
        Vec2::new(center.x, center.y - size * 0.04),
        Vec2::new(center.x, center.y + size * 0.24),
        color,
        stroke,
    );
    let [apex, br, bl] = update_arrow_triangle(center, size);
    dl.add_triangle_filled(apex, br, bl, color);
}

/// Draws a status indicator dot with a subtle outer ring centered at `center`.
pub fn draw_status_dot(dl: &mut DrawList, center: Vec2, radius: f32, color: u32) {
    if radius <= 0.0 || im_col32_a(color) == 0 {
        return;
    }

    dl.add_circle_ex(center, radius * 1.30, scale_alpha(color, 0.35), 16, 1.0);
    dl.add_circle_filled_ex(center, radius, color, 16);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[inline]
    fn twice_signed_area(p1: Vec2, p2: Vec2, p3: Vec2) -> f32 {
        (p2.x - p1.x) * (p3.y - p1.y) - (p2.y - p1.y) * (p3.x - p1.x)
    }

    #[test]
    fn cairn_capstone_triangle_bounds() {
        let centers = [
            Vec2::new(0.0, 0.0),
            Vec2::new(120.5, 84.25),
            Vec2::new(-32.0, 16.0),
        ];
        let radii = [8.0_f32, 16.0_f32, 32.0_f32];

        for &center in &centers {
            for &radius in &radii {
                let [apex, br, bl] = cairn_capstone_triangle(center, radius);
                let (min, max) = triangle_bounds(apex, br, bl);

                assert!(
                    min.x >= center.x - radius && max.x <= center.x + radius,
                    "x bounds [{}, {}] exceeded center.x +/- radius [{}, {}]",
                    min.x,
                    max.x,
                    center.x - radius,
                    center.x + radius
                );
                assert!(
                    min.y >= center.y - radius && max.y <= center.y + radius,
                    "y bounds [{}, {}] exceeded center.y +/- radius [{}, {}]",
                    min.y,
                    max.y,
                    center.y - radius,
                    center.y + radius
                );

                // Apex sits above the horizontal base and vertices are symmetric around center.x.
                assert!(apex.y < br.y && (br.y - bl.y).abs() < 1e-5);
                assert!((apex.x - center.x).abs() < 1e-5);
                assert!(((br.x - center.x) + (bl.x - center.x)).abs() < 1e-5);

                // Non-degenerate triangle area.
                assert!(twice_signed_area(apex, br, bl).abs() > 0.0);
            }
        }
    }

    #[test]
    fn icon_triangles_stay_within_size_bounds() {
        let center = Vec2::new(64.0, 48.0);
        for size in [12.0_f32, 20.0_f32, 36.0_f32] {
            let half = size * 0.5;
            for tri in [
                update_arrow_triangle(center, size),
                folder_tab_bridge_triangle(center, size),
            ] {
                let (min, max) = triangle_bounds(tri[0], tri[1], tri[2]);
                assert!(min.x >= center.x - half && max.x <= center.x + half);
                assert!(min.y >= center.y - half && max.y <= center.y + half);
                assert!(twice_signed_area(tri[0], tri[1], tri[2]).abs() > 0.0);
            }
        }
    }

    #[test]
    fn non_positive_extent_collapses_triangle_to_center() {
        let center = Vec2::new(10.0, 20.0);
        for extent in [0.0_f32, -5.0_f32] {
            let tri = cairn_capstone_triangle(center, extent);
            assert_eq!(tri, [center, center, center]);
            let (min, max) = triangle_bounds(tri[0], tri[1], tri[2]);
            assert_eq!(min, center);
            assert_eq!(max, center);
        }
    }
}
