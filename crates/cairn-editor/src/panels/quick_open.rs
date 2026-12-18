//! Unity/Unreal/Godot-style Quick Open command palette (`Ctrl+P`).
//!
//! Renders a centered floating modal overlay with fuzzy search across scenes,
//! entities, assets, and editor commands, using Cairn's dark graphite slate palette.

use egui::{
    Align, Align2, Area, Color32, Context, CornerRadius, Frame, Id, Key, KeyboardShortcut, Layout,
    Margin, Modifiers, Order, RichText, ScrollArea, Sense, Shadow, Stroke, TextEdit, Vec2,
};

// Cairn Graphite Dark Theme palette (matches cairn-editor/src/main.rs).
const BG_PANEL: Color32 = Color32::from_rgb(28, 32, 41); // #1C2029
const BG_INPUT: Color32 = Color32::from_rgb(19, 22, 29); // #13161D
const BG_BADGE: Color32 = Color32::from_rgb(39, 45, 57); // #272D39
const BG_HOVER: Color32 = Color32::from_rgb(51, 59, 74); // #333B4A
const BORDER: Color32 = Color32::from_rgb(41, 47, 59); // #292F3B
const ACCENT: Color32 = Color32::from_rgb(36, 98, 168); // #2462A8
const ACCENT_BRIGHT: Color32 = Color32::from_rgb(76, 158, 245); // #4C9EF5
const TEXT: Color32 = Color32::from_rgb(226, 232, 240); // #E2E8F0
const MUTED: Color32 = Color32::from_rgb(138, 148, 166); // #8A94A6
const BACKDROP: Color32 = Color32::from_rgba_premultiplied(6, 7, 10, 150);

const PALETTE_MAX_WIDTH: f32 = 560.0;
const PALETTE_TOP_OFFSET: f32 = 72.0;
const RESULTS_MAX_HEIGHT: f32 = 340.0;
const ROW_HEIGHT: f32 = 34.0;

/// Global shortcut to toggle the Quick Open palette (`Ctrl+P` / `Cmd+P`).
pub const QUICK_OPEN_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::P);

/// An entry displayed in the Quick Open command palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickOpenItem {
    /// Unique identifier returned by [`show_quick_open`] when chosen.
    pub id: String,
    /// Primary display label (e.g. file name, entity name, or command title).
    pub label: String,
    /// Short category badge shown next to the label (e.g. `"Scene"`, `"Entity"`, `"Command"`).
    pub category: String,
    /// Optional secondary hint shown on the right (e.g. relative path or shortcut).
    pub detail: String,
}

impl QuickOpenItem {
    /// Create a new Quick Open entry.
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        category: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            category: category.into(),
            detail: detail.into(),
        }
    }
}

/// Persistent UI state for the Quick Open command palette.
#[derive(Debug, Clone, Default)]
pub struct QuickOpenState {
    /// Whether the palette is currently visible.
    pub open: bool,
    /// Current search query entered by the user.
    pub query: String,
    /// Highlighted row index within the filtered results.
    pub selected_index: usize,
    /// Internal flag to focus the search box on the next frame it is drawn.
    request_focus: bool,
}

impl QuickOpenState {
    /// Create a closed Quick Open state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Open the palette, clearing the previous query and requesting input focus.
    pub fn open_palette(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected_index = 0;
        self.request_focus = true;
    }

    /// Close the palette and reset transient query/selection state.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected_index = 0;
        self.request_focus = false;
    }

    /// Toggle the palette open or closed.
    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open_palette();
        }
    }

    /// Filter and rank `items` against `self.query` using fuzzy matching.
    pub fn filter<'a>(&self, items: &'a [QuickOpenItem]) -> Vec<(&'a QuickOpenItem, i32)> {
        filter_items(&self.query, items)
    }
}

/// Compute a fuzzy match score for `query` as a subsequence of `candidate`.
///
/// Returns `Some(score)` if every non-whitespace character of `query` appears in
/// `candidate` in order (case-insensitive), or `None` if it does not match.
/// Higher scores indicate stronger matches (prefix, consecutive runs, word boundaries).
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(0);
    }

    let q_chars: Vec<char> = trimmed.chars().collect();
    let c_chars: Vec<char> = candidate.chars().collect();

    let mut score: i32 = 0;
    let mut q_idx: usize = 0;
    let mut last_match_idx: Option<usize> = None;

    for (c_idx, &c) in c_chars.iter().enumerate() {
        if q_idx >= q_chars.len() {
            break;
        }
        let q = q_chars[q_idx];
        if c.eq_ignore_ascii_case(&q)
            || (!c.is_ascii() && !q.is_ascii() && c.to_lowercase().eq(q.to_lowercase()))
        {
            score += 10;

            if c == q {
                score += 2;
            }

            if c_idx == 0 && q_idx == 0 {
                score += 20;
            }

            if is_word_boundary(&c_chars, c_idx) {
                score += 16;
            }

            if let Some(prev) = last_match_idx {
                let gap = c_idx - prev - 1;
                if gap == 0 {
                    score += 18;
                } else {
                    score -= (gap as i32).min(12);
                }
            }

            last_match_idx = Some(c_idx);
            q_idx += 1;
        }
    }

    if q_idx == q_chars.len() {
        let excess = c_chars.len().saturating_sub(q_chars.len()) as i32;
        score -= excess.min(40);
        Some(score)
    } else {
        None
    }
}

fn is_word_boundary(chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = chars[idx - 1];
    let curr = chars[idx];
    matches!(prev, '/' | '\\' | '_' | '-' | ' ' | '.' | ':')
        || (prev.is_lowercase() && curr.is_uppercase())
}

/// Score a single [`QuickOpenItem`] against `query`.
pub fn score_item(query: &str, item: &QuickOpenItem) -> Option<i32> {
    if query.trim().is_empty() {
        return Some(0);
    }

    let label_score = fuzzy_score(query, &item.label);
    let detail_score = fuzzy_score(query, &item.detail).map(|s| s - 15);
    let category_score = fuzzy_score(query, &item.category).map(|s| s - 10);

    let best_direct = [label_score, detail_score, category_score]
        .into_iter()
        .flatten()
        .max();

    if best_direct.is_some() {
        return best_direct;
    }

    // Fallback: allow cross-field queries such as "scene main" or "cmd play".
    let combined = format!("{} {} {}", item.category, item.label, item.detail);
    fuzzy_score(query, &combined).map(|s| s - 25)
}

/// Filter and sort `items` by descending fuzzy score, then label, then id.
pub fn filter_items<'a>(query: &str, items: &'a [QuickOpenItem]) -> Vec<(&'a QuickOpenItem, i32)> {
    let is_empty = query.trim().is_empty();
    let mut results: Vec<(&'a QuickOpenItem, i32)> = items
        .iter()
        .filter_map(|item| score_item(query, item).map(|s| (item, s)))
        .collect();

    if !is_empty {
        results.sort_by(|(a, sa), (b, sb)| {
            sb.cmp(sa)
                .then_with(|| {
                    a.label
                        .to_ascii_lowercase()
                        .cmp(&b.label.to_ascii_lowercase())
                })
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    results
}

/// Render the Quick Open command palette and handle `Ctrl+P`, navigation, and selection.
///
/// Returns `Some(item.id)` on the frame the user confirms an item (via `Enter` or click),
/// and closes the palette automatically.
pub fn show_quick_open(
    ctx: &Context,
    state: &mut QuickOpenState,
    items: &[QuickOpenItem],
) -> Option<String> {
    if ctx.input_mut(|i| i.consume_shortcut(&QUICK_OPEN_SHORTCUT)) {
        state.toggle();
    }

    if !state.open {
        return None;
    }

    let mut close_requested = false;
    let mut chosen_id: Option<String> = None;
    let mut nav_changed = false;

    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        close_requested = true;
    }

    let filtered = state.filter(items);
    if filtered.is_empty() {
        state.selected_index = 0;
    } else {
        if state.selected_index >= filtered.len() {
            state.selected_index = filtered.len() - 1;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
            state.selected_index = (state.selected_index + 1) % filtered.len();
            nav_changed = true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
            state.selected_index = if state.selected_index == 0 {
                filtered.len() - 1
            } else {
                state.selected_index - 1
            };
            nav_changed = true;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            chosen_id = Some(filtered[state.selected_index].0.id.clone());
        }
    }

    let screen_rect = ctx.content_rect();
    let palette_width = (screen_rect.width() - 32.0).clamp(280.0, PALETTE_MAX_WIDTH);

    // Subtle dim backdrop; clicking outside closes the palette.
    Area::new(Id::unique("cairn_quick_open_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen_rect.min)
        .movable(false)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen_rect.size(), Sense::click());
            ui.painter().rect_filled(rect, CornerRadius::ZERO, BACKDROP);
            if response.clicked() {
                close_requested = true;
            }
        });

    Area::new(Id::unique("cairn_quick_open_palette"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, PALETTE_TOP_OFFSET))
        .movable(false)
        .constrain(true)
        .show(ctx, |ui| {
            let frame = Frame::new()
                .fill(BG_PANEL)
                .stroke(Stroke::new(1.0, BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(10))
                .shadow(Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
                });

            frame.show(ui, |ui| {
                ui.set_width(palette_width);

                // Search input bar
                let query_frame = Frame::new()
                    .fill(BG_INPUT)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(8, 6));

                query_frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(">").color(ACCENT_BRIGHT).strong().monospace());

                        let edit_id = Id::unique("cairn_quick_open_query_input");
                        let response = ui.add(
                            TextEdit::singleline(&mut state.query)
                                .id(edit_id)
                                .frame(egui::Frame::NONE)
                                .desired_width(f32::INFINITY)
                                .text_color(TEXT)
                                .hint_text(
                                    RichText::new(
                                        "Quick Open: scenes, entities, assets, commands...",
                                    )
                                    .color(MUTED),
                                ),
                        );

                        if state.request_focus {
                            response.request_focus();
                            state.request_focus = false;
                        }

                        if response.changed() {
                            state.selected_index = 0;
                        }
                    });
                });

                ui.add_space(6.0);

                // Status & keybind hint row
                ui.horizontal(|ui| {
                    let count_text = match filtered.len() {
                        1 => "1 result".to_string(),
                        n => format!("{n} results"),
                    };
                    ui.label(RichText::new(count_text).small().color(MUTED));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("↑↓ Navigate  ·  Enter Open  ·  Esc Close")
                                .small()
                                .color(MUTED),
                        );
                    });
                });

                ui.add_space(4.0);
                let sep_rect = ui
                    .allocate_exact_size(Vec2::new(palette_width, 1.0), Sense::hover())
                    .0;
                ui.painter()
                    .rect_filled(sep_rect, CornerRadius::ZERO, BORDER);
                ui.add_space(4.0);

                // Filtered results list
                ScrollArea::vertical()
                    .max_height(RESULTS_MAX_HEIGHT)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(palette_width);

                        if filtered.is_empty() {
                            ui.add_space(16.0);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("No matching items").color(MUTED));
                            });
                            ui.add_space(16.0);
                            return;
                        }

                        for (idx, (item, _score)) in filtered.iter().enumerate() {
                            let is_selected = idx == state.selected_index;
                            let (row_rect, response) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), ROW_HEIGHT),
                                Sense::click(),
                            );

                            let bg = if is_selected {
                                ACCENT
                            } else if response.hovered() {
                                BG_HOVER
                            } else {
                                Color32::TRANSPARENT
                            };

                            if bg != Color32::TRANSPARENT {
                                ui.painter()
                                    .rect_filled(row_rect, CornerRadius::same(4), bg);
                            }

                            if is_selected {
                                let bar = egui::Rect::from_min_size(
                                    row_rect.min,
                                    Vec2::new(3.0, row_rect.height()),
                                );
                                ui.painter()
                                    .rect_filled(bar, CornerRadius::same(2), ACCENT_BRIGHT);
                            }

                            let inner_rect = row_rect.shrink2(Vec2::new(10.0, 4.0));
                            ui.scope_builder(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
                                ui.horizontal_centered(|ui| {
                                    if !item.category.is_empty() {
                                        let badge_bg = if is_selected {
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 36)
                                        } else {
                                            BG_BADGE
                                        };
                                        let badge_text = if is_selected { TEXT } else { MUTED };
                                        Frame::new()
                                            .fill(badge_bg)
                                            .corner_radius(CornerRadius::same(3))
                                            .inner_margin(Margin::symmetric(5, 2))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(&item.category)
                                                        .small()
                                                        .color(badge_text),
                                                );
                                            });
                                        ui.add_space(4.0);
                                    }

                                    ui.label(RichText::new(&item.label).color(TEXT).strong());

                                    if !item.detail.is_empty() {
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let detail_color = if is_selected {
                                                    Color32::from_rgb(209, 224, 245)
                                                } else {
                                                    MUTED
                                                };
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&item.detail)
                                                            .small()
                                                            .color(detail_color),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                    }
                                });
                            });

                            if is_selected && nav_changed {
                                response.scroll_to_me(Some(Align::Center));
                            }

                            if response.hovered() && !is_selected && !nav_changed {
                                state.selected_index = idx;
                            }

                            if response.clicked() {
                                chosen_id = Some(item.id.clone());
                            }
                        }
                    });
            });
        });

    if chosen_id.is_some() || close_requested {
        state.close();
    }

    chosen_id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items() -> Vec<QuickOpenItem> {
        vec![
            QuickOpenItem::new(
                "scene:main",
                "Main.scene",
                "Scene",
                "assets/scenes/Main.scene",
            ),
            QuickOpenItem::new(
                "scene:menu",
                "MainMenu.scene",
                "Scene",
                "assets/scenes/MainMenu.scene",
            ),
            QuickOpenItem::new("entity:sun", "Directional Light", "Entity", "Root/Lighting"),
            QuickOpenItem::new("entity:cam", "Main Camera", "Entity", "Root"),
            QuickOpenItem::new("cmd:play", "Play Scene", "Command", "Ctrl+Enter"),
            QuickOpenItem::new(
                "asset:brick",
                "brick_albedo.png",
                "Asset",
                "assets/textures/",
            ),
        ]
    }

    #[test]
    fn empty_query_matches_all_in_original_order() {
        let items = sample_items();
        let filtered = filter_items("", &items);
        assert_eq!(filtered.len(), items.len());
        assert_eq!(filtered[0].0.id, "scene:main");
        assert_eq!(filtered[5].0.id, "asset:brick");
    }

    #[test]
    fn fuzzy_score_rejects_non_subsequence() {
        assert_eq!(fuzzy_score("xyz", "Main Camera"), None);
        assert_eq!(fuzzy_score("z", "Play Scene"), None);
        assert_eq!(fuzzy_score("ba", "ab"), None);
    }

    #[test]
    fn fuzzy_score_prefers_prefix_and_consecutive_matches() {
        let prefix = fuzzy_score("main", "Main.scene").unwrap();
        let mid = fuzzy_score("main", "open_my_main_asset.scene").unwrap();
        assert!(
            prefix > mid,
            "expected prefix score {prefix} > mid score {mid}"
        );

        let consecutive = fuzzy_score("cam", "Camera").unwrap();
        let scattered = fuzzy_score("cam", "Create A Mesh").unwrap();
        assert!(
            consecutive > scattered,
            "expected consecutive score {consecutive} > scattered score {scattered}"
        );
    }

    #[test]
    fn fuzzy_score_is_case_insensitive_with_boundary_bonus() {
        let s1 = fuzzy_score("dl", "Directional Light").unwrap();
        let s2 = fuzzy_score("dl", "middle").unwrap();
        assert!(
            s1 > s2,
            "expected word boundary match {s1} > middle match {s2}"
        );
    }

    #[test]
    fn filter_items_ranks_label_match_above_detail_match() {
        let items = sample_items();
        let filtered = filter_items("main", &items);
        assert!(!filtered.is_empty());
        assert_eq!(filtered[0].0.id, "scene:main");
        // Verify detail-only matches do not beat label matches
        let labels: Vec<&str> = filtered.iter().map(|(i, _)| i.id.as_str()).collect();
        assert!(labels.contains(&"scene:menu"));
        assert!(labels.contains(&"entity:cam"));
    }

    #[test]
    fn filter_items_supports_cross_field_query() {
        let items = sample_items();
        let filtered = filter_items("cmd play", &items);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].0.id, "cmd:play");
    }

    #[test]
    fn state_toggle_and_close_reset_query_and_selection() {
        let mut state = QuickOpenState::new();
        assert!(!state.open);

        state.toggle();
        assert!(state.open);
        state.query = "cam".to_string();
        state.selected_index = 3;

        state.toggle();
        assert!(!state.open);
        assert!(state.query.is_empty());
        assert_eq!(state.selected_index, 0);
    }
}
