//! Shared visual controls for the launcher. Hit testing stays in rimgui so
//! scrolled content and buttons use the same coordinates and active IDs.

use crate::hub_icons::{self, Icon};
use crate::hub_layout::{HubLayoutMetrics, truncate_middle};
use crate::hub_theme::{HubPalette, HubThemePreset};
use crate::{HubNav, ToastLevel};
use rimgui::{
    ButtonFlags, Color, Context, DrawFlags, FontAtlas, HoveredFlags, Rect, Vec2, invisible_button,
};

pub struct HubFonts {
    pub small: FontAtlas,
    pub heading: FontAtlas,
    pub title: FontAtlas,
}

pub struct HubUi<'a> {
    pub ctx: &'a mut Context,
    pub fonts: &'a HubFonts,
    pub pal: HubPalette,
}

#[derive(Clone, Copy)]
pub enum Face {
    Small,
    Body,
    Heading,
    Title,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Button {
    Primary,
    Secondary,
    Quiet,
    Selected,
    Disabled,
}

pub fn rect(p: Vec2, w: f32, h: f32) -> Rect {
    Rect::from_pos_size(p, Vec2::new(w, h))
}

/// rimgui processes an outside click when it reaches the active text field.
/// Release focus first so buttons submitted earlier can take that same click.
/// A click within the field reactivates it and positions the caret normally.
pub fn prepare_input(ctx: &mut Context) {
    if ctx.io.mouse_clicked[rimgui::MouseButton::Left.index()]
        && ctx.input_text_id.is_valid()
        && ctx.active_id == ctx.input_text_id
    {
        ctx.clear_active_id();
        ctx.input_text_id = rimgui::Id::INVALID;
    }
}

/// Truncate by actual glyph advances, including wide and non-ASCII names.
pub fn fit(font: &FontAtlas, text: &str, width: f32) -> String {
    if font.calc_text_size(text).x <= width {
        return text.to_owned();
    }
    let mut lo = 0;
    let mut hi = text.chars().count();
    while lo + 1 < hi {
        let n = (lo + hi) / 2;
        if font.calc_text_size(&truncate_middle(text, n)).x <= width {
            lo = n;
        } else {
            hi = n;
        }
    }
    truncate_middle(text, lo)
}

impl HubUi<'_> {
    pub fn accent(&self) -> u32 {
        Color::from(self.pal.accent_bright).to_u32()
    }

    /// Position text by its left edge and vertical centre.
    pub fn label(&mut self, face: Face, pos: Vec2, color: u32, text: &str) {
        let font = match face {
            Face::Small => &self.fonts.small,
            Face::Body => &self.ctx.fonts,
            Face::Heading => &self.fonts.heading,
            Face::Title => &self.fonts.title,
        };
        let idx = self.ctx.current_window().draw_list_idx;
        let pos = Vec2::new(pos.x.round(), (pos.y - font.font_size * 0.5).round());
        self.ctx.draw_lists[idx].add_text_with_atlas(font, pos, color, text);
    }

    pub fn line(&mut self, p: Vec2, width: f32) {
        self.ctx.current_draw_list_mut().add_rect_filled(
            p,
            p + Vec2::new(width, 1.0),
            self.pal.col32_border,
        );
    }

    pub fn fill(&mut self, area: Rect, color: u32, radius: f32) {
        self.ctx.current_draw_list_mut().add_rect_filled_ex(
            area.min,
            area.max,
            color,
            radius,
            DrawFlags::ROUND_CORNERS_ALL,
        );
    }

    pub fn outline(&mut self, area: Rect, color: u32, radius: f32) {
        self.ctx.current_draw_list_mut().add_rect_ex(
            area.min,
            area.max,
            color,
            radius,
            DrawFlags::ROUND_CORNERS_ALL,
            1.0,
        );
    }

    pub fn hit(&mut self, id: &str, area: Rect) -> (bool, bool) {
        self.ctx.set_cursor_screen_pos(area.min);
        let clicked = invisible_button(self.ctx, id, area.max - area.min, ButtonFlags::NONE);
        if self.ctx.nav_cursor_visible
            && self.ctx.nav_window_idx == self.ctx.current_window_idx
            && self.ctx.nav_id == self.ctx.last_item_data.id
        {
            let pad = Vec2::new(2.0, 2.0);
            self.outline(
                Rect::new(area.min - pad, area.max + pad),
                self.accent(),
                8.0,
            );
        }
        (clicked, self.ctx.is_item_hovered(HoveredFlags::NONE))
    }

    pub fn button(&mut self, id: &str, area: Rect, icon: Icon, label: &str, kind: Button) -> bool {
        let pal = self.pal;
        let (clicked, hover) = if kind == Button::Disabled {
            (false, false)
        } else {
            self.hit(id, area)
        };
        let active = hover && self.ctx.is_item_active();
        let fg = match kind {
            Button::Primary => pal.col32_bg_deep,
            Button::Selected => self.accent(),
            Button::Disabled => pal.col32_text_muted,
            Button::Quiet if !hover => pal.col32_text_muted,
            _ => pal.col32_text,
        };
        match kind {
            Button::Primary => {
                self.fill(
                    area,
                    if active {
                        pal.col32_accent
                    } else if hover {
                        pal.col32_text
                    } else {
                        self.accent()
                    },
                    7.0,
                );
            }
            Button::Secondary | Button::Disabled => {
                self.fill(
                    area,
                    if hover {
                        pal.col32_bg_card_hover
                    } else {
                        pal.col32_bg_card
                    },
                    7.0,
                );
                self.outline(
                    area,
                    if active {
                        self.accent()
                    } else {
                        pal.col32_border
                    },
                    7.0,
                );
            }
            Button::Selected => self.fill(area, pal.col32_accent_glow, 7.0),
            Button::Quiet if hover => self.fill(area, pal.col32_bg_card_hover, 6.0),
            _ => {}
        }
        let icon_space = if icon == Icon::None {
            0.0
        } else if label.is_empty() {
            16.0
        } else {
            24.0
        };
        let width = self.ctx.fonts.calc_text_size(label).x + icon_space;
        let start = area.center() - Vec2::new(width * 0.5, 0.0);
        icon.draw(
            self.ctx.current_draw_list_mut(),
            start + Vec2::new(8.0, 0.0),
            fg,
        );
        self.label(Face::Body, start + Vec2::new(icon_space, 0.0), fg, label);
        clicked
    }

    pub fn sidebar(
        &mut self,
        layout: &HubLayoutMetrics,
        nav: &mut HubNav,
        theme: HubThemePreset,
    ) -> (bool, bool) {
        use Face::*;
        use HubNav::*;
        let pal = self.pal;
        let w = layout.sidebar_w.floor();
        let h = layout.content_h;
        let accent = self.accent();
        self.ctx.current_draw_list_mut().add_image(
            crate::TEX_ID_HUB_ICON,
            Vec2::new(14.0, 24.0),
            Vec2::new(54.0, 64.0),
        );
        self.label(Heading, Vec2::new(61.0, 44.0), pal.col32_text, "Cairn Hub");

        let compact = h < 565.0;
        let heading = if compact { 82.0 } else { 100.0 };
        let step = if compact { 40.0 } else { 46.0 };
        let groups = [
            (
                "WORKSPACE",
                [
                    (Projects, Icon::Grid, "Projects"),
                    (Create, Icon::Add, "New project"),
                    (Open, Icon::Folder, "Open project"),
                ],
            ),
            (
                "ENGINE",
                [
                    (Installs, Icon::Layers, "Installs"),
                    (Collab, Icon::People, "Join collab"),
                    (Updates, Icon::Update, "Updates"),
                ],
            ),
        ];
        for (idx, (section, items)) in groups.iter().enumerate() {
            let top = heading + idx as f32 * (step * 3.0 + if compact { 36.0 } else { 54.0 });
            self.label(Small, Vec2::new(24.0, top), pal.col32_text_muted, section);
            for (row, &(page, icon, title)) in items.iter().enumerate() {
                let p = Vec2::new(12.0, top + 17.0 + step * row as f32);
                let area = rect(p, w - 24.0, 38.0);
                let (clicked, hovered) = self.hit(title, area);
                let active = *nav == page;
                if active || hovered {
                    self.fill(
                        area,
                        if active {
                            pal.col32_accent_glow
                        } else {
                            pal.col32_bg_card
                        },
                        7.0,
                    );
                }
                let ink = if active {
                    accent
                } else if hovered {
                    pal.col32_text
                } else {
                    pal.col32_text_muted
                };
                icon.draw(
                    self.ctx.current_draw_list_mut(),
                    p + Vec2::new(20.0, 19.0),
                    ink,
                );
                self.label(Body, p + Vec2::new(40.0, 19.0), ink, title);
                if clicked {
                    *nav = page;
                }
            }
        }
        let sandbox = self.button(
            "##sandbox",
            rect(Vec2::new(12.0, h - 102.0), w - 24.0, 36.0),
            Icon::Launch,
            "Sandbox",
            Button::Secondary,
        );
        let theme_clicked = self.button(
            "##theme",
            rect(Vec2::new(12.0, h - 52.0), w - 24.0, 36.0),
            Icon::Theme,
            theme.label(),
            Button::Quiet,
        );
        if self.ctx.is_item_hovered(HoveredFlags::NONE) {
            rimgui::set_tooltip(self.ctx, "Change theme");
        }
        (sandbox, theme_clicked)
    }

    pub fn status(
        &mut self,
        layout: &HubLayoutMetrics,
        message: &str,
        level: ToastLevel,
        missing: usize,
    ) {
        let pal = self.pal;
        let screen_w = layout.content_x + layout.content_w;
        let y = layout.content_h + layout.status_h / 2.0;
        self.line(Vec2::new(0.0, layout.content_h), screen_w);
        let color = match level {
            ToastLevel::Error => pal.col32_error,
            ToastLevel::Warn => pal.col32_warning,
            ToastLevel::Ok => pal.col32_success,
            ToastLevel::Info => pal.col32_text_muted,
        };
        self.label(
            Face::Small,
            Vec2::new(24.0, y),
            pal.col32_text_muted,
            concat!("Cairn Engine ", env!("CARGO_PKG_VERSION")),
        );
        self.label(
            Face::Small,
            Vec2::new(layout.content_x + 28.0, y),
            color,
            &fit(&self.fonts.small, message, layout.content_w - 235.0),
        );
        let (ink, health) = if missing == 0 {
            (pal.col32_success, "Runtime ready".to_string())
        } else {
            (pal.col32_warning, format!("{missing} missing DLLs"))
        };
        let x = screen_w - 28.0 - self.fonts.small.calc_text_size(&health).x;
        hub_icons::draw_status_dot(
            self.ctx.current_draw_list_mut(),
            Vec2::new(x - 12.0, y),
            3.5,
            ink,
        );
        self.label(Face::Small, Vec2::new(x, y), pal.col32_text_muted, &health);
    }
}
