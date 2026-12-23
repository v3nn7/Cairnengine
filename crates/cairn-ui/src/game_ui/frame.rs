//! Resolve once in logical units, then share the resulting geometry between
//! the renderer and pointer input. No font or graphics backend is required.

use super::{GameUi, UiColor, UiDocument, UiNode, UiNodeKind, UiRect};
use crate::accessibility::AccessibilitySettings;
use crate::control_layout::{UiAlignment, UiSize, visit_ui_tree};

/// Physical safe area and the uniform conversion from design units to pixels.
/// Recreate this value when the window or accessibility preferences change.
#[derive(Debug, Clone, Copy)]
pub struct UiViewport {
    safe_area: UiRect,
    scale: f32,
    high_contrast: bool,
    minimum_font_px: f32,
}

impl UiViewport {
    /// Fit a reference canvas into a safe rectangle in framebuffer pixels, then
    /// apply the user's UI zoom. Extra space is available to the anchor solver
    /// (for example, right-aligned HUD elements reach the edge on ultrawide).
    /// Legacy absolute positions are relative to the safe area's top left.
    ///
    /// Returns `None` for invalid dimensions, including a minimized window.
    pub fn new(
        safe_area: UiRect,
        reference: UiSize,
        settings: &AccessibilitySettings,
    ) -> Option<Self> {
        if !valid_rect(safe_area)
            || !reference.width.is_finite()
            || !reference.height.is_finite()
            || reference.width <= 0.0
            || reference.height <= 0.0
        {
            return None;
        }
        let mut settings = settings.clone();
        settings.sanitize();
        let fit = (safe_area.width / reference.width).min(safe_area.height / reference.height);
        let scale = settings.scaled_ui_size(fit);
        if !scale.is_finite()
            || scale <= 0.0
            || !(safe_area.width / scale).is_finite()
            || !(safe_area.height / scale).is_finite()
        {
            return None;
        }
        Some(Self {
            safe_area,
            scale,
            high_contrast: settings.high_contrast_ui,
            minimum_font_px: 0.0,
        })
    }

    /// Keep small labels readable on low-resolution displays. The optional
    /// floor is in physical pixels and is limited to 80% of the text box to
    /// leave space for ascenders and descenders. It never shrinks larger type.
    #[must_use]
    pub fn with_minimum_font_size(mut self, pixels: f32) -> Self {
        if pixels.is_finite() {
            self.minimum_font_px = pixels.max(0.0);
        }
        self
    }

    pub fn scale(self) -> f32 {
        self.scale
    }

    /// Scissor rectangle for the entire frame, in physical pixels.
    pub fn safe_area(self) -> UiRect {
        self.safe_area
    }

    pub fn logical_size(self) -> UiSize {
        UiSize::new(
            self.safe_area.width / self.scale,
            self.safe_area.height / self.scale,
        )
    }

    fn to_pixels(self, rect: UiRect) -> UiRect {
        UiRect::new(
            self.safe_area.x + rect.x * self.scale,
            self.safe_area.y + rect.y * self.scale,
            rect.width * self.scale,
            rect.height * self.scale,
        )
    }
}

fn valid_rect(rect: UiRect) -> bool {
    rect.width > 0.0
        && rect.height > 0.0
        && (rect.x + rect.width).is_finite()
        && (rect.y + rect.height).is_finite()
}

/// A visible node and its full rectangle in framebuffer pixels, before clipping.
#[derive(Debug, Clone, Copy)]
pub struct UiPlacedNode<'a> {
    pub node: &'a UiNode,
    pub rect: UiRect,
}

/// Backend-independent draw commands. All lengths are physical pixels, colors
/// are linear RGBA. Draw in emission order, clipped to [`UiViewport::safe_area`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UiPrimitive<'a> {
    Fill {
        rect: UiRect,
        color: UiColor,
        radius: f32,
    },
    /// Center vertically and clip the single line to `rect`. The backend owns
    /// font selection and shaping. Do not apply another DPI or UI scale.
    Text {
        rect: UiRect,
        text: &'a str,
        font_size: f32,
        color: UiColor,
        align: UiAlignment,
    },
}

/// A non-mutating layout snapshot in paint order. Reuse it until the document,
/// viewport or accessibility preferences change.
#[derive(Debug)]
pub struct UiFrame<'a> {
    viewport: UiViewport,
    nodes: Vec<UiPlacedNode<'a>>,
}

impl GameUi {
    /// Resolve the active document. No active screen means no frame.
    pub fn frame(&self, viewport: UiViewport) -> Option<UiFrame<'_>> {
        Some(self.active_document()?.frame(viewport))
    }
}

impl UiDocument {
    /// Resolve the visible tree without modifying serialized rectangles or fonts.
    pub fn frame(&self, viewport: UiViewport) -> UiFrame<'_> {
        let mut nodes = Vec::new();
        let area = viewport.safe_area;
        visit_ui_tree(&self.root, viewport.logical_size(), |node, rect| {
            let rect = viewport.to_pixels(rect);
            if valid_rect(rect)
                && rect.x < area.x + area.width
                && rect.y < area.y + area.height
                && rect.x + rect.width > area.x
                && rect.y + rect.height > area.y
            {
                nodes.push(UiPlacedNode { node, rect });
            }
        });
        UiFrame { viewport, nodes }
    }
}

const SURFACE: UiColor = UiColor::rgba(0.035, 0.058, 0.086, 1.0);
const ACCENT: UiColor = UiColor::rgba(0.26, 0.88, 0.71, 1.0);
const MUTED: UiColor = UiColor::rgba(0.45, 0.51, 0.58, 1.0);
const BODY_SIZE: f32 = 16.0;

impl<'a> UiFrame<'a> {
    /// Use these for custom drawing, tooltips or controller navigation.
    pub fn nodes(&self) -> &[UiPlacedNode<'a>] {
        &self.nodes
    }

    /// Topmost visible node at framebuffer coordinates, including decorative
    /// and disabled nodes, as in [`UiNode::hit_test`]. Test for enabled actions
    /// before activation, or use [`super::GameMenu::select_hit`].
    pub fn hit_test(&self, x: f32, y: f32) -> Option<&'a UiNode> {
        if !self.viewport.safe_area.contains(x, y) {
            return None;
        }
        self.nodes
            .iter()
            .rev()
            .find(|item| item.rect.contains(x, y))
            .map(|item| item.node)
    }

    /// Emit the screen's drawing commands. Pass the current focus ID to
    /// highlight a control. Changing focus within a page reuses the same layout.
    pub fn paint(&self, focus: Option<&str>, mut emit: impl FnMut(UiPrimitive<'a>)) {
        let scale = self.viewport.scale;
        let contrast = self.viewport.high_contrast;
        let surface = if contrast { UiColor::BLACK } else { SURFACE };
        let accent = if contrast { UiColor::WHITE } else { ACCENT };

        for &UiPlacedNode { node, rect } in &self.nodes {
            let focused = focus == Some(node.id.as_str());
            let fg = if focused {
                UiColor::BLACK
            } else {
                UiColor::WHITE
            };
            let indicator = if focused { UiColor::BLACK } else { accent };
            if matches!(
                node.kind,
                UiNodeKind::Slider { .. } | UiNodeKind::Toggle { .. }
            ) && (focused || contrast)
            {
                emit(fill(rect, if focused { accent } else { surface }, 0.0));
            }
            let (text, color, size, align, text_rect) = match &node.kind {
                UiNodeKind::Panel { background } => {
                    if background.a > 0.0 {
                        emit(fill(rect, *background, 0.0));
                    }
                    continue;
                }
                UiNodeKind::Label {
                    text,
                    color,
                    font_size,
                } => {
                    if contrast {
                        emit(fill(rect, UiColor::BLACK, 0.0));
                    }
                    let color = if contrast { UiColor::WHITE } else { *color };
                    (text, color, *font_size, UiAlignment::Begin, rect)
                }
                UiNodeKind::Button { text, enabled } => {
                    let active = focused && *enabled;
                    let fg = if active {
                        UiColor::BLACK
                    } else if *enabled {
                        UiColor::WHITE
                    } else {
                        MUTED
                    };
                    let bg = if active { accent } else { surface };
                    if contrast && !active {
                        emit(fill(rect, fg, 6.0 * scale));
                        emit(fill(inset(rect, 2.0 * scale), bg, 4.0 * scale));
                    } else {
                        emit(fill(rect, bg, 6.0 * scale));
                    }
                    (
                        text,
                        fg,
                        BODY_SIZE,
                        UiAlignment::Center,
                        inset(rect, 4.0 * scale),
                    )
                }
                UiNodeKind::Slider {
                    label,
                    value,
                    min,
                    max,
                } => {
                    let fraction =
                        if max > min && value.is_finite() && min.is_finite() && max.is_finite() {
                            let (min, max, value) =
                                (f64::from(*min), f64::from(*max), f64::from(*value));
                            ((value - min) / (max - min)).clamp(0.0, 1.0) as f32
                        } else {
                            0.0
                        };
                    let height = (4.0 * scale).min(rect.height * 0.25);
                    let track =
                        UiRect::new(rect.x, rect.y + rect.height - height, rect.width, height);
                    emit(fill(
                        track,
                        if contrast || focused { MUTED } else { surface },
                        height * 0.5,
                    ));
                    if fraction > 0.0 {
                        emit(fill(
                            UiRect {
                                width: track.width * fraction,
                                ..track
                            },
                            indicator,
                            height * 0.5,
                        ));
                    }
                    let text_rect = UiRect {
                        height: rect.height - height,
                        ..rect
                    };
                    (label, fg, BODY_SIZE, UiAlignment::Begin, text_rect)
                }
                UiNodeKind::Toggle { label, checked } => {
                    let side = (18.0 * scale).min(rect.height).min(rect.width);
                    let marker =
                        UiRect::new(rect.x, rect.y + (rect.height - side) * 0.5, side, side);
                    emit(fill(
                        marker,
                        if *checked { indicator } else { fg },
                        side * 0.2,
                    ));
                    if !checked {
                        emit(fill(
                            inset(marker, side * 0.12),
                            if focused { accent } else { surface },
                            side * 0.1,
                        ));
                    }
                    let offset = side + 8.0 * scale;
                    let text_rect = UiRect {
                        x: rect.x + offset,
                        width: rect.width - offset,
                        ..rect
                    };
                    (label, fg, BODY_SIZE, UiAlignment::Begin, text_rect)
                }
            };
            let font_size = size * scale;
            if valid_rect(text_rect) && font_size > 0.0 && font_size.is_finite() && !text.is_empty()
            {
                emit(UiPrimitive::Text {
                    rect: text_rect,
                    text,
                    font_size: font_size
                        .max(self.viewport.minimum_font_px.min(text_rect.height * 0.8)),
                    color,
                    align,
                });
            }
        }
    }
}

fn fill(rect: UiRect, color: UiColor, radius: f32) -> UiPrimitive<'static> {
    UiPrimitive::Fill {
        rect,
        color,
        radius: radius.min(0.5 * rect.width.min(rect.height)),
    }
}

fn inset(rect: UiRect, amount: f32) -> UiRect {
    let pad = amount.min(0.25 * rect.width.min(rect.height));
    UiRect::new(
        rect.x + pad,
        rect.y + pad,
        rect.width - 2.0 * pad,
        rect.height - 2.0 * pad,
    )
}
