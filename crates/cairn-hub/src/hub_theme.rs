//! Color constants, theme presets, and `rimgui` styling for Cairn Hub.
//!
//! Provides three dark presets ([`HubThemePreset::Obsidian`],
//! [`HubThemePreset::Midnight`], and [`HubThemePreset::Espresso`]) built on
//! [`rimgui::{Col, Context, Vec4, im_col32}`](rimgui) along with [`HubPalette`],
//! [`palette`], and [`apply_hub_theme`].

use rimgui::{Col, Context, Vec2, Vec4, im_col32};
use std::fmt;

/// Converts 8-bit sRGB channels with full opacity into a [`Vec4`] RGBA color.
const fn rgb(r: u8, g: u8, b: u8) -> Vec4 {
    Vec4::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

// ---------------------------------------------------------------------------
// Shared semantic constants (`Vec4` + packed `im_col32`)
// ---------------------------------------------------------------------------

pub const HUB_SUCCESS: Vec4 = rgb(107, 212, 140);
pub const HUB_WARNING: Vec4 = rgb(238, 190, 92);
pub const HUB_ERROR: Vec4 = rgb(235, 97, 97);

pub const HUB_COL32_SUCCESS: u32 = im_col32(107, 212, 140, 255);
pub const HUB_COL32_WARNING: u32 = im_col32(238, 190, 92, 255);
pub const HUB_COL32_ERROR: u32 = im_col32(235, 97, 97, 255);

// ---------------------------------------------------------------------------
// Obsidian preset constants (neutral-cool slate charcoal + periwinkle)
// ---------------------------------------------------------------------------

pub const OBSIDIAN_BG_DEEP: Vec4 = rgb(12, 14, 21);
pub const OBSIDIAN_BG_SIDEBAR: Vec4 = rgb(18, 20, 29);
pub const OBSIDIAN_BG_PANEL: Vec4 = rgb(24, 26, 36);
pub const OBSIDIAN_BG_CARD: Vec4 = rgb(32, 35, 47);
pub const OBSIDIAN_BG_CARD_HOVER: Vec4 = rgb(42, 46, 62);
pub const OBSIDIAN_BG_INPUT: Vec4 = rgb(18, 20, 28);
pub const OBSIDIAN_BG_WIDGET: Vec4 = rgb(40, 43, 58);
pub const OBSIDIAN_BG_WIDGET_HOVER: Vec4 = rgb(52, 56, 74);
pub const OBSIDIAN_BORDER: Vec4 = rgb(54, 58, 75);
pub const OBSIDIAN_BORDER_SUBTLE: Vec4 = rgb(42, 46, 61);
pub const OBSIDIAN_ACCENT: Vec4 = rgb(123, 143, 245);
pub const OBSIDIAN_ACCENT_BRIGHT: Vec4 = rgb(159, 177, 255);
pub const OBSIDIAN_ACCENT_MUTED: Vec4 = rgb(48, 58, 96);
pub const OBSIDIAN_TEXT: Vec4 = rgb(241, 243, 250);
pub const OBSIDIAN_TEXT_MUTED: Vec4 = rgb(164, 172, 194);

pub const OBSIDIAN_COL32_BG_DEEP: u32 = im_col32(12, 14, 21, 255);
pub const OBSIDIAN_COL32_BG_CARD: u32 = im_col32(32, 35, 47, 255);
pub const OBSIDIAN_COL32_BG_CARD_HOVER: u32 = im_col32(42, 46, 62, 255);
pub const OBSIDIAN_COL32_BORDER: u32 = im_col32(54, 58, 75, 255);
pub const OBSIDIAN_COL32_ACCENT: u32 = im_col32(123, 143, 245, 255);
pub const OBSIDIAN_COL32_ACCENT_GLOW: u32 = im_col32(159, 177, 255, 38);
pub const OBSIDIAN_COL32_TEXT: u32 = im_col32(241, 243, 250, 255);
pub const OBSIDIAN_COL32_TEXT_MUTED: u32 = im_col32(164, 172, 194, 255);

// ---------------------------------------------------------------------------
// Midnight preset constants (deep indigo-navy + bright cobalt-cyan)
// ---------------------------------------------------------------------------

pub const MIDNIGHT_BG_DEEP: Vec4 = rgb(11, 15, 26);
pub const MIDNIGHT_BG_SIDEBAR: Vec4 = rgb(16, 21, 36);
pub const MIDNIGHT_BG_PANEL: Vec4 = rgb(21, 28, 46);
pub const MIDNIGHT_BG_CARD: Vec4 = rgb(28, 37, 60);
pub const MIDNIGHT_BG_CARD_HOVER: Vec4 = rgb(36, 48, 77);
pub const MIDNIGHT_BG_INPUT: Vec4 = rgb(14, 19, 32);
pub const MIDNIGHT_BG_WIDGET: Vec4 = rgb(35, 46, 74);
pub const MIDNIGHT_BG_WIDGET_HOVER: Vec4 = rgb(47, 62, 98);
pub const MIDNIGHT_BORDER: Vec4 = rgb(44, 58, 92);
pub const MIDNIGHT_BORDER_SUBTLE: Vec4 = rgb(31, 42, 68);
pub const MIDNIGHT_ACCENT: Vec4 = rgb(56, 132, 224);
pub const MIDNIGHT_ACCENT_BRIGHT: Vec4 = rgb(102, 185, 255);
pub const MIDNIGHT_ACCENT_MUTED: Vec4 = rgb(32, 68, 118);
pub const MIDNIGHT_TEXT: Vec4 = rgb(226, 235, 248);
pub const MIDNIGHT_TEXT_MUTED: Vec4 = rgb(138, 156, 186);

pub const MIDNIGHT_COL32_BG_DEEP: u32 = im_col32(11, 15, 26, 255);
pub const MIDNIGHT_COL32_BG_CARD: u32 = im_col32(28, 37, 60, 255);
pub const MIDNIGHT_COL32_BG_CARD_HOVER: u32 = im_col32(36, 48, 77, 255);
pub const MIDNIGHT_COL32_BORDER: u32 = im_col32(44, 58, 92, 255);
pub const MIDNIGHT_COL32_ACCENT: u32 = im_col32(56, 132, 224, 255);
pub const MIDNIGHT_COL32_ACCENT_GLOW: u32 = im_col32(102, 185, 255, 68);
pub const MIDNIGHT_COL32_TEXT: u32 = im_col32(226, 235, 248, 255);
pub const MIDNIGHT_COL32_TEXT_MUTED: u32 = im_col32(138, 156, 186, 255);

// ---------------------------------------------------------------------------
// Espresso preset constants (warm umber-charcoal + amber copper)
// ---------------------------------------------------------------------------

pub const ESPRESSO_BG_DEEP: Vec4 = rgb(22, 18, 16);
pub const ESPRESSO_BG_SIDEBAR: Vec4 = rgb(29, 24, 21);
pub const ESPRESSO_BG_PANEL: Vec4 = rgb(37, 31, 27);
pub const ESPRESSO_BG_CARD: Vec4 = rgb(47, 39, 34);
pub const ESPRESSO_BG_CARD_HOVER: Vec4 = rgb(59, 49, 43);
pub const ESPRESSO_BG_INPUT: Vec4 = rgb(26, 21, 19);
pub const ESPRESSO_BG_WIDGET: Vec4 = rgb(57, 48, 42);
pub const ESPRESSO_BG_WIDGET_HOVER: Vec4 = rgb(73, 61, 53);
pub const ESPRESSO_BORDER: Vec4 = rgb(68, 57, 50);
pub const ESPRESSO_BORDER_SUBTLE: Vec4 = rgb(50, 42, 37);
pub const ESPRESSO_ACCENT: Vec4 = rgb(194, 112, 46);
pub const ESPRESSO_ACCENT_BRIGHT: Vec4 = rgb(232, 152, 78);
pub const ESPRESSO_ACCENT_MUTED: Vec4 = rgb(102, 62, 32);
pub const ESPRESSO_TEXT: Vec4 = rgb(240, 232, 224);
pub const ESPRESSO_TEXT_MUTED: Vec4 = rgb(168, 152, 140);

pub const ESPRESSO_COL32_BG_DEEP: u32 = im_col32(22, 18, 16, 255);
pub const ESPRESSO_COL32_BG_CARD: u32 = im_col32(47, 39, 34, 255);
pub const ESPRESSO_COL32_BG_CARD_HOVER: u32 = im_col32(59, 49, 43, 255);
pub const ESPRESSO_COL32_BORDER: u32 = im_col32(68, 57, 50, 255);
pub const ESPRESSO_COL32_ACCENT: u32 = im_col32(194, 112, 46, 255);
pub const ESPRESSO_COL32_ACCENT_GLOW: u32 = im_col32(232, 152, 78, 64);
pub const ESPRESSO_COL32_TEXT: u32 = im_col32(240, 232, 224, 255);
pub const ESPRESSO_COL32_TEXT_MUTED: u32 = im_col32(168, 152, 140, 255);

/// Built-in color themes available in Cairn Hub.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HubThemePreset {
    /// Cool slate charcoal with periwinkle accents (default).
    #[default]
    Obsidian,
    /// Deep indigo-navy with bright cobalt-cyan accents.
    Midnight,
    /// Warm umber charcoal with amber-copper accents.
    Espresso,
}

impl HubThemePreset {
    /// All presets in canonical cycle order.
    pub const ALL: [Self; 3] = [Self::Obsidian, Self::Midnight, Self::Espresso];

    /// Returns all supported presets in cycle order.
    #[must_use]
    pub const fn all() -> [Self; 3] {
        Self::ALL
    }

    /// Returns the human-readable display name for this preset.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Obsidian => "Obsidian",
            Self::Midnight => "Midnight",
            Self::Espresso => "Espresso",
        }
    }

    /// Advances to the next theme preset, wrapping back to [`Self::Obsidian`].
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Obsidian => Self::Midnight,
            Self::Midnight => Self::Espresso,
            Self::Espresso => Self::Obsidian,
        }
    }

    /// Steps to the previous theme preset, wrapping back to [`Self::Espresso`].
    #[must_use]
    pub const fn prev(self) -> Self {
        match self {
            Self::Obsidian => Self::Espresso,
            Self::Midnight => Self::Obsidian,
            Self::Espresso => Self::Midnight,
        }
    }
}

impl fmt::Display for HubThemePreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Complete surface, typography, accent, and packed draw-list palette for a hub theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HubPalette {
    pub bg_deep: Vec4,
    pub bg_sidebar: Vec4,
    pub bg_panel: Vec4,
    pub bg_card: Vec4,
    pub bg_card_hover: Vec4,
    pub bg_input: Vec4,
    pub bg_widget: Vec4,
    pub bg_widget_hover: Vec4,
    pub border: Vec4,
    pub border_subtle: Vec4,
    pub accent: Vec4,
    pub accent_bright: Vec4,
    pub accent_muted: Vec4,
    pub text: Vec4,
    pub text_muted: Vec4,
    pub success: Vec4,
    pub warning: Vec4,
    pub error: Vec4,
    pub col32_bg_deep: u32,
    pub col32_bg_card: u32,
    pub col32_bg_card_hover: u32,
    pub col32_border: u32,
    pub col32_accent: u32,
    pub col32_accent_glow: u32,
    pub col32_text: u32,
    pub col32_text_muted: u32,
    pub col32_success: u32,
    pub col32_warning: u32,
    pub col32_error: u32,
}

const OBSIDIAN_PALETTE: HubPalette = HubPalette {
    bg_deep: OBSIDIAN_BG_DEEP,
    bg_sidebar: OBSIDIAN_BG_SIDEBAR,
    bg_panel: OBSIDIAN_BG_PANEL,
    bg_card: OBSIDIAN_BG_CARD,
    bg_card_hover: OBSIDIAN_BG_CARD_HOVER,
    bg_input: OBSIDIAN_BG_INPUT,
    bg_widget: OBSIDIAN_BG_WIDGET,
    bg_widget_hover: OBSIDIAN_BG_WIDGET_HOVER,
    border: OBSIDIAN_BORDER,
    border_subtle: OBSIDIAN_BORDER_SUBTLE,
    accent: OBSIDIAN_ACCENT,
    accent_bright: OBSIDIAN_ACCENT_BRIGHT,
    accent_muted: OBSIDIAN_ACCENT_MUTED,
    text: OBSIDIAN_TEXT,
    text_muted: OBSIDIAN_TEXT_MUTED,
    success: HUB_SUCCESS,
    warning: HUB_WARNING,
    error: HUB_ERROR,
    col32_bg_deep: OBSIDIAN_COL32_BG_DEEP,
    col32_bg_card: OBSIDIAN_COL32_BG_CARD,
    col32_bg_card_hover: OBSIDIAN_COL32_BG_CARD_HOVER,
    col32_border: OBSIDIAN_COL32_BORDER,
    col32_accent: OBSIDIAN_COL32_ACCENT,
    col32_accent_glow: OBSIDIAN_COL32_ACCENT_GLOW,
    col32_text: OBSIDIAN_COL32_TEXT,
    col32_text_muted: OBSIDIAN_COL32_TEXT_MUTED,
    col32_success: HUB_COL32_SUCCESS,
    col32_warning: HUB_COL32_WARNING,
    col32_error: HUB_COL32_ERROR,
};

const MIDNIGHT_PALETTE: HubPalette = HubPalette {
    bg_deep: MIDNIGHT_BG_DEEP,
    bg_sidebar: MIDNIGHT_BG_SIDEBAR,
    bg_panel: MIDNIGHT_BG_PANEL,
    bg_card: MIDNIGHT_BG_CARD,
    bg_card_hover: MIDNIGHT_BG_CARD_HOVER,
    bg_input: MIDNIGHT_BG_INPUT,
    bg_widget: MIDNIGHT_BG_WIDGET,
    bg_widget_hover: MIDNIGHT_BG_WIDGET_HOVER,
    border: MIDNIGHT_BORDER,
    border_subtle: MIDNIGHT_BORDER_SUBTLE,
    accent: MIDNIGHT_ACCENT,
    accent_bright: MIDNIGHT_ACCENT_BRIGHT,
    accent_muted: MIDNIGHT_ACCENT_MUTED,
    text: MIDNIGHT_TEXT,
    text_muted: MIDNIGHT_TEXT_MUTED,
    success: HUB_SUCCESS,
    warning: HUB_WARNING,
    error: HUB_ERROR,
    col32_bg_deep: MIDNIGHT_COL32_BG_DEEP,
    col32_bg_card: MIDNIGHT_COL32_BG_CARD,
    col32_bg_card_hover: MIDNIGHT_COL32_BG_CARD_HOVER,
    col32_border: MIDNIGHT_COL32_BORDER,
    col32_accent: MIDNIGHT_COL32_ACCENT,
    col32_accent_glow: MIDNIGHT_COL32_ACCENT_GLOW,
    col32_text: MIDNIGHT_COL32_TEXT,
    col32_text_muted: MIDNIGHT_COL32_TEXT_MUTED,
    col32_success: HUB_COL32_SUCCESS,
    col32_warning: HUB_COL32_WARNING,
    col32_error: HUB_COL32_ERROR,
};

const ESPRESSO_PALETTE: HubPalette = HubPalette {
    bg_deep: ESPRESSO_BG_DEEP,
    bg_sidebar: ESPRESSO_BG_SIDEBAR,
    bg_panel: ESPRESSO_BG_PANEL,
    bg_card: ESPRESSO_BG_CARD,
    bg_card_hover: ESPRESSO_BG_CARD_HOVER,
    bg_input: ESPRESSO_BG_INPUT,
    bg_widget: ESPRESSO_BG_WIDGET,
    bg_widget_hover: ESPRESSO_BG_WIDGET_HOVER,
    border: ESPRESSO_BORDER,
    border_subtle: ESPRESSO_BORDER_SUBTLE,
    accent: ESPRESSO_ACCENT,
    accent_bright: ESPRESSO_ACCENT_BRIGHT,
    accent_muted: ESPRESSO_ACCENT_MUTED,
    text: ESPRESSO_TEXT,
    text_muted: ESPRESSO_TEXT_MUTED,
    success: HUB_SUCCESS,
    warning: HUB_WARNING,
    error: HUB_ERROR,
    col32_bg_deep: ESPRESSO_COL32_BG_DEEP,
    col32_bg_card: ESPRESSO_COL32_BG_CARD,
    col32_bg_card_hover: ESPRESSO_COL32_BG_CARD_HOVER,
    col32_border: ESPRESSO_COL32_BORDER,
    col32_accent: ESPRESSO_COL32_ACCENT,
    col32_accent_glow: ESPRESSO_COL32_ACCENT_GLOW,
    col32_text: ESPRESSO_COL32_TEXT,
    col32_text_muted: ESPRESSO_COL32_TEXT_MUTED,
    col32_success: HUB_COL32_SUCCESS,
    col32_warning: HUB_COL32_WARNING,
    col32_error: HUB_COL32_ERROR,
};

/// Returns the [`HubPalette`] corresponding to `preset`.
#[must_use]
pub fn palette(preset: HubThemePreset) -> HubPalette {
    match preset {
        HubThemePreset::Obsidian => OBSIDIAN_PALETTE,
        HubThemePreset::Midnight => MIDNIGHT_PALETTE,
        HubThemePreset::Espresso => ESPRESSO_PALETTE,
    }
}

/// Applies the spacing, rounding, and [`Col`] color table of `preset` to a `rimgui` [`Context`].
pub fn apply_hub_theme(ctx: &mut Context, preset: HubThemePreset) {
    let p = palette(preset);
    let s = &mut ctx.style;

    s.alpha = 1.0;
    s.disabled_alpha = 0.55;
    s.window_rounding = 0.0;
    s.child_rounding = 6.0;
    s.popup_rounding = 6.0;
    s.frame_rounding = 7.0;
    s.grab_rounding = 3.0;
    s.tab_rounding = 4.0;
    s.scrollbar_rounding = 6.0;
    s.window_padding = Vec2::new(10.0, 10.0);
    s.frame_padding = Vec2::new(12.0, 10.0);
    s.item_spacing = Vec2::new(8.0, 6.0);
    s.item_inner_spacing = Vec2::new(6.0, 4.0);
    s.window_border_size = 0.0;
    s.child_border_size = 1.0;
    s.popup_border_size = 1.0;
    s.frame_border_size = 1.0;

    s.colors[Col::Text.index()] = p.text;
    s.colors[Col::TextDisabled.index()] = p.text_muted;
    s.colors[Col::WindowBg.index()] = p.bg_panel;
    s.colors[Col::ChildBg.index()] = p.bg_sidebar;
    s.colors[Col::PopupBg.index()] = p.bg_card;
    s.colors[Col::Border.index()] = p.border;
    s.colors[Col::BorderShadow.index()] = Vec4::ZERO;
    s.colors[Col::FrameBg.index()] = p.bg_input;
    s.colors[Col::FrameBgHovered.index()] = p.bg_widget;
    s.colors[Col::FrameBgActive.index()] = p.bg_widget_hover;
    s.colors[Col::TitleBg.index()] = p.bg_deep;
    s.colors[Col::TitleBgActive.index()] = p.bg_sidebar;
    s.colors[Col::TitleBgCollapsed.index()] = p.bg_deep;
    s.colors[Col::MenuBarBg.index()] = p.bg_sidebar;
    s.colors[Col::ScrollbarBg.index()] = p.bg_deep;
    s.colors[Col::ScrollbarGrab.index()] = p.bg_widget;
    s.colors[Col::ScrollbarGrabHovered.index()] = p.bg_widget_hover;
    s.colors[Col::ScrollbarGrabActive.index()] = p.accent;
    s.colors[Col::CheckMark.index()] = p.accent_bright;
    s.colors[Col::SliderGrab.index()] = p.accent_bright;
    s.colors[Col::SliderGrabActive.index()] = p.accent;
    s.colors[Col::Button.index()] = p.bg_widget;
    s.colors[Col::ButtonHovered.index()] = p.bg_widget_hover;
    s.colors[Col::ButtonActive.index()] = p.accent;
    s.colors[Col::Header.index()] = p.accent_muted;
    s.colors[Col::HeaderHovered.index()] = p.bg_widget_hover;
    s.colors[Col::HeaderActive.index()] = p.accent;
    s.colors[Col::Separator.index()] = p.border_subtle;
    s.colors[Col::SeparatorHovered.index()] = p.accent;
    s.colors[Col::SeparatorActive.index()] = p.accent_bright;
    s.colors[Col::ResizeGrip.index()] = p.border;
    s.colors[Col::ResizeGripHovered.index()] = p.accent;
    s.colors[Col::ResizeGripActive.index()] = p.accent_bright;
    s.colors[Col::InputTextCursor.index()] = p.accent_bright;
    s.colors[Col::Tab.index()] = p.bg_sidebar;
    s.colors[Col::TabHovered.index()] = p.bg_widget_hover;
    s.colors[Col::TabSelected.index()] = p.bg_panel;
    s.colors[Col::TabSelectedOverline.index()] = p.accent_bright;
    s.colors[Col::TabDimmed.index()] = p.bg_deep;
    s.colors[Col::TabDimmedSelected.index()] = p.bg_card;
    s.colors[Col::TableHeaderBg.index()] = p.bg_card;
    s.colors[Col::TableBorderStrong.index()] = p.border;
    s.colors[Col::TableBorderLight.index()] = p.border_subtle;
    s.colors[Col::TableRowBg.index()] = Vec4::ZERO;
    s.colors[Col::TableRowBgAlt.index()] = Vec4::new(1.0, 1.0, 1.0, 0.03);
    s.colors[Col::TextLink.index()] = p.accent_bright;
    s.colors[Col::TextSelectedBg.index()] = Vec4::new(p.accent.x, p.accent.y, p.accent.z, 0.35);
    s.colors[Col::TreeLines.index()] = p.border_subtle;
    s.colors[Col::DragDropTarget.index()] = p.accent_bright;
    s.colors[Col::NavCursor.index()] = p.accent_bright;
    s.colors[Col::NavWindowingHighlight.index()] = Vec4::new(
        p.accent_bright.x,
        p.accent_bright.y,
        p.accent_bright.z,
        0.70,
    );
    s.colors[Col::NavWindowingDimBg.index()] = Vec4::new(0.0, 0.0, 0.0, 0.35);
    s.colors[Col::ModalWindowDimBg.index()] = Vec4::new(0.0, 0.0, 0.0, 0.55);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rimgui::{im_col32_a, im_col32_b, im_col32_g, im_col32_r};

    fn srgb_to_linear(channel: f32) -> f32 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(c: Vec4) -> f32 {
        0.2126 * srgb_to_linear(c.x) + 0.7152 * srgb_to_linear(c.y) + 0.0722 * srgb_to_linear(c.z)
    }

    fn contrast_ratio(a: Vec4, b: Vec4) -> f32 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn assert_opaque_unit_rgba(c: Vec4, name: &str) {
        for (axis, val) in [("r", c.x), ("g", c.y), ("b", c.z), ("a", c.w)] {
            assert!(
                val.is_finite() && (0.0..=1.0).contains(&val),
                "{name}.{axis} out of [0, 1]: {val}"
            );
        }
        assert!(
            (c.w - 1.0).abs() < 1e-6,
            "{name} expected opaque alpha 1.0, got {}",
            c.w
        );
    }

    #[test]
    fn all_presets_have_valid_alpha_and_channel_ranges() {
        for preset in HubThemePreset::all() {
            let p = palette(preset);
            let label = preset.label();

            for (name, color) in [
                ("bg_deep", p.bg_deep),
                ("bg_sidebar", p.bg_sidebar),
                ("bg_panel", p.bg_panel),
                ("bg_card", p.bg_card),
                ("bg_card_hover", p.bg_card_hover),
                ("bg_input", p.bg_input),
                ("bg_widget", p.bg_widget),
                ("bg_widget_hover", p.bg_widget_hover),
                ("border", p.border),
                ("border_subtle", p.border_subtle),
                ("accent", p.accent),
                ("accent_bright", p.accent_bright),
                ("accent_muted", p.accent_muted),
                ("text", p.text),
                ("text_muted", p.text_muted),
                ("success", p.success),
                ("warning", p.warning),
                ("error", p.error),
            ] {
                assert_opaque_unit_rgba(color, &format!("{label}.{name}"));
            }

            assert_eq!(im_col32_a(p.col32_bg_deep), 255);
            assert_eq!(im_col32_a(p.col32_bg_card), 255);
            assert_eq!(im_col32_a(p.col32_bg_card_hover), 255);
            assert_eq!(im_col32_a(p.col32_border), 255);
            assert_eq!(im_col32_a(p.col32_accent), 255);
            assert_eq!(im_col32_a(p.col32_text), 255);
            assert_eq!(im_col32_a(p.col32_text_muted), 255);
            assert_eq!(im_col32_a(p.col32_success), 255);
            assert_eq!(im_col32_a(p.col32_warning), 255);
            assert_eq!(im_col32_a(p.col32_error), 255);

            let glow_alpha = im_col32_a(p.col32_accent_glow);
            assert!(
                glow_alpha > 0 && glow_alpha < 255,
                "{label}.col32_accent_glow should be translucent, got alpha={glow_alpha}"
            );
        }
    }

    #[test]
    fn all_presets_meet_wcag_contrast_targets() {
        for preset in HubThemePreset::all() {
            let p = palette(preset);
            let label = preset.label();

            for (bg_name, bg) in [
                ("bg_deep", p.bg_deep),
                ("bg_sidebar", p.bg_sidebar),
                ("bg_panel", p.bg_panel),
                ("bg_card", p.bg_card),
                ("bg_input", p.bg_input),
            ] {
                let text_ratio = contrast_ratio(p.text, bg);
                assert!(
                    text_ratio >= 7.0,
                    "{label} primary text on {bg_name} contrast too low: {text_ratio:.2}:1"
                );
            }

            for (bg_name, bg) in [
                ("bg_panel", p.bg_panel),
                ("bg_card", p.bg_card),
                ("bg_input", p.bg_input),
            ] {
                let muted_ratio = contrast_ratio(p.text_muted, bg);
                assert!(
                    muted_ratio >= 4.5,
                    "{label} muted text on {bg_name} contrast too low: {muted_ratio:.2}:1"
                );

                let accent_ratio = contrast_ratio(p.accent_bright, bg);
                assert!(
                    accent_ratio >= 4.5,
                    "{label} bright accent on {bg_name} contrast too low: {accent_ratio:.2}:1"
                );
            }
        }
    }

    #[test]
    fn preset_cycling_wraps_cleanly() {
        assert_eq!(HubThemePreset::default(), HubThemePreset::Obsidian);
        assert_eq!(HubThemePreset::Obsidian.next(), HubThemePreset::Midnight);
        assert_eq!(HubThemePreset::Midnight.next(), HubThemePreset::Espresso);
        assert_eq!(HubThemePreset::Espresso.next(), HubThemePreset::Obsidian);

        for preset in HubThemePreset::all() {
            assert_eq!(preset.next().prev(), preset);
            assert_eq!(preset.prev().next(), preset);
            assert_eq!(preset.next().next().next(), preset);
            assert!(!preset.label().is_empty());
            assert_eq!(preset.to_string(), preset.label());
        }

        let obs = palette(HubThemePreset::Obsidian);
        let mid = palette(HubThemePreset::Midnight);
        let esp = palette(HubThemePreset::Espresso);
        assert_ne!(obs.bg_panel, mid.bg_panel);
        assert_ne!(mid.bg_panel, esp.bg_panel);
        assert_ne!(obs.bg_panel, esp.bg_panel);
    }

    #[test]
    fn palette_col32_matches_vec4_rgb() {
        fn assert_rgb_close(v: Vec4, packed: u32, name: &str) {
            let vr = (v.x * 255.0).round() as i16;
            let vg = (v.y * 255.0).round() as i16;
            let vb = (v.z * 255.0).round() as i16;
            assert!(
                (vr - im_col32_r(packed) as i16).abs() <= 1,
                "{name} R mismatch"
            );
            assert!(
                (vg - im_col32_g(packed) as i16).abs() <= 1,
                "{name} G mismatch"
            );
            assert!(
                (vb - im_col32_b(packed) as i16).abs() <= 1,
                "{name} B mismatch"
            );
        }

        for preset in HubThemePreset::all() {
            let p = palette(preset);
            assert_rgb_close(p.bg_deep, p.col32_bg_deep, "bg_deep");
            assert_rgb_close(p.bg_card, p.col32_bg_card, "bg_card");
            assert_rgb_close(p.bg_card_hover, p.col32_bg_card_hover, "bg_card_hover");
            assert_rgb_close(p.border, p.col32_border, "border");
            assert_rgb_close(p.accent, p.col32_accent, "accent");
            assert_rgb_close(p.accent_bright, p.col32_accent_glow, "accent_glow");
            assert_rgb_close(p.text, p.col32_text, "text");
            assert_rgb_close(p.text_muted, p.col32_text_muted, "text_muted");
            assert_rgb_close(p.success, p.col32_success, "success");
            assert_rgb_close(p.warning, p.col32_warning, "warning");
            assert_rgb_close(p.error, p.col32_error, "error");
        }
    }

    #[test]
    fn apply_hub_theme_populates_rimgui_context() {
        for preset in HubThemePreset::all() {
            let mut ctx = Context::new();
            apply_hub_theme(&mut ctx, preset);
            let p = palette(preset);

            assert!((ctx.style.alpha - 1.0).abs() < 1e-6);
            assert_eq!(ctx.style.colors[Col::Text.index()], p.text);
            assert_eq!(ctx.style.colors[Col::TextDisabled.index()], p.text_muted);
            assert_eq!(ctx.style.colors[Col::WindowBg.index()], p.bg_panel);
            assert_eq!(ctx.style.colors[Col::ChildBg.index()], p.bg_sidebar);
            assert_eq!(ctx.style.colors[Col::PopupBg.index()], p.bg_card);
            assert_eq!(ctx.style.colors[Col::Border.index()], p.border);
            assert_eq!(ctx.style.colors[Col::FrameBg.index()], p.bg_input);
            assert_eq!(ctx.style.colors[Col::Button.index()], p.bg_widget);
            assert_eq!(ctx.style.colors[Col::ButtonActive.index()], p.accent);
            assert_eq!(ctx.style.colors[Col::TabSelected.index()], p.bg_panel);
            assert_eq!(ctx.style.colors[Col::CheckMark.index()], p.accent_bright);

            for (idx, col) in ctx.style.colors.iter().enumerate() {
                for comp in [col.x, col.y, col.z, col.w] {
                    assert!(
                        comp.is_finite() && (0.0..=1.0).contains(&comp),
                        "Col[{idx}] component out of [0, 1]: {comp}"
                    );
                }
            }
        }
    }
}
