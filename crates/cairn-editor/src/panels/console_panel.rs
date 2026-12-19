//! Unity/Unreal-style filterable Console panel for the Cairn editor.
//!
//! Provides severity filter toggles (Info / Warn / Error) with live counts,
//! a case-insensitive search bar, a Clear button, and a scrollable log feed
//! styled with the editor's Graphite Dark palette.

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, ScrollArea, Stroke, TextEdit,
};

// Graphite Dark palette matching `cairn-editor/src/main.rs`.
const C_BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29);
const C_BG_PANEL: Color32 = Color32::from_rgb(24, 28, 36);
const C_BG_ROW_ALT: Color32 = Color32::from_rgb(29, 34, 44);
const C_BG_WIDGET: Color32 = Color32::from_rgb(39, 45, 57);
const C_BORDER: Color32 = Color32::from_rgb(41, 47, 59);
const C_SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80);
const C_TEXT: Color32 = Color32::from_rgb(226, 232, 240);
const C_MUTED: Color32 = Color32::from_rgb(138, 148, 166);

// Severity colors.
const C_INFO_FG: Color32 = Color32::from_rgb(125, 190, 252);
const C_INFO_BG: Color32 = Color32::from_rgb(22, 38, 56);
const C_INFO_BORDER: Color32 = Color32::from_rgb(44, 86, 134);

const C_WARN_FG: Color32 = Color32::from_rgb(245, 196, 81);
const C_WARN_BG: Color32 = Color32::from_rgb(52, 41, 18);
const C_WARN_BORDER: Color32 = Color32::from_rgb(124, 92, 32);

const C_ERROR_FG: Color32 = Color32::from_rgb(248, 138, 138);
const C_ERROR_BG: Color32 = Color32::from_rgb(58, 25, 29);
const C_ERROR_BORDER: Color32 = Color32::from_rgb(132, 48, 56);

const C_DANGER_TEXT: Color32 = Color32::from_rgb(248, 165, 165);

/// Severity level for a [`ConsoleMessage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConsoleLevel {
    Info,
    Warn,
    Error,
}

impl ConsoleLevel {
    /// Short uppercase label displayed in badges and accessibility text.
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }

    /// Compact single-character glyph shown inside the severity badge.
    pub fn glyph(self) -> &'static str {
        match self {
            Self::Info => "i",
            Self::Warn => "!",
            Self::Error => "×",
        }
    }

    /// Foreground color for text and icons of this severity.
    pub fn color(self) -> Color32 {
        match self {
            Self::Info => C_INFO_FG,
            Self::Warn => C_WARN_FG,
            Self::Error => C_ERROR_FG,
        }
    }

    /// Subtle background fill for active pills and badges.
    pub fn bg_color(self) -> Color32 {
        match self {
            Self::Info => C_INFO_BG,
            Self::Warn => C_WARN_BG,
            Self::Error => C_ERROR_BG,
        }
    }

    /// Border stroke color for active pills and badges.
    pub fn border_color(self) -> Color32 {
        match self {
            Self::Info => C_INFO_BORDER,
            Self::Warn => C_WARN_BORDER,
            Self::Error => C_ERROR_BORDER,
        }
    }
}

impl From<log::Level> for ConsoleLevel {
    fn from(level: log::Level) -> Self {
        match level {
            log::Level::Error => Self::Error,
            log::Level::Warn => Self::Warn,
            log::Level::Info | log::Level::Debug | log::Level::Trace => Self::Info,
        }
    }
}

/// A single log entry rendered in the Console panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleMessage {
    pub level: ConsoleLevel,
    pub text: String,
    pub source: Option<String>,
    pub timestamp: Option<String>,
    /// Repeat count for collapsed identical log entries (defaults to `1`).
    pub count: u32,
}

impl ConsoleMessage {
    /// Creates a new console message with the given severity level and text.
    pub fn new(level: ConsoleLevel, text: impl Into<String>) -> Self {
        Self {
            level,
            text: text.into(),
            source: None,
            timestamp: None,
            count: 1,
        }
    }

    /// Creates an informational console message.
    pub fn info(text: impl Into<String>) -> Self {
        Self::new(ConsoleLevel::Info, text)
    }

    /// Creates a warning console message.
    pub fn warn(text: impl Into<String>) -> Self {
        Self::new(ConsoleLevel::Warn, text)
    }

    /// Creates an error console message.
    pub fn error(text: impl Into<String>) -> Self {
        Self::new(ConsoleLevel::Error, text)
    }

    /// Attaches an optional source/module label (e.g. `"cairn_render"`).
    pub fn with_source(mut self, source: impl Into<String>) -> Self {
        self.source = Some(source.into());
        self
    }

    /// Attaches an optional timestamp string (e.g. `"12:04:19"`).
    pub fn with_timestamp(mut self, timestamp: impl Into<String>) -> Self {
        self.timestamp = Some(timestamp.into());
        self
    }

    /// Sets the repeat count displayed as a pill when greater than `1`.
    pub fn with_count(mut self, count: u32) -> Self {
        self.count = count.max(1);
        self
    }
}

/// Filter state controlling which [`ConsoleMessage`] entries are visible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleFilter {
    pub show_info: bool,
    pub show_warn: bool,
    pub show_error: bool,
    pub query: String,
}

impl Default for ConsoleFilter {
    fn default() -> Self {
        Self {
            show_info: true,
            show_warn: true,
            show_error: true,
            query: String::new(),
        }
    }
}

impl ConsoleFilter {
    /// Returns `true` if `msg` passes both the severity toggles and search query.
    pub fn matches(&self, msg: &ConsoleMessage) -> bool {
        let level_enabled = match msg.level {
            ConsoleLevel::Info => self.show_info,
            ConsoleLevel::Warn => self.show_warn,
            ConsoleLevel::Error => self.show_error,
        };
        if !level_enabled {
            return false;
        }

        let needle = self.query.trim();
        if needle.is_empty() {
            return true;
        }

        let needle_lower = needle.to_ascii_lowercase();
        if msg.text.to_ascii_lowercase().contains(&needle_lower) {
            return true;
        }
        if let Some(source) = &msg.source
            && source.to_ascii_lowercase().contains(&needle_lower)
        {
            return true;
        }
        false
    }

    /// Resets all severity toggles to enabled and clears the search query.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Counts `(info, warn, error)` messages in the slice regardless of active filter.
    pub fn count_by_level(messages: &[ConsoleMessage]) -> (usize, usize, usize) {
        let mut info = 0;
        let mut warn = 0;
        let mut error = 0;
        for msg in messages {
            match msg.level {
                ConsoleLevel::Info => info += 1,
                ConsoleLevel::Warn => warn += 1,
                ConsoleLevel::Error => error += 1,
            }
        }
        (info, warn, error)
    }
}

/// Renders the filterable Unity/Unreal-style Console panel inside `ui`.
///
/// Returns `true` if the user clicked the **Clear** button this frame.
pub fn show_console_panel(
    ui: &mut egui::Ui,
    filter: &mut ConsoleFilter,
    messages: &[ConsoleMessage],
) -> bool {
    let mut clear_clicked = false;
    let (info_count, warn_count, error_count) = ConsoleFilter::count_by_level(messages);

    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);

    // Top toolbar: Clear button, severity toggle pills with counts, and search box.
    Frame::new()
        .fill(C_BG_PANEL)
        .stroke(Stroke::new(1.0, C_BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let clear_btn = egui::Button::new(RichText::new("Clear").size(11.5).color(
                    if messages.is_empty() {
                        C_MUTED
                    } else {
                        C_DANGER_TEXT
                    },
                ))
                .fill(C_BG_WIDGET)
                .stroke(Stroke::new(1.0, C_SUB_BORDER))
                .corner_radius(CornerRadius::same(3));

                if ui
                    .add_enabled(!messages.is_empty(), clear_btn)
                    .on_hover_text("Clear all console messages")
                    .clicked()
                {
                    clear_clicked = true;
                }

                ui.separator();

                draw_level_toggle(ui, ConsoleLevel::Info, info_count, &mut filter.show_info);
                draw_level_toggle(ui, ConsoleLevel::Warn, warn_count, &mut filter.show_warn);
                draw_level_toggle(ui, ConsoleLevel::Error, error_count, &mut filter.show_error);

                ui.separator();

                // Search query bar filling remaining toolbar width.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !filter.query.is_empty() {
                        let clear_query_btn =
                            egui::Button::new(RichText::new("×").size(11.5).color(C_MUTED))
                                .fill(C_BG_WIDGET)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(3));
                        if ui
                            .add(clear_query_btn)
                            .on_hover_text("Clear search filter")
                            .clicked()
                        {
                            filter.query.clear();
                        }
                    }

                    let desired_w = ui.available_width().max(80.0);
                    ui.add_sized(
                        [desired_w, 22.0],
                        TextEdit::singleline(&mut filter.query)
                            .hint_text("Filter console...")
                            .background_color(C_BG_INPUT),
                    );
                });
            });
        });

    let visible: Vec<&ConsoleMessage> = messages.iter().filter(|m| filter.matches(m)).collect();

    // Scrollable message feed.
    let feed_height = (ui.available_height() - 22.0).max(60.0);
    Frame::new()
        .fill(C_BG_INPUT)
        .stroke(Stroke::new(1.0, C_BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .id_salt("console_log_scroll")
                .max_height(feed_height)
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if messages.is_empty() {
                        draw_empty_state(
                            ui,
                            "Console is empty — runtime logs, warnings, and errors appear here.",
                        );
                    } else if visible.is_empty() {
                        draw_empty_state(ui, "No messages match the current filter.");
                    } else {
                        for (idx, msg) in visible.iter().enumerate() {
                            draw_message_row(ui, idx, msg);
                        }
                    }
                });
        });

    // Compact footer summary.
    ui.horizontal(|ui| {
        let summary = if visible.len() == messages.len() {
            let noun = if messages.len() == 1 {
                "message"
            } else {
                "messages"
            };
            format!("{} {}", messages.len(), noun)
        } else {
            format!("Showing {} of {} messages", visible.len(), messages.len())
        };
        ui.label(RichText::new(summary).size(10.5).color(C_MUTED));
    });

    clear_clicked
}

fn draw_level_toggle(ui: &mut egui::Ui, level: ConsoleLevel, count: usize, enabled: &mut bool) {
    let (fill, stroke, text_color) = if *enabled {
        (
            level.bg_color(),
            Stroke::new(1.0, level.border_color()),
            level.color(),
        )
    } else {
        (C_BG_PANEL, Stroke::new(1.0, C_BORDER), C_MUTED)
    };

    let label = format!("{} {}", level.glyph(), count);
    let btn = egui::Button::new(RichText::new(label).size(11.5).strong().color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(10));

    let tooltip = if *enabled {
        format!("Hide {} messages", level.label())
    } else {
        format!("Show {} messages", level.label())
    };

    if ui.add(btn).on_hover_text(tooltip).clicked() {
        *enabled = !*enabled;
    }
}

fn draw_message_row(ui: &mut egui::Ui, row_index: usize, msg: &ConsoleMessage) {
    let bg = if row_index.is_multiple_of(2) {
        C_BG_PANEL
    } else {
        C_BG_ROW_ALT
    };

    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(2))
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Severity badge pill.
                Frame::new()
                    .fill(msg.level.bg_color())
                    .stroke(Stroke::new(1.0, msg.level.border_color()))
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(5, 0))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(msg.level.glyph())
                                .size(11.0)
                                .strong()
                                .monospace()
                                .color(msg.level.color()),
                        );
                    });

                if let Some(ts) = &msg.timestamp {
                    ui.label(RichText::new(ts).size(10.5).monospace().color(C_MUTED));
                }

                if let Some(source) = &msg.source {
                    ui.label(
                        RichText::new(format!("[{source}]"))
                            .size(10.5)
                            .monospace()
                            .color(C_MUTED),
                    );
                }

                let text_color = match msg.level {
                    ConsoleLevel::Info => C_TEXT,
                    ConsoleLevel::Warn => C_WARN_FG,
                    ConsoleLevel::Error => C_ERROR_FG,
                };

                ui.add(
                    egui::Label::new(
                        RichText::new(&msg.text)
                            .size(11.5)
                            .monospace()
                            .color(text_color),
                    )
                    .wrap()
                    .selectable(true),
                );

                if msg.count > 1 {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        Frame::new()
                            .fill(C_BG_WIDGET)
                            .stroke(Stroke::new(1.0, C_SUB_BORDER))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(5, 1))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!("×{}", msg.count))
                                        .size(10.0)
                                        .strong()
                                        .color(C_TEXT),
                                );
                            });
                    });
                }
            });
        });
}

fn draw_empty_state(ui: &mut egui::Ui, message: &str) {
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(message).size(11.5).italics().color(C_MUTED));
    });
    ui.add_space(16.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_filter_shows_all_levels_with_empty_query() {
        let filter = ConsoleFilter::default();
        assert!(filter.show_info);
        assert!(filter.show_warn);
        assert!(filter.show_error);
        assert!(filter.query.is_empty());
    }

    #[test]
    fn filter_matches_level_toggles() {
        let info = ConsoleMessage::info("Scene loaded");
        let warn = ConsoleMessage::warn("Missing normal map");
        let error = ConsoleMessage::error("Shader compile failed");

        let mut filter = ConsoleFilter {
            show_info: false,
            show_warn: true,
            show_error: false,
            query: String::new(),
        };

        assert!(!filter.matches(&info));
        assert!(filter.matches(&warn));
        assert!(!filter.matches(&error));

        filter.reset();
        assert!(filter.matches(&info));
        assert!(filter.matches(&warn));
        assert!(filter.matches(&error));
    }

    #[test]
    fn filter_matches_query_case_insensitively_on_text_and_source() {
        let msg =
            ConsoleMessage::warn("Fallback texture bound").with_source("cairn_render::material");

        let mut filter = ConsoleFilter {
            query: "FALLBACK".to_owned(),
            ..Default::default()
        };
        assert!(filter.matches(&msg));

        filter.query = "material".to_owned();
        assert!(filter.matches(&msg));

        filter.query = "physics".to_owned();
        assert!(!filter.matches(&msg));
    }

    #[test]
    fn count_by_level_tallies_each_severity() {
        let messages = vec![
            ConsoleMessage::info("one"),
            ConsoleMessage::info("two"),
            ConsoleMessage::warn("three"),
            ConsoleMessage::error("four"),
            ConsoleMessage::error("five"),
            ConsoleMessage::error("six"),
        ];
        assert_eq!(ConsoleFilter::count_by_level(&messages), (2, 1, 3));
    }

    #[test]
    fn log_level_conversion_maps_expected_severities() {
        assert_eq!(ConsoleLevel::from(log::Level::Error), ConsoleLevel::Error);
        assert_eq!(ConsoleLevel::from(log::Level::Warn), ConsoleLevel::Warn);
        assert_eq!(ConsoleLevel::from(log::Level::Info), ConsoleLevel::Info);
        assert_eq!(ConsoleLevel::from(log::Level::Debug), ConsoleLevel::Info);
        assert_eq!(ConsoleLevel::from(log::Level::Trace), ConsoleLevel::Info);
    }

    #[test]
    fn show_console_panel_renders_empty_filtered_and_populated_states() {
        let ctx = egui::Context::default();
        let mut filter = ConsoleFilter::default();

        // Empty state.
        let mut cleared = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                cleared = show_console_panel(ui, &mut filter, &[]);
            });
        });
        out.textures_delta.clear();
        assert!(!cleared);

        let messages = vec![
            ConsoleMessage::info("Loaded main.scene")
                .with_timestamp("12:00:01")
                .with_source("cairn_editor"),
            ConsoleMessage::warn("High shadow bias detected")
                .with_timestamp("12:00:02")
                .with_count(3),
            ConsoleMessage::error("Failed to bind pipeline layout")
                .with_timestamp("12:00:03")
                .with_source("cairn_render"),
        ];

        // Populated state.
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                cleared = show_console_panel(ui, &mut filter, &messages);
            });
        });
        out.textures_delta.clear();
        assert!(!cleared);

        // Filtered-empty state.
        filter.query = "nonexistent_needle".to_owned();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                cleared = show_console_panel(ui, &mut filter, &messages);
            });
        });
        out.textures_delta.clear();
        assert!(!cleared);
    }
}
