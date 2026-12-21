//! Unreal/Unity-style CPU Frame & Scope Profiler panel for the Cairn editor.
//!
//! Renders a Graphite Dark toolbar with Pause/Resume and Clear controls, a
//! frame-time sparkline bar chart with 8.3 ms (120 FPS) and 16.6 ms (60 FPS)
//! guide lines, and a sortable/filterable CPU scope breakdown table backed by
//! [`cairn_tools::Profiler`].

use std::collections::VecDeque;
use std::time::Duration;

use cairn_tools::Profiler;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

// Graphite Dark palette matching `cairn-editor/src/main.rs` and sibling panels.
const C_BG_INPUT: Color32 = Color32::from_rgb(15, 18, 24);
const C_CARD_BG: Color32 = Color32::from_rgb(28, 33, 42);
const C_ROW_ALT: Color32 = Color32::from_rgb(23, 27, 35);
const C_ROW_HOVER: Color32 = Color32::from_rgb(38, 45, 58);
const C_BORDER: Color32 = Color32::from_rgb(41, 47, 59);
const C_SUB_BORDER: Color32 = Color32::from_rgb(56, 64, 80);
const C_TEXT: Color32 = Color32::from_rgb(226, 232, 240);
const C_MUTED: Color32 = Color32::from_rgb(138, 148, 166);
const C_BLUE_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245);
const C_GREEN_OK: Color32 = Color32::from_rgb(52, 211, 153);
const C_GREEN_BG: Color32 = Color32::from_rgb(20, 48, 41);
const C_GREEN_BORDER: Color32 = Color32::from_rgb(42, 112, 87);
const C_AMBER: Color32 = Color32::from_rgb(245, 184, 76);
const C_AMBER_BG: Color32 = Color32::from_rgb(56, 42, 20);
const C_AMBER_BORDER: Color32 = Color32::from_rgb(122, 92, 38);
const C_DANGER_TEXT: Color32 = Color32::from_rgb(248, 113, 113);
const C_BAR_BG: Color32 = Color32::from_black_alpha(110);
const C_SHADOW: Color32 = Color32::from_black_alpha(90);

/// Default number of frames kept in [`ProfilerPanelState::frame_times_ms`].
pub const DEFAULT_FRAME_CAPACITY: usize = 120;

/// Target frame budget for 120 FPS in milliseconds.
pub const BUDGET_120_FPS_MS: f32 = 8.3;

/// Target frame budget for 60 FPS in milliseconds.
pub const BUDGET_60_FPS_MS: f32 = 16.6;

/// Target frame budget for 30 FPS in milliseconds.
pub const BUDGET_30_FPS_MS: f32 = 33.3;

/// Active sort column for the scope breakdown table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProfilerSortKey {
    Name,
    LastMs,
    #[default]
    AvgMs,
    MaxMs,
    Calls,
}

/// Persistent UI state for the Profiler panel.
#[derive(Debug, Clone)]
pub struct ProfilerPanelState {
    /// Rolling ring buffer of frame durations in milliseconds (oldest first).
    pub frame_times_ms: VecDeque<f32>,
    /// Maximum number of samples retained in `frame_times_ms`.
    pub capacity: usize,
    /// When `true`, incoming frame samples are ignored so the user can inspect spikes.
    pub paused: bool,
    /// Case-insensitive substring filter applied to scope names.
    pub filter_query: String,
    /// Column used to sort the scope breakdown table.
    pub sort_by: ProfilerSortKey,
    /// Sort direction (`true` = descending).
    pub sort_desc: bool,
}

impl Default for ProfilerPanelState {
    fn default() -> Self {
        Self::new(DEFAULT_FRAME_CAPACITY)
    }
}

impl ProfilerPanelState {
    /// Creates a new profiler panel state with the given ring-buffer capacity.
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            frame_times_ms: VecDeque::with_capacity(cap),
            capacity: cap,
            paused: false,
            filter_query: String::new(),
            sort_by: ProfilerSortKey::AvgMs,
            sort_desc: true,
        }
    }

    /// Pushes a frame duration sample in milliseconds unless the panel is paused.
    /// Non-finite or negative values are clamped to `0.0`.
    pub fn push_frame_ms(&mut self, ms: f32) {
        if self.paused {
            return;
        }
        let sample = if ms.is_finite() && ms > 0.0 { ms } else { 0.0 };
        if self.frame_times_ms.len() >= self.capacity {
            let overflow = self.frame_times_ms.len() + 1 - self.capacity;
            self.frame_times_ms.drain(..overflow);
        }
        self.frame_times_ms.push_back(sample);
    }

    /// Convenience helper to record a [`Duration`] as milliseconds.
    pub fn push_frame_duration(&mut self, duration: Duration) {
        self.push_frame_ms(duration.as_secs_f32() * 1000.0);
    }

    /// Clears all buffered frame-time samples.
    pub fn clear(&mut self) {
        self.frame_times_ms.clear();
    }

    /// Returns the most recent frame time in ms, or `0.0` if empty.
    pub fn latest_ms(&self) -> f32 {
        self.frame_times_ms.back().copied().unwrap_or(0.0)
    }

    /// Returns the arithmetic mean of buffered frame times in ms.
    pub fn avg_ms(&self) -> f32 {
        if self.frame_times_ms.is_empty() {
            return 0.0;
        }
        let sum: f32 = self.frame_times_ms.iter().copied().sum();
        sum / self.frame_times_ms.len() as f32
    }

    /// Returns the peak frame time in the current ring buffer.
    pub fn max_ms(&self) -> f32 {
        self.frame_times_ms.iter().copied().fold(0.0_f32, f32::max)
    }

    /// Returns the estimated FPS derived from the average frame time.
    pub fn fps(&self) -> f32 {
        let avg = self.avg_ms();
        if avg > 0.001 { 1000.0 / avg } else { 0.0 }
    }

    fn toggle_sort(&mut self, key: ProfilerSortKey) {
        if self.sort_by == key {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort_by = key;
            self.sort_desc = !matches!(key, ProfilerSortKey::Name);
        }
    }
}

/// Returns the accent color representing frame budget health for `ms`.
pub fn frame_budget_color(ms: f32) -> Color32 {
    if ms <= BUDGET_120_FPS_MS {
        C_GREEN_OK
    } else if ms <= BUDGET_60_FPS_MS {
        C_BLUE_BRIGHT
    } else if ms <= BUDGET_30_FPS_MS {
        C_AMBER
    } else {
        C_DANGER_TEXT
    }
}

/// Computes the vertical axis ceiling for the sparkline bar chart so both
/// 8.3 ms and 16.6 ms guide lines are always clearly visible.
pub fn chart_ceiling_ms(max_sample_ms: f32) -> f32 {
    let min_scale = 20.0_f32;
    if max_sample_ms <= min_scale * 0.9 {
        min_scale
    } else {
        // Round up to the nearest 5 ms with a bit of headroom.
        ((max_sample_ms * 1.15) / 5.0).ceil() * 5.0
    }
}

/// Renders the Profiler panel inside `ui`.
pub fn show_profiler_panel(ui: &mut egui::Ui, state: &mut ProfilerPanelState, profiler: &Profiler) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

        show_toolbar(ui, state);
        show_stats_strip(ui, state);
        show_frame_chart(ui, state);
        show_scope_table(ui, state, profiler);
    });
}

fn show_toolbar(ui: &mut egui::Ui, state: &mut ProfilerPanelState) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("PROFILER")
                .strong()
                .size(12.5)
                .color(C_TEXT),
        );

        let (pill_text, fg, bg, border) = if state.paused {
            ("PAUSED", C_AMBER, C_AMBER_BG, C_AMBER_BORDER)
        } else {
            ("LIVE", C_GREEN_OK, C_GREEN_BG, C_GREEN_BORDER)
        };
        egui::Frame::new()
            .fill(bg)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                ui.label(egui::RichText::new(pill_text).size(10.0).strong().color(fg));
            });

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(egui::RichText::new("Clear").size(11.5).color(C_TEXT))
                        .fill(C_CARD_BG)
                        .stroke(Stroke::new(1.0, C_SUB_BORDER)),
                )
                .on_hover_text("Clear buffered frame-time history")
                .clicked()
            {
                state.clear();
            }

            let toggle_label = if state.paused { "Resume" } else { "Pause" };
            let toggle_color = if state.paused { C_GREEN_OK } else { C_AMBER };
            if ui
                .add(
                    egui::Button::new(
                        egui::RichText::new(toggle_label)
                            .size(11.5)
                            .strong()
                            .color(toggle_color),
                    )
                    .fill(C_CARD_BG)
                    .stroke(Stroke::new(1.0, C_SUB_BORDER)),
                )
                .on_hover_text("Freeze or resume incoming frame samples")
                .clicked()
            {
                state.paused = !state.paused;
            }
        });
    });
}

fn show_stats_strip(ui: &mut egui::Ui, state: &ProfilerPanelState) {
    let latest = state.latest_ms();
    let avg = state.avg_ms();
    let max = state.max_ms();
    let fps = state.fps();
    let count = state.frame_times_ms.len();

    egui::Frame::new()
        .fill(C_CARD_BG)
        .stroke(Stroke::new(1.0, C_BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                stat_chip(ui, "FPS", &format!("{fps:.0}"), frame_budget_color(avg));
                stat_chip(
                    ui,
                    "LAST",
                    &format!("{latest:.2} ms"),
                    frame_budget_color(latest),
                );
                stat_chip(ui, "AVG", &format!("{avg:.2} ms"), frame_budget_color(avg));
                stat_chip(ui, "MAX", &format!("{max:.2} ms"), frame_budget_color(max));
                stat_chip(
                    ui,
                    "SAMPLES",
                    &format!("{count}/{}", state.capacity),
                    C_MUTED,
                );
            });
        });
}

fn stat_chip(ui: &mut egui::Ui, label: &str, value: &str, value_color: Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(egui::RichText::new(label).size(10.0).color(C_MUTED));
        ui.label(
            egui::RichText::new(value)
                .size(11.5)
                .monospace()
                .strong()
                .color(value_color),
        );
    });
}

fn show_frame_chart(ui: &mut egui::Ui, state: &ProfilerPanelState) {
    let desired_size = Vec2::new(ui.available_width().max(120.0), 140.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::hover());

    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter_at(rect);

    // Chart background and border
    painter.rect_filled(rect, CornerRadius::same(4), C_BG_INPUT);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, C_BORDER),
        StrokeKind::Inside,
    );

    let pad_top = 10.0;
    let pad_bottom = 10.0;
    let pad_left = 8.0;
    let pad_right = 8.0;
    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.left() + pad_left, rect.top() + pad_top),
        Pos2::new(rect.right() - pad_right, rect.bottom() - pad_bottom),
    );

    let max_sample = state.max_ms();
    let ceiling_ms = chart_ceiling_ms(max_sample);

    let ms_to_y = |ms: f32| -> f32 {
        let norm = (ms / ceiling_ms).clamp(0.0, 1.0);
        plot_rect.bottom() - norm * plot_rect.height()
    };

    // Draw subtle vertical shadow bar gridlines
    let grid_divisions = 4;
    for i in 1..grid_divisions {
        let t = i as f32 / grid_divisions as f32;
        let x = plot_rect.left() + t * plot_rect.width();
        painter.line_segment(
            [
                Pos2::new(x, plot_rect.top()),
                Pos2::new(x, plot_rect.bottom()),
            ],
            Stroke::new(1.0, C_SHADOW),
        );
    }

    // Draw sparkline bars (right-aligned so newest frame is on the right edge)
    let cap = state.capacity.max(1);
    let step = plot_rect.width() / cap as f32;
    let bar_w = (step * 0.78).max(1.0);
    let gap = (step - bar_w) * 0.5;
    let sample_count = state.frame_times_ms.len();
    let start_slot = cap.saturating_sub(sample_count);

    let hover_pos = response.hover_pos();
    let mut hovered_info: Option<(usize, f32, Rect)> = None;

    for (idx, &ms) in state.frame_times_ms.iter().enumerate() {
        let slot = start_slot + idx;
        let x0 = plot_rect.left() + slot as f32 * step + gap;
        let y_top = ms_to_y(ms).min(plot_rect.bottom() - 1.5);
        let bar_rect = Rect::from_min_max(
            Pos2::new(x0, y_top),
            Pos2::new(x0 + bar_w, plot_rect.bottom()),
        );
        let mut color = frame_budget_color(ms);

        let is_hovered = hover_pos
            .map(|p| p.x >= x0 - gap && p.x <= x0 + bar_w + gap && plot_rect.contains(p))
            .unwrap_or(false);
        if is_hovered {
            color = C_TEXT;
            hovered_info = Some((idx, ms, bar_rect));
        }

        painter.rect_filled(bar_rect, CornerRadius::same(1), color);
    }

    // Budget guide lines: 16.6ms (60 FPS) & 8.3ms (120 FPS)
    draw_guide_line(
        &painter,
        plot_rect,
        ms_to_y(BUDGET_60_FPS_MS),
        "16.6 ms (60 FPS)",
        C_AMBER,
    );
    draw_guide_line(
        &painter,
        plot_rect,
        ms_to_y(BUDGET_120_FPS_MS),
        "8.3 ms (120 FPS)",
        C_GREEN_OK,
    );

    // Peak scale readout in top-left corner
    painter.text(
        Pos2::new(plot_rect.left() + 2.0, plot_rect.top() + 1.0),
        Align2::LEFT_TOP,
        format!("{ceiling_ms:.0} ms"),
        FontId::monospace(9.5),
        C_MUTED,
    );

    // Empty hint
    if state.frame_times_ms.is_empty() {
        painter.text(
            plot_rect.center(),
            Align2::CENTER_CENTER,
            "No frame samples recorded yet",
            FontId::proportional(11.5),
            C_MUTED,
        );
    }

    // Hover readout badge
    if let Some((idx, ms, bar_rect)) = hovered_info {
        let fps = if ms > 0.001 { 1000.0 / ms } else { 0.0 };
        let label = format!("Frame #{idx}: {ms:.2} ms ({fps:.0} FPS)");
        let text_pos = Pos2::new(bar_rect.center().x, plot_rect.top() + 14.0);
        let align = if text_pos.x > plot_rect.center().x {
            Align2::RIGHT_TOP
        } else {
            Align2::LEFT_TOP
        };
        painter.text(text_pos, align, label, FontId::monospace(10.0), C_TEXT);
    }
}

fn draw_guide_line(painter: &egui::Painter, plot_rect: Rect, y: f32, label: &str, color: Color32) {
    let line_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 150);
    let label_color = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 220);

    // Dashed horizontal line
    let dash = 5.0;
    let gap = 4.0;
    let mut x = plot_rect.left();
    while x < plot_rect.right() {
        let x_end = (x + dash).min(plot_rect.right());
        painter.line_segment(
            [Pos2::new(x, y), Pos2::new(x_end, y)],
            Stroke::new(1.0, line_color),
        );
        x += dash + gap;
    }

    // Right-aligned guide label with dark backing for readability over bars
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::monospace(9.5), label_color);
    let label_pos = Pos2::new(
        plot_rect.right() - galley.size().x - 2.0,
        (y - galley.size().y - 1.5).max(plot_rect.top()),
    );
    let bg_rect = Rect::from_min_size(
        Pos2::new(label_pos.x - 3.0, label_pos.y - 1.0),
        Vec2::new(galley.size().x + 6.0, galley.size().y + 2.0),
    );
    painter.rect_filled(
        bg_rect,
        CornerRadius::same(2),
        Color32::from_black_alpha(180),
    );
    painter.galley(label_pos, galley, label_color);
}

fn show_scope_table(ui: &mut egui::Ui, state: &mut ProfilerPanelState, profiler: &Profiler) {
    ui.separator();

    // Header + filter input
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("CPU SCOPES")
                .size(11.0)
                .strong()
                .color(C_MUTED),
        );
        ui.label(
            egui::RichText::new(format!("({})", profiler.scopes().len()))
                .size(11.0)
                .monospace()
                .color(C_MUTED),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.filter_query)
                    .hint_text("Filter scopes...")
                    .desired_width(140.0),
            );
        });
    });

    let filter = state.filter_query.trim().to_ascii_lowercase();
    let total_avg_ms: f32 = profiler.scopes().values().map(|s| s.avg_ms).sum();
    let mut rows: Vec<(&str, &cairn_tools::ScopeSample)> = profiler
        .scopes()
        .iter()
        .filter(|(name, _)| filter.is_empty() || name.to_ascii_lowercase().contains(&filter))
        .map(|(k, v)| (k.as_str(), v))
        .collect();

    rows.sort_by(|(name_a, a), (name_b, b)| {
        let ord = match state.sort_by {
            ProfilerSortKey::Name => name_a.cmp(name_b),
            ProfilerSortKey::LastMs => a.last_ms.total_cmp(&b.last_ms),
            ProfilerSortKey::AvgMs => a.avg_ms.total_cmp(&b.avg_ms),
            ProfilerSortKey::MaxMs => a.max_ms.total_cmp(&b.max_ms),
            ProfilerSortKey::Calls => a.calls.cmp(&b.calls),
        };
        if state.sort_desc { ord.reverse() } else { ord }
    });

    // Column header bar
    egui::Frame::new()
        .fill(C_CARD_BG)
        .stroke(Stroke::new(1.0, C_BORDER))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.columns(6, |cols| {
                sort_header(&mut cols[0], state, "Scope", ProfilerSortKey::Name);
                sort_header(&mut cols[1], state, "Last", ProfilerSortKey::LastMs);
                sort_header(&mut cols[2], state, "Avg", ProfilerSortKey::AvgMs);
                sort_header(&mut cols[3], state, "Max", ProfilerSortKey::MaxMs);
                sort_header(&mut cols[4], state, "Calls", ProfilerSortKey::Calls);
                cols[5].label(
                    egui::RichText::new("Share")
                        .size(10.5)
                        .strong()
                        .color(C_MUTED),
                );
            });
        });

    if rows.is_empty() {
        let msg = if profiler.scopes().is_empty() {
            "No profiler scopes recorded."
        } else {
            "No scopes match the current filter."
        };
        ui.add_space(6.0);
        ui.label(egui::RichText::new(msg).size(11.5).italics().color(C_MUTED));
        return;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height(260.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (idx, (name, sample)) in rows.iter().enumerate() {
                let row_bg = if idx % 2 == 0 { C_BG_INPUT } else { C_ROW_ALT };
                let share = if total_avg_ms > 0.0001 {
                    (sample.avg_ms / total_avg_ms).clamp(0.0, 1.0)
                } else {
                    0.0
                };

                let frame_resp = egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(CornerRadius::same(2))
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.columns(6, |cols| {
                            cols[0].label(
                                egui::RichText::new(*name)
                                    .size(11.0)
                                    .monospace()
                                    .color(C_TEXT),
                            );
                            cols[1].label(
                                egui::RichText::new(format!("{:.2} ms", sample.last_ms))
                                    .size(11.0)
                                    .monospace()
                                    .color(frame_budget_color(sample.last_ms)),
                            );
                            cols[2].label(
                                egui::RichText::new(format!("{:.2} ms", sample.avg_ms))
                                    .size(11.0)
                                    .monospace()
                                    .color(frame_budget_color(sample.avg_ms)),
                            );
                            cols[3].label(
                                egui::RichText::new(format!("{:.2} ms", sample.max_ms))
                                    .size(11.0)
                                    .monospace()
                                    .color(frame_budget_color(sample.max_ms)),
                            );
                            cols[4].label(
                                egui::RichText::new(format!("{}", sample.calls))
                                    .size(11.0)
                                    .monospace()
                                    .color(C_MUTED),
                            );
                            draw_share_bar(&mut cols[5], share, sample.avg_ms);
                        });
                    });

                if frame_resp.response.hovered() {
                    ui.painter().rect_stroke(
                        frame_resp.response.rect,
                        CornerRadius::same(2),
                        Stroke::new(1.0, C_ROW_HOVER),
                        StrokeKind::Inside,
                    );
                }
            }
        });
}

fn sort_header(
    ui: &mut egui::Ui,
    state: &mut ProfilerPanelState,
    label: &str,
    key: ProfilerSortKey,
) {
    let active = state.sort_by == key;
    let text = if active {
        let arrow = if state.sort_desc { "▼" } else { "▲" };
        format!("{label} {arrow}")
    } else {
        label.to_owned()
    };
    let color = if active { C_BLUE_BRIGHT } else { C_MUTED };
    if ui
        .add(
            egui::Label::new(egui::RichText::new(text).size(10.5).strong().color(color))
                .sense(Sense::click()),
        )
        .clicked()
    {
        state.toggle_sort(key);
    }
}

fn draw_share_bar(ui: &mut egui::Ui, share: f32, avg_ms: f32) {
    let desired = Vec2::new(ui.available_width().max(36.0), 14.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(2), C_BAR_BG);
    let fill_w = (rect.width() * share.clamp(0.0, 1.0)).max(if share > 0.0 { 2.0 } else { 0.0 });
    let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
    painter.rect_filled(fill_rect, CornerRadius::same(2), frame_budget_color(avg_ms));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        format!("{:.0}%", share * 100.0),
        FontId::monospace(9.5),
        C_TEXT,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_respects_capacity_and_pause() {
        let mut state = ProfilerPanelState::new(3);
        state.push_frame_ms(4.0);
        state.push_frame_ms(8.0);
        state.push_frame_ms(12.0);
        state.push_frame_ms(16.0);
        assert_eq!(state.frame_times_ms.len(), 3);
        assert_eq!(state.frame_times_ms.front().copied(), Some(8.0));
        assert_eq!(state.latest_ms(), 16.0);

        state.paused = true;
        state.push_frame_ms(40.0);
        assert_eq!(state.latest_ms(), 16.0);

        state.paused = false;
        state.push_frame_duration(Duration::from_millis(20));
        assert!((state.latest_ms() - 20.0).abs() < 0.01);
    }

    #[test]
    fn sanitizes_invalid_samples_and_computes_stats() {
        let mut state = ProfilerPanelState::new(4);
        state.push_frame_ms(f32::NAN);
        state.push_frame_ms(-5.0);
        state.push_frame_ms(10.0);
        state.push_frame_ms(20.0);
        assert_eq!(state.max_ms(), 20.0);
        assert!((state.avg_ms() - 7.5).abs() < 0.001);
        assert!((state.fps() - (1000.0 / 7.5)).abs() < 0.1);
    }

    #[test]
    fn chart_ceiling_keeps_guide_lines_visible() {
        assert_eq!(chart_ceiling_ms(5.0), 20.0);
        assert!(chart_ceiling_ms(25.0) >= 25.0);
        assert!(chart_ceiling_ms(16.6) >= 20.0);
    }

    #[test]
    fn budget_color_tiers() {
        assert_eq!(frame_budget_color(6.0), C_GREEN_OK);
        assert_eq!(frame_budget_color(14.0), C_BLUE_BRIGHT);
        assert_eq!(frame_budget_color(24.0), C_AMBER);
        assert_eq!(frame_budget_color(50.0), C_DANGER_TEXT);
    }

    #[test]
    fn show_profiler_panel_renders_empty_and_populated_states() {
        let ctx = egui::Context::default();
        let mut state = ProfilerPanelState::new(60);
        let mut profiler = Profiler::new();

        // Empty state
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_profiler_panel(ui, &mut state, &profiler);
            });
        });
        out.textures_delta.clear();

        // Populated state with spikes and scopes
        for ms in [5.5, 7.2, 8.8, 12.1, 16.9, 24.4, 38.0, 9.5, 6.1] {
            state.push_frame_ms(ms);
        }
        profiler.record("Render.ShadowPass", Duration::from_micros(2400));
        profiler.record("Render.Geometry", Duration::from_micros(5100));
        profiler.record("Physics.Step", Duration::from_micros(1800));
        profiler.record("Scripts.Update", Duration::from_micros(900));

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_profiler_panel(ui, &mut state, &profiler);
            });
        });
        out.textures_delta.clear();

        // Paused + filtered state
        state.paused = true;
        state.filter_query = "Render".to_owned();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show_profiler_panel(ui, &mut state, &profiler);
            });
        });
        out.textures_delta.clear();
    }
}
