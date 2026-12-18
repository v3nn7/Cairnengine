//! CPU-side HUD layout and quad emission (`HudRenderer`, `Anchor`, `Rect`, `HudProgressBar`, `HudBadge`).

use glam::Vec2;

use crate::sprites::SpriteBatch;

/// Screen-space anchor preset used when resolving HUD element rectangles.
///
/// Coordinates assume a top-left origin (`(0, 0)`) with `+X` right and `+Y` down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Anchor {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Anchor {
    /// All nine anchor presets in row-major order.
    pub const ALL: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::TopCenter,
        Anchor::TopRight,
        Anchor::CenterLeft,
        Anchor::Center,
        Anchor::CenterRight,
        Anchor::BottomLeft,
        Anchor::BottomCenter,
        Anchor::BottomRight,
    ];

    /// Returns the normalized anchor point in `[0.0, 1.0]` screen space.
    pub const fn normalized(self) -> Vec2 {
        match self {
            Anchor::TopLeft => Vec2::new(0.0, 0.0),
            Anchor::TopCenter => Vec2::new(0.5, 0.0),
            Anchor::TopRight => Vec2::new(1.0, 0.0),
            Anchor::CenterLeft => Vec2::new(0.0, 0.5),
            Anchor::Center => Vec2::new(0.5, 0.5),
            Anchor::CenterRight => Vec2::new(1.0, 0.5),
            Anchor::BottomLeft => Vec2::new(0.0, 1.0),
            Anchor::BottomCenter => Vec2::new(0.5, 1.0),
            Anchor::BottomRight => Vec2::new(1.0, 1.0),
        }
    }
}

/// Axis-aligned rectangle in screen pixels (`+X` right, `+Y` down).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    /// Creates a rectangle with non-negative dimensions.
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width: sanitize_non_negative(width),
            height: sanitize_non_negative(height),
        }
    }

    /// Creates a rectangle from a top-left `position` and `size`.
    pub fn from_pos_size(position: Vec2, size: Vec2) -> Self {
        Self::new(position.x, position.y, size.x, size.y)
    }

    /// Returns the top-left corner position.
    pub fn min(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    /// Returns the bottom-right corner position.
    pub fn max(self) -> Vec2 {
        Vec2::new(self.x + self.width, self.y + self.height)
    }

    /// Returns the rectangle size as `(width, height)`.
    pub fn size(self) -> Vec2 {
        Vec2::new(self.width, self.height)
    }

    /// Returns the right edge X coordinate.
    pub fn right(self) -> f32 {
        self.x + self.width
    }

    /// Returns the bottom edge Y coordinate.
    pub fn bottom(self) -> f32 {
        self.y + self.height
    }

    /// Returns the center point of the rectangle.
    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    /// Returns `true` if `point` lies inside or on the boundary of this rectangle.
    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }

    /// Returns a rectangle inset uniformly on all sides by `padding`, clamping dimensions to `0`.
    pub fn inset(self, padding: f32) -> Self {
        let p = sanitize_non_negative(padding);
        let width = (self.width - p * 2.0).max(0.0);
        let height = (self.height - p * 2.0).max(0.0);
        let x = self.x + p.min(self.width * 0.5);
        let y = self.y + p.min(self.height * 0.5);
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Returns a rectangle inset by independent horizontal (`x`) and vertical (`y`) padding.
    pub fn inset_xy(self, padding: Vec2) -> Self {
        let px = sanitize_non_negative(padding.x);
        let py = sanitize_non_negative(padding.y);
        let width = (self.width - px * 2.0).max(0.0);
        let height = (self.height - py * 2.0).max(0.0);
        let x = self.x + px.min(self.width * 0.5);
        let y = self.y + py.min(self.height * 0.5);
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Resolved rectangles and colors produced by [`HudProgressBar::layout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudProgressBarLayout {
    /// Outer bounding rectangle including any border.
    pub outer: Rect,
    /// Inner track rectangle inside the border.
    pub track: Rect,
    /// Active fill rectangle scaled horizontally by clamped progress value.
    pub fill: Rect,
    /// Progress clamped to `[0.0, 1.0]`.
    pub value: f32,
    pub background_color: [f32; 4],
    pub fill_color: [f32; 4],
    pub border_color: Option<[f32; 4]>,
}

/// Layout builder for an anchored horizontal HUD progress bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudProgressBar {
    pub anchor: Anchor,
    pub offset: Vec2,
    pub size: Vec2,
    pub value: f32,
    pub padding: f32,
    pub border_width: f32,
    pub background_color: [f32; 4],
    pub fill_color: [f32; 4],
    pub border_color: Option<[f32; 4]>,
}

impl Default for HudProgressBar {
    fn default() -> Self {
        Self::new(Vec2::new(200.0, 16.0), 1.0)
    }
}

impl HudProgressBar {
    /// Creates a progress bar of the given `size` and normalized `value` (`[0.0, 1.0]`).
    pub fn new(size: Vec2, value: f32) -> Self {
        Self {
            anchor: Anchor::TopLeft,
            offset: Vec2::ZERO,
            size: Vec2::new(sanitize_non_negative(size.x), sanitize_non_negative(size.y)),
            value: clamp_unit(value),
            padding: 2.0,
            border_width: 0.0,
            background_color: [0.08, 0.09, 0.11, 0.85],
            fill_color: [0.22, 0.65, 0.95, 1.0],
            border_color: None,
        }
    }

    pub fn with_anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = offset;
        self
    }

    pub fn with_value(mut self, value: f32) -> Self {
        self.value = clamp_unit(value);
        self
    }

    pub fn with_padding(mut self, padding: f32) -> Self {
        self.padding = sanitize_non_negative(padding);
        self
    }

    pub fn with_background_color(mut self, color: [f32; 4]) -> Self {
        self.background_color = color;
        self
    }

    pub fn with_fill_color(mut self, color: [f32; 4]) -> Self {
        self.fill_color = color;
        self
    }

    pub fn with_border(mut self, width: f32, color: [f32; 4]) -> Self {
        self.border_width = sanitize_non_negative(width);
        self.border_color = if self.border_width > 0.0 {
            Some(color)
        } else {
            None
        };
        self
    }

    /// Resolves this progress bar's geometry against `screen_size`.
    pub fn layout(&self, screen_size: Vec2) -> HudProgressBarLayout {
        let clamped_value = clamp_unit(self.value);
        let outer =
            HudRenderer::resolve_rect_for_screen(screen_size, self.anchor, self.offset, self.size);
        let active_border = if self.border_color.is_some() {
            sanitize_non_negative(self.border_width)
        } else {
            0.0
        };
        let track = outer.inset(active_border);
        let inner = track.inset(self.padding);
        let fill = Rect::new(inner.x, inner.y, inner.width * clamped_value, inner.height);

        HudProgressBarLayout {
            outer,
            track,
            fill,
            value: clamped_value,
            background_color: self.background_color,
            fill_color: self.fill_color,
            border_color: if active_border > 0.0 {
                self.border_color
            } else {
                None
            },
        }
    }
}

/// Resolved rectangles and styling produced by [`HudBadge::layout`].
#[derive(Debug, Clone, PartialEq)]
pub struct HudBadgeLayout {
    /// Outer badge rectangle including any border.
    pub outer: Rect,
    /// Inner fill rectangle inside the border.
    pub inner: Rect,
    /// Content rectangle reserved for icon/text inside padding (and accent bar if present).
    pub content: Rect,
    /// Optional vertical accent stripe along the left edge of the inner rect.
    pub accent: Option<Rect>,
    pub background_color: [f32; 4],
    pub border_color: Option<[f32; 4]>,
    pub accent_color: Option<[f32; 4]>,
    pub label: String,
}

/// Layout builder for an anchored compact HUD status badge.
#[derive(Debug, Clone, PartialEq)]
pub struct HudBadge {
    pub label: String,
    pub anchor: Anchor,
    pub offset: Vec2,
    pub content_size: Vec2,
    pub padding: Vec2,
    pub min_size: Vec2,
    pub border_width: f32,
    pub accent_width: f32,
    pub background_color: [f32; 4],
    pub border_color: Option<[f32; 4]>,
    pub accent_color: Option<[f32; 4]>,
}

impl HudBadge {
    /// Creates a badge wrapping `content_size` pixels with default padding.
    pub fn new(label: impl Into<String>, content_size: Vec2) -> Self {
        Self {
            label: label.into(),
            anchor: Anchor::TopRight,
            offset: Vec2::ZERO,
            content_size: Vec2::new(
                sanitize_non_negative(content_size.x),
                sanitize_non_negative(content_size.y),
            ),
            padding: Vec2::new(10.0, 6.0),
            min_size: Vec2::ZERO,
            border_width: 0.0,
            accent_width: 0.0,
            background_color: [0.10, 0.11, 0.14, 0.88],
            border_color: None,
            accent_color: None,
        }
    }

    pub fn with_anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn with_offset(mut self, offset: Vec2) -> Self {
        self.offset = offset;
        self
    }

    pub fn with_padding(mut self, padding: Vec2) -> Self {
        self.padding = Vec2::new(
            sanitize_non_negative(padding.x),
            sanitize_non_negative(padding.y),
        );
        self
    }

    pub fn with_min_size(mut self, min_size: Vec2) -> Self {
        self.min_size = Vec2::new(
            sanitize_non_negative(min_size.x),
            sanitize_non_negative(min_size.y),
        );
        self
    }

    pub fn with_background_color(mut self, color: [f32; 4]) -> Self {
        self.background_color = color;
        self
    }

    pub fn with_border(mut self, width: f32, color: [f32; 4]) -> Self {
        self.border_width = sanitize_non_negative(width);
        self.border_color = if self.border_width > 0.0 {
            Some(color)
        } else {
            None
        };
        self
    }

    pub fn with_accent(mut self, width: f32, color: [f32; 4]) -> Self {
        self.accent_width = sanitize_non_negative(width);
        self.accent_color = if self.accent_width > 0.0 {
            Some(color)
        } else {
            None
        };
        self
    }

    /// Resolves this badge's geometry against `screen_size`.
    pub fn layout(&self, screen_size: Vec2) -> HudBadgeLayout {
        let active_border = if self.border_color.is_some() {
            sanitize_non_negative(self.border_width)
        } else {
            0.0
        };
        let active_accent = if self.accent_color.is_some() {
            sanitize_non_negative(self.accent_width)
        } else {
            0.0
        };
        let pad_x = sanitize_non_negative(self.padding.x);
        let pad_y = sanitize_non_negative(self.padding.y);
        let raw_size = Vec2::new(
            self.content_size.x + pad_x * 2.0 + active_border * 2.0 + active_accent,
            self.content_size.y + pad_y * 2.0 + active_border * 2.0,
        );
        let outer_size = Vec2::new(
            raw_size.x.max(sanitize_non_negative(self.min_size.x)),
            raw_size.y.max(sanitize_non_negative(self.min_size.y)),
        );

        let outer =
            HudRenderer::resolve_rect_for_screen(screen_size, self.anchor, self.offset, outer_size);
        let inner = outer.inset(active_border);

        let (accent, content_area) = if active_accent > 0.0 {
            let stripe_w = active_accent.min(inner.width);
            let stripe = Rect::new(inner.x, inner.y, stripe_w, inner.height);
            let rest = Rect::new(
                inner.x + stripe_w,
                inner.y,
                (inner.width - stripe_w).max(0.0),
                inner.height,
            );
            (Some(stripe), rest)
        } else {
            (None, inner)
        };

        let content = content_area.inset_xy(Vec2::new(pad_x, pad_y));

        HudBadgeLayout {
            outer,
            inner,
            content,
            accent,
            background_color: self.background_color,
            border_color: if active_border > 0.0 {
                self.border_color
            } else {
                None
            },
            accent_color: if active_accent > 0.0 {
                self.accent_color
            } else {
                None
            },
            label: self.label.clone(),
        }
    }
}

/// Resolves anchored HUD elements against a viewport size and batches quads into a [`SpriteBatch`].
#[derive(Debug, Clone)]
pub struct HudRenderer {
    screen_size: Vec2,
    batch: SpriteBatch,
}

impl Default for HudRenderer {
    fn default() -> Self {
        Self::new(Vec2::new(1280.0, 720.0))
    }
}

impl HudRenderer {
    /// Creates a HUD renderer targeting `screen_size` pixels.
    pub fn new(screen_size: Vec2) -> Self {
        Self {
            screen_size: sanitize_size(screen_size),
            batch: SpriteBatch::new(),
        }
    }

    /// Creates a HUD renderer with pre-allocated quad batch capacity.
    pub fn with_capacity(screen_size: Vec2, capacity: usize) -> Self {
        Self {
            screen_size: sanitize_size(screen_size),
            batch: SpriteBatch::with_capacity(capacity),
        }
    }

    /// Returns the current screen size in pixels.
    pub fn screen_size(&self) -> Vec2 {
        self.screen_size
    }

    /// Updates the target screen size in pixels.
    pub fn set_screen_size(&mut self, screen_size: Vec2) {
        self.screen_size = sanitize_size(screen_size);
    }

    /// Resolves a rectangle of `size` anchored to `anchor` with additive `offset`
    /// against an arbitrary `screen_size`.
    ///
    /// At `offset = Vec2::ZERO`, the element's matching pivot sits flush against the
    /// screen anchor (e.g. `BottomRight` places the element's bottom-right corner at
    /// `screen_size`).
    pub fn resolve_rect_for_screen(
        screen_size: Vec2,
        anchor: Anchor,
        offset: Vec2,
        size: Vec2,
    ) -> Rect {
        let screen = sanitize_size(screen_size);
        let clamped_size = sanitize_size(size);
        let norm = anchor.normalized();
        let origin = (screen - clamped_size) * norm + offset;
        Rect::from_pos_size(origin, clamped_size)
    }

    /// Resolves a rectangle of `size` anchored to `anchor` with additive `offset`
    /// against this renderer's current [`Self::screen_size`].
    pub fn resolve_rect(&self, anchor: Anchor, offset: Vec2, size: Vec2) -> Rect {
        Self::resolve_rect_for_screen(self.screen_size, anchor, offset, size)
    }

    /// Clears all queued HUD quads while preserving allocated capacity.
    pub fn clear(&mut self) {
        self.batch.clear();
    }

    /// Returns a reference to the underlying [`SpriteBatch`].
    pub fn batch(&self) -> &SpriteBatch {
        &self.batch
    }

    /// Consumes the renderer and returns its [`SpriteBatch`].
    pub fn into_batch(self) -> SpriteBatch {
        self.batch
    }

    /// Returns the number of HUD quads queued in the batch.
    pub fn quad_count(&self) -> usize {
        self.batch.len()
    }

    /// Emits a solid colored rectangle quad if its dimensions are positive.
    pub fn push_rect(&mut self, rect: Rect, color: [f32; 4]) {
        if rect.width > 0.0 && rect.height > 0.0 {
            self.batch
                .push_hud_rect(rect.x, rect.y, rect.width, rect.height, color);
        }
    }

    /// Lays out a [`HudProgressBar`] against the current screen size, emits its quads,
    /// and returns the resolved [`HudProgressBarLayout`].
    pub fn push_progress_bar(&mut self, bar: &HudProgressBar) -> HudProgressBarLayout {
        let layout = bar.layout(self.screen_size);
        if let Some(border_color) = layout.border_color {
            self.push_rect(layout.outer, border_color);
        }
        self.push_rect(layout.track, layout.background_color);
        self.push_rect(layout.fill, layout.fill_color);
        layout
    }

    /// Lays out a [`HudBadge`] against the current screen size, emits its quads,
    /// and returns the resolved [`HudBadgeLayout`].
    pub fn push_badge(&mut self, badge: &HudBadge) -> HudBadgeLayout {
        let layout = badge.layout(self.screen_size);
        if let Some(border_color) = layout.border_color {
            self.push_rect(layout.outer, border_color);
        }
        self.push_rect(layout.inner, layout.background_color);
        if let (Some(accent_rect), Some(accent_color)) = (layout.accent, layout.accent_color) {
            self.push_rect(accent_rect, accent_color);
        }
        layout
    }
}

fn sanitize_non_negative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

fn sanitize_size(size: Vec2) -> Vec2 {
    Vec2::new(sanitize_non_negative(size.x), sanitize_non_negative(size.y))
}

fn clamp_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f32 = 1e-4;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() <= EPS
    }

    #[test]
    fn anchor_presets_resolve_against_screen_size() {
        let screen = Vec2::new(1000.0, 500.0);
        let size = Vec2::new(100.0, 40.0);
        let hud = HudRenderer::new(screen);

        let tl = hud.resolve_rect(Anchor::TopLeft, Vec2::ZERO, size);
        assert!(approx(tl.x, 0.0) && approx(tl.y, 0.0));

        let tc = hud.resolve_rect(Anchor::TopCenter, Vec2::ZERO, size);
        assert!(approx(tc.x, 450.0) && approx(tc.y, 0.0));

        let tr = hud.resolve_rect(Anchor::TopRight, Vec2::ZERO, size);
        assert!(approx(tr.x, 900.0) && approx(tr.y, 0.0));

        let cl = hud.resolve_rect(Anchor::CenterLeft, Vec2::ZERO, size);
        assert!(approx(cl.x, 0.0) && approx(cl.y, 230.0));

        let c = hud.resolve_rect(Anchor::Center, Vec2::ZERO, size);
        assert!(approx(c.x, 450.0) && approx(c.y, 230.0));

        let cr = hud.resolve_rect(Anchor::CenterRight, Vec2::ZERO, size);
        assert!(approx(cr.x, 900.0) && approx(cr.y, 230.0));

        let bl = hud.resolve_rect(Anchor::BottomLeft, Vec2::ZERO, size);
        assert!(approx(bl.x, 0.0) && approx(bl.y, 460.0));

        let bc = hud.resolve_rect(Anchor::BottomCenter, Vec2::ZERO, size);
        assert!(approx(bc.x, 450.0) && approx(bc.y, 460.0));

        let br = hud.resolve_rect(Anchor::BottomRight, Vec2::ZERO, size);
        assert!(approx(br.x, 900.0) && approx(br.y, 460.0));
    }

    #[test]
    fn resolve_rect_applies_offset_and_sanitizes_negative_size() {
        let screen = Vec2::new(800.0, 600.0);
        let rect = HudRenderer::resolve_rect_for_screen(
            screen,
            Anchor::BottomRight,
            Vec2::new(-20.0, -16.0),
            Vec2::new(120.0, 32.0),
        );
        assert!(approx(rect.x, 660.0));
        assert!(approx(rect.y, 552.0));
        assert!(approx(rect.right(), 780.0));
        assert!(approx(rect.bottom(), 584.0));
        assert!(rect.contains(rect.center()));
        assert!(!rect.contains(Vec2::new(781.0, 560.0)));

        let clamped = HudRenderer::resolve_rect_for_screen(
            screen,
            Anchor::TopLeft,
            Vec2::ZERO,
            Vec2::new(-10.0, f32::NAN),
        );
        assert_eq!(clamped.width, 0.0);
        assert_eq!(clamped.height, 0.0);
    }

    #[test]
    fn progress_bar_layout_and_quad_emission() {
        let mut hud = HudRenderer::new(Vec2::new(1280.0, 720.0));
        let bar = HudProgressBar::new(Vec2::new(200.0, 20.0), 0.5)
            .with_anchor(Anchor::BottomLeft)
            .with_offset(Vec2::new(24.0, -24.0))
            .with_border(2.0, [1.0, 1.0, 1.0, 1.0])
            .with_padding(2.0);

        let layout = hud.push_progress_bar(&bar);
        assert!(approx(layout.outer.x, 24.0));
        assert!(approx(layout.outer.y, 676.0));
        assert!(approx(layout.track.x, 26.0));
        assert!(approx(layout.track.y, 678.0));
        assert!(approx(layout.track.width, 196.0));
        assert!(approx(layout.track.height, 16.0));
        assert!(approx(layout.fill.x, 28.0));
        assert!(approx(layout.fill.y, 680.0));
        assert!(approx(layout.fill.width, 96.0));
        assert!(approx(layout.fill.height, 12.0));
        assert_eq!(hud.quad_count(), 3);
    }

    #[test]
    fn progress_bar_clamps_value_and_skips_empty_fill_quad() {
        let mut hud = HudRenderer::new(Vec2::new(800.0, 600.0));
        let empty = HudProgressBar::new(Vec2::new(100.0, 10.0), -0.4).with_padding(0.0);
        let empty_layout = hud.push_progress_bar(&empty);
        assert_eq!(empty_layout.value, 0.0);
        assert_eq!(empty_layout.fill.width, 0.0);
        // Track only (no border, zero-width fill skipped).
        assert_eq!(hud.quad_count(), 1);

        hud.clear();
        let over = HudProgressBar::new(Vec2::new(100.0, 10.0), 2.5).with_padding(0.0);
        let over_layout = hud.push_progress_bar(&over);
        assert_eq!(over_layout.value, 1.0);
        assert!(approx(over_layout.fill.width, 100.0));
        assert_eq!(hud.quad_count(), 2);
    }

    #[test]
    fn badge_layout_builder_handles_padding_border_accent_and_min_size() {
        let mut hud = HudRenderer::new(Vec2::new(1280.0, 720.0));
        let badge = HudBadge::new("ONLINE", Vec2::new(60.0, 16.0))
            .with_anchor(Anchor::TopRight)
            .with_offset(Vec2::new(-16.0, 16.0))
            .with_padding(Vec2::new(8.0, 4.0))
            .with_border(1.0, [0.4, 0.4, 0.5, 1.0])
            .with_accent(4.0, [0.2, 0.9, 0.4, 1.0])
            .with_min_size(Vec2::new(100.0, 30.0));

        let layout = hud.push_badge(&badge);
        // Raw width = 60 + 8*2 + 1*2 + 4 = 82 -> clamped to min_size 100.
        // Raw height = 16 + 4*2 + 1*2 = 26 -> clamped to min_size 30.
        assert!(approx(layout.outer.width, 100.0));
        assert!(approx(layout.outer.height, 30.0));
        assert!(approx(layout.outer.right(), 1264.0));
        assert!(approx(layout.outer.y, 16.0));
        assert!(approx(layout.inner.width, 98.0));
        assert!(approx(layout.inner.height, 28.0));

        let accent = layout.accent.expect("accent stripe expected");
        assert!(approx(accent.x, layout.inner.x));
        assert!(approx(accent.width, 4.0));
        assert!(approx(accent.height, 28.0));

        assert!(approx(layout.content.x, layout.inner.x + 4.0 + 8.0));
        assert!(approx(layout.content.y, layout.inner.y + 4.0));
        assert_eq!(layout.label, "ONLINE");
        // border + inner + accent = 3 quads.
        assert_eq!(hud.quad_count(), 3);
    }

    #[test]
    fn hud_renderer_set_screen_size_updates_resolution() {
        let mut hud = HudRenderer::new(Vec2::new(800.0, 600.0));
        let bar = HudProgressBar::new(Vec2::new(100.0, 20.0), 1.0).with_anchor(Anchor::Center);
        let first = bar.layout(hud.screen_size());
        assert!(approx(first.outer.x, 350.0) && approx(first.outer.y, 290.0));

        hud.set_screen_size(Vec2::new(1600.0, 900.0));
        let second = hud.push_progress_bar(&bar);
        assert!(approx(second.outer.x, 750.0) && approx(second.outer.y, 440.0));
    }
}
