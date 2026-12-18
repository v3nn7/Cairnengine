//! Unreal-style viewport HUD overlay: corner telemetry pills, gizmo badge,
//! and snap-grid indicator rendered directly through an [`egui::Painter`].
//!
//! Styled to match Cairn's dark graphite slate palette with translucent
//! frosted-dark pill backgrounds, hairline borders, and subtle color-coded
//! axis/performance accents.

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2,
    vec2,
};

// Cairn Graphite Dark translucent pill palette (matches cairn-editor theme).
const PILL_BG: Color32 = Color32::from_rgba_premultiplied(15, 18, 24, 198);
const PILL_BORDER: Color32 = Color32::from_rgba_premultiplied(74, 86, 108, 128);
const PILL_HIGHLIGHT: Color32 = Color32::from_rgba_premultiplied(226, 232, 240, 22);
const PILL_DIVIDER: Color32 = Color32::from_rgba_premultiplied(138, 148, 166, 72);

const TEXT_PRIMARY: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const TEXT_MUTED: Color32 = Color32::from_rgb(138, 148, 166); // #8A94A6
const ACCENT_BLUE: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5

// Performance status dot colors.
const FPS_GOOD: Color32 = Color32::from_rgb(64, 201, 132); // >= 55 FPS
const FPS_WARN: Color32 = Color32::from_rgb(240, 178, 66); // 30..55 FPS
const FPS_BAD: Color32 = Color32::from_rgb(235, 87, 87); // < 30 FPS

// Standard XYZ axis accent colors (Unreal/Blender/Godot convention).
const AXIS_X: Color32 = Color32::from_rgb(232, 88, 88);
const AXIS_Y: Color32 = Color32::from_rgb(104, 204, 108);
const AXIS_Z: Color32 = Color32::from_rgb(84, 156, 242);

// Layout constants.
const VIEWPORT_MARGIN: f32 = 10.0;
const PILL_HEIGHT: f32 = 24.0;
const PILL_PAD_X: f32 = 10.0;
const PILL_GAP: f32 = 6.0;
const ITEM_GAP: f32 = 8.0;
const LABEL_VALUE_GAP: f32 = 4.0;
const DOT_RADIUS: f32 = 3.2;
const PILL_RADIUS: u8 = 6;
const MIN_VIEWPORT_WIDTH: f32 = 180.0;
const MIN_VIEWPORT_HEIGHT: f32 = 96.0;

const FONT_SIZE_MAIN: f32 = 11.5;
const FONT_SIZE_LABEL: f32 = 10.5;

/// Telemetry and tool state displayed in the viewport corner HUD pills.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportOverlayInfo {
    /// Smoothed frames per second.
    pub fps: f32,
    /// Number of draw calls submitted for the current frame.
    pub draw_calls: u32,
    /// Total triangles rendered for the current frame.
    pub triangles: u64,
    /// World-space camera position `[x, y, z]`.
    pub cam_pos: [f32; 3],
    /// Name of the active viewport tool/gizmo (e.g. `"Select"`, `"Move"`, `"Rotate"`, `"Scale"`).
    pub tool_name: String,
    /// Name of the currently selected entity/actor, if any.
    pub selection_name: Option<String>,
}

impl Default for ViewportOverlayInfo {
    fn default() -> Self {
        Self {
            fps: 60.0,
            draw_calls: 0,
            triangles: 0,
            cam_pos: [0.0, 0.0, 0.0],
            tool_name: String::from("Select"),
            selection_name: None,
        }
    }
}

impl ViewportOverlayInfo {
    /// Creates a new [`ViewportOverlayInfo`] with the supplied values.
    pub fn new(
        fps: f32,
        draw_calls: u32,
        triangles: u64,
        cam_pos: [f32; 3],
        tool_name: impl Into<String>,
        selection_name: Option<String>,
    ) -> Self {
        Self {
            fps,
            draw_calls,
            triangles,
            cam_pos,
            tool_name: tool_name.into(),
            selection_name,
        }
    }
}

/// Configuration for the optional snap-grid and coordinate-space badge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapGridConfig {
    /// Position snap step in world units (`None` when disabled).
    pub grid_snap: Option<f32>,
    /// Rotation snap step in degrees (`None` when disabled).
    pub angle_snap: Option<f32>,
    /// Scale snap step (`None` when disabled).
    pub scale_snap: Option<f32>,
    /// `true` for World space, `false` for Local space.
    pub world_space: bool,
}

impl Default for SnapGridConfig {
    fn default() -> Self {
        Self {
            grid_snap: Some(1.0),
            angle_snap: Some(15.0),
            scale_snap: Some(0.25),
            world_space: true,
        }
    }
}

/// Draws crisp translucent Unreal-style telemetry pills in the corners of `rect`.
///
/// Layout:
/// - **Top-left**: active gizmo/tool badge (and optional selected actor pill).
/// - **Top-right**: FPS status dot, frame time (`ms`), draw calls (`DC`), and triangles (`TRIS`).
/// - **Bottom-left**: color-coded `X` / `Y` / `Z` camera coordinates.
/// - **Bottom-right**: compact viewport mode hint when space allows.
pub fn draw_viewport_hud(painter: &Painter, rect: Rect, info: &ViewportOverlayInfo) {
    if !rect.is_positive()
        || rect.width() < MIN_VIEWPORT_WIDTH
        || rect.height() < MIN_VIEWPORT_HEIGHT
    {
        return;
    }

    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let left_x = rect.left() + VIEWPORT_MARGIN;
    let right_x = rect.right() - VIEWPORT_MARGIN;
    let top_y = rect.top() + VIEWPORT_MARGIN;
    let bottom_y = rect.bottom() - VIEWPORT_MARGIN - PILL_HEIGHT;

    // --- Top-left: active tool & optional selection pill ---
    let tool_label = if info.tool_name.trim().is_empty() {
        "Select"
    } else {
        info.tool_name.trim()
    };
    let tool_segments = [
        PillSegment::dot(ACCENT_BLUE),
        PillSegment::label("TOOL"),
        PillSegment::value(tool_label),
    ];
    let tool_rect = draw_pill(&clipped, pos2(left_x, top_y), &tool_segments);

    if let Some(sel) = info
        .selection_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let sel_x = tool_rect.right() + PILL_GAP;
        let max_sel_right = right_x - 220.0;
        if sel_x + 70.0 < max_sel_right {
            let truncated = truncate_label(sel, 26);
            let sel_segments = [
                PillSegment::label("SEL"),
                PillSegment::value_colored(&truncated, ACCENT_BLUE),
            ];
            draw_pill(&clipped, pos2(sel_x, top_y), &sel_segments);
        }
    }

    // --- Top-right: frame telemetry pill (FPS, ms, draw calls, triangles) ---
    let clamped_fps = if info.fps.is_finite() && info.fps >= 0.0 {
        info.fps
    } else {
        0.0
    };
    let fps_color = fps_status_color(clamped_fps);
    let fps_text = format!("{clamped_fps:.0} FPS");
    let ms_text = if clamped_fps > 0.001 {
        format!("{:.1} ms", 1000.0 / clamped_fps)
    } else {
        "-- ms".to_owned()
    };
    let dc_text = format_count(u64::from(info.draw_calls));
    let tri_text = format_count(info.triangles);

    let telemetry_segments = [
        PillSegment::dot(fps_color),
        PillSegment::value_colored(&fps_text, TEXT_PRIMARY),
        PillSegment::muted(&ms_text),
        PillSegment::divider(),
        PillSegment::label("DC"),
        PillSegment::value(&dc_text),
        PillSegment::divider(),
        PillSegment::label("TRI"),
        PillSegment::value(&tri_text),
    ];
    let telemetry_width = measure_pill_width(&clipped, &telemetry_segments);
    let telemetry_x = (right_x - telemetry_width).max(tool_rect.right() + PILL_GAP);
    if telemetry_x + telemetry_width <= right_x + 1.0 {
        draw_pill(&clipped, pos2(telemetry_x, top_y), &telemetry_segments);
    }

    // --- Bottom-left: camera position pill ---
    let cam_x = format!("{:.1}", sanitize_coord(info.cam_pos[0]));
    let cam_y = format!("{:.1}", sanitize_coord(info.cam_pos[1]));
    let cam_z = format!("{:.1}", sanitize_coord(info.cam_pos[2]));
    let cam_segments = [
        PillSegment::label("CAM"),
        PillSegment::axis("X", AXIS_X, &cam_x),
        PillSegment::axis("Y", AXIS_Y, &cam_y),
        PillSegment::axis("Z", AXIS_Z, &cam_z),
    ];
    let cam_rect = draw_pill(&clipped, pos2(left_x, bottom_y), &cam_segments);

    // --- Bottom-right: subtle gizmo/selection status pill ---
    if rect.width() >= 420.0 {
        let hint_text = if info
            .selection_name
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            "W/E/R Transform  ·  F Focus"
        } else {
            "RMB Fly  ·  MMB Pan  ·  Wheel Zoom"
        };
        let hint_segments = [PillSegment::muted(hint_text)];
        let hint_width = measure_pill_width(&clipped, &hint_segments);
        let hint_x = right_x - hint_width;
        if hint_x > cam_rect.right() + PILL_GAP {
            draw_pill(&clipped, pos2(hint_x, bottom_y), &hint_segments);
        }
    }
}

/// Draws a compact translucent snap-grid & coordinate-space pill at the bottom-left
/// stacked directly above the camera telemetry pill.
pub fn draw_snap_grid_badge(painter: &Painter, rect: Rect, config: &SnapGridConfig) {
    if !rect.is_positive() || rect.width() < MIN_VIEWPORT_WIDTH || rect.height() < 140.0 {
        return;
    }

    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let x = rect.left() + VIEWPORT_MARGIN;
    let y = rect.bottom() - VIEWPORT_MARGIN - PILL_HEIGHT * 2.0 - PILL_GAP;

    let space_text = if config.world_space { "WORLD" } else { "LOCAL" };
    let grid_text = format_snap(config.grid_snap, "m");
    let angle_text = format_snap(config.angle_snap, "°");
    let scale_text = format_snap(config.scale_snap, "x");

    let segments = [
        PillSegment::dot(if config.world_space {
            ACCENT_BLUE
        } else {
            FPS_WARN
        }),
        PillSegment::value(space_text),
        PillSegment::divider(),
        PillSegment::label("GRID"),
        PillSegment::value(&grid_text),
        PillSegment::divider(),
        PillSegment::label("ROT"),
        PillSegment::value(&angle_text),
        PillSegment::divider(),
        PillSegment::label("SCL"),
        PillSegment::value(&scale_text),
    ];

    draw_pill(&clipped, pos2(x, y), &segments);
}

/// Draws a minimal Unreal-style 3D orientation triad inside a translucent circular badge.
///
/// `right`, `up`, and `forward` are unit camera basis vectors in screen-projected coordinates
/// (`x` right, `y` down-flipped internally, `z` depth toward viewer).
pub fn draw_orientation_gizmo(
    painter: &Painter,
    center: Pos2,
    radius: f32,
    axis_x_dir: [f32; 3],
    axis_y_dir: [f32; 3],
    axis_z_dir: [f32; 3],
) {
    if radius < 12.0 {
        return;
    }

    painter.circle_filled(center, radius, PILL_BG);
    painter.circle_stroke(center, radius, Stroke::new(1.0, PILL_BORDER));

    let arm = radius * 0.68;
    let mut axes = [
        ("X", AXIS_X, axis_x_dir),
        ("Y", AXIS_Y, axis_y_dir),
        ("Z", AXIS_Z, axis_z_dir),
    ];
    // Painter's algorithm: draw farthest axis first.
    axes.sort_by(|a, b| a.2[2].total_cmp(&b.2[2]));

    for (label, color, dir) in axes {
        let end = pos2(center.x + dir[0] * arm, center.y - dir[1] * arm);
        let alpha = if dir[2] >= 0.0 { 255 } else { 150 };
        let line_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        painter.line_segment([center, end], Stroke::new(2.0, line_color));
        painter.circle_filled(end, 6.5, line_color);
        painter.text(
            end,
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(8.5),
            Color32::from_rgb(12, 14, 18),
        );
    }

    painter.circle_filled(center, 2.5, TEXT_PRIMARY);
}

// --- Internal pill layout & drawing primitives ---

enum PillSegment<'a> {
    Dot(Color32),
    Divider,
    Label(&'a str),
    Value(&'a str, Color32),
    Muted(&'a str),
    Axis(&'a str, Color32, &'a str),
}

impl<'a> PillSegment<'a> {
    fn dot(color: Color32) -> Self {
        Self::Dot(color)
    }

    fn divider() -> Self {
        Self::Divider
    }

    fn label(text: &'a str) -> Self {
        Self::Label(text)
    }

    fn value(text: &'a str) -> Self {
        Self::Value(text, TEXT_PRIMARY)
    }

    fn value_colored(text: &'a str, color: Color32) -> Self {
        Self::Value(text, color)
    }

    fn muted(text: &'a str) -> Self {
        Self::Muted(text)
    }

    fn axis(tag: &'a str, color: Color32, value: &'a str) -> Self {
        Self::Axis(tag, color, value)
    }
}

fn measure_pill_width(painter: &Painter, segments: &[PillSegment<'_>]) -> f32 {
    let font_main = FontId::monospace(FONT_SIZE_MAIN);
    let font_label = FontId::proportional(FONT_SIZE_LABEL);
    let mut width = PILL_PAD_X * 2.0;

    for (idx, seg) in segments.iter().enumerate() {
        if idx > 0 {
            width += ITEM_GAP;
        }
        width += match seg {
            PillSegment::Dot(_) => DOT_RADIUS * 2.0,
            PillSegment::Divider => 1.0,
            PillSegment::Label(text) => {
                painter
                    .layout_no_wrap((*text).to_owned(), font_label.clone(), TEXT_MUTED)
                    .size()
                    .x
            }
            PillSegment::Value(text, color) => {
                painter
                    .layout_no_wrap((*text).to_owned(), font_main.clone(), *color)
                    .size()
                    .x
            }
            PillSegment::Muted(text) => {
                painter
                    .layout_no_wrap((*text).to_owned(), font_label.clone(), TEXT_MUTED)
                    .size()
                    .x
            }
            PillSegment::Axis(tag, color, value) => {
                let tag_w = painter
                    .layout_no_wrap((*tag).to_owned(), font_label.clone(), *color)
                    .size()
                    .x;
                let val_w = painter
                    .layout_no_wrap((*value).to_owned(), font_main.clone(), TEXT_PRIMARY)
                    .size()
                    .x;
                tag_w + LABEL_VALUE_GAP + val_w
            }
        };
    }

    width
}

fn draw_pill(painter: &Painter, top_left: Pos2, segments: &[PillSegment<'_>]) -> Rect {
    let total_width = measure_pill_width(painter, segments);
    let pill_rect = Rect::from_min_size(top_left, vec2(total_width, PILL_HEIGHT));
    let rounding = CornerRadius::same(PILL_RADIUS);

    // Translucent dark pill background + subtle top inner highlight + crisp border.
    painter.rect_filled(pill_rect, rounding, PILL_BG);
    let highlight_rect = Rect::from_min_size(
        pos2(pill_rect.left() + 4.0, pill_rect.top() + 1.0),
        Vec2::new((pill_rect.width() - 8.0).max(0.0), 1.0),
    );
    painter.rect_filled(highlight_rect, CornerRadius::same(1), PILL_HIGHLIGHT);
    painter.rect_stroke(
        pill_rect,
        rounding,
        Stroke::new(1.0, PILL_BORDER),
        StrokeKind::Inside,
    );

    let font_main = FontId::monospace(FONT_SIZE_MAIN);
    let font_label = FontId::proportional(FONT_SIZE_LABEL);
    let center_y = pill_rect.center().y;
    let mut cursor_x = pill_rect.left() + PILL_PAD_X;

    for (idx, seg) in segments.iter().enumerate() {
        if idx > 0 {
            cursor_x += ITEM_GAP;
        }
        match seg {
            PillSegment::Dot(color) => {
                let c = pos2(cursor_x + DOT_RADIUS, center_y);
                painter.circle_filled(c, DOT_RADIUS, *color);
                cursor_x += DOT_RADIUS * 2.0;
            }
            PillSegment::Divider => {
                let top = pos2(cursor_x + 0.5, pill_rect.top() + 5.0);
                let bottom = pos2(cursor_x + 0.5, pill_rect.bottom() - 5.0);
                painter.line_segment([top, bottom], Stroke::new(1.0, PILL_DIVIDER));
                cursor_x += 1.0;
            }
            PillSegment::Label(text) => {
                let galley =
                    painter.layout_no_wrap((*text).to_owned(), font_label.clone(), TEXT_MUTED);
                let size = galley.size();
                painter.galley(pos2(cursor_x, center_y - size.y * 0.5), galley, TEXT_MUTED);
                cursor_x += size.x;
            }
            PillSegment::Value(text, color) => {
                let galley = painter.layout_no_wrap((*text).to_owned(), font_main.clone(), *color);
                let size = galley.size();
                painter.galley(pos2(cursor_x, center_y - size.y * 0.5), galley, *color);
                cursor_x += size.x;
            }
            PillSegment::Muted(text) => {
                let galley =
                    painter.layout_no_wrap((*text).to_owned(), font_label.clone(), TEXT_MUTED);
                let size = galley.size();
                painter.galley(pos2(cursor_x, center_y - size.y * 0.5), galley, TEXT_MUTED);
                cursor_x += size.x;
            }
            PillSegment::Axis(tag, color, value) => {
                let tag_g = painter.layout_no_wrap((*tag).to_owned(), font_label.clone(), *color);
                let tag_size = tag_g.size();
                painter.galley(pos2(cursor_x, center_y - tag_size.y * 0.5), tag_g, *color);
                cursor_x += tag_size.x + LABEL_VALUE_GAP;

                let val_g =
                    painter.layout_no_wrap((*value).to_owned(), font_main.clone(), TEXT_PRIMARY);
                let val_size = val_g.size();
                painter.galley(
                    pos2(cursor_x, center_y - val_size.y * 0.5),
                    val_g,
                    TEXT_PRIMARY,
                );
                cursor_x += val_size.x;
            }
        }
    }

    pill_rect
}

fn fps_status_color(fps: f32) -> Color32 {
    if fps >= 55.0 {
        FPS_GOOD
    } else if fps >= 30.0 {
        FPS_WARN
    } else {
        FPS_BAD
    }
}

fn format_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else if n >= 1_000 {
        format!("{:.2}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn format_snap(step: Option<f32>, unit: &str) -> String {
    match step {
        Some(v) if v.is_finite() && v > 0.0 => {
            if (v - v.round()).abs() < 0.001 {
                format!("{:.0}{unit}", v)
            } else if (v * 10.0 - (v * 10.0).round()).abs() < 0.001 {
                format!("{:.1}{unit}", v)
            } else {
                format!("{:.2}{unit}", v)
            }
        }
        _ => "OFF".to_owned(),
    }
}

fn sanitize_coord(v: f32) -> f32 {
    if !v.is_finite() || v.abs() < 0.05 {
        0.0
    } else {
        v
    }
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_count_uses_compact_suffixes() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(842), "842");
        assert_eq!(format_count(1_250), "1.25K");
        assert_eq!(format_count(42_300), "42.3K");
        assert_eq!(format_count(2_500_000), "2.50M");
    }

    #[test]
    fn format_snap_handles_off_and_decimals() {
        assert_eq!(format_snap(None, "m"), "OFF");
        assert_eq!(format_snap(Some(0.0), "m"), "OFF");
        assert_eq!(format_snap(Some(1.0), "m"), "1m");
        assert_eq!(format_snap(Some(0.5), "m"), "0.5m");
        assert_eq!(format_snap(Some(0.25), "x"), "0.25x");
        assert_eq!(format_snap(Some(15.0), "°"), "15°");
    }

    #[test]
    fn fps_color_thresholds() {
        assert_eq!(fps_status_color(60.0), FPS_GOOD);
        assert_eq!(fps_status_color(55.0), FPS_GOOD);
        assert_eq!(fps_status_color(45.0), FPS_WARN);
        assert_eq!(fps_status_color(30.0), FPS_WARN);
        assert_eq!(fps_status_color(24.0), FPS_BAD);
    }

    #[test]
    fn truncate_label_clips_long_names() {
        assert_eq!(truncate_label("Cube", 10), "Cube");
        assert_eq!(truncate_label("DirectionalLight01", 8), "Directio…");
    }

    #[test]
    fn sanitize_coord_eliminates_negative_zero_and_nan() {
        assert_eq!(sanitize_coord(-0.0), 0.0);
        assert_eq!(sanitize_coord(-0.01), 0.0);
        assert_eq!(sanitize_coord(f32::NAN), 0.0);
        assert_eq!(sanitize_coord(12.4), 12.4);
    }
}
