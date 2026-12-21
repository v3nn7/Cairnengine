//! Responsive layout geometry and text-fitting helpers for the `rimgui 0.2.0` Cairn Hub window.
//!
//! Computes sidebar, status bar, content viewport, and card-grid metrics from
//! logical display dimensions, and provides middle-truncation for long paths.

const MIN_SIDEBAR_W: f32 = 160.0;
const MAX_SIDEBAR_W: f32 = 240.0;
const SIDEBAR_RATIO: f32 = 0.18;
const MAX_SIDEBAR_SHARE: f32 = 0.40;

const COMPACT_STATUS_H: f32 = 24.0;
const STANDARD_STATUS_H: f32 = 28.0;
const MAX_STATUS_SHARE: f32 = 0.25;

const MIN_TEMPLATE_CARD_W: f32 = 280.0;
const MAX_TEMPLATE_COLS: usize = 4;

const ELLIPSIS: &str = "...";

/// Computed responsive layout dimensions for the Cairn Hub window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HubLayoutMetrics {
    /// Width of the left navigation sidebar in logical pixels.
    pub sidebar_w: f32,
    /// Height of the bottom status bar in logical pixels.
    pub status_h: f32,
    /// Horizontal origin (`x`) of the main content region in logical pixels.
    pub content_x: f32,
    /// Available width of the main content region in logical pixels.
    pub content_w: f32,
    /// Available height of the main content region in logical pixels.
    pub content_h: f32,
    /// Number of columns to lay out in the template card grid (always at least `1`).
    pub template_cols: usize,
    /// Padding around and between cards in logical pixels.
    pub card_pad: f32,
}

/// Computes responsive layout metrics for a Hub viewport of `display_w` by `display_h`.
///
/// Non-finite or negative dimensions are treated as `0.0`.
pub fn compute_hub_layout(display_w: f32, display_h: f32) -> HubLayoutMetrics {
    let safe_w = if display_w.is_finite() {
        display_w.max(0.0)
    } else {
        0.0
    };
    let safe_h = if display_h.is_finite() {
        display_h.max(0.0)
    } else {
        0.0
    };

    let sidebar_w = (safe_w * SIDEBAR_RATIO)
        .clamp(MIN_SIDEBAR_W, MAX_SIDEBAR_W)
        .min(safe_w * MAX_SIDEBAR_SHARE);

    let target_status_h = if safe_h >= 600.0 {
        STANDARD_STATUS_H
    } else {
        COMPACT_STATUS_H
    };
    let status_h = target_status_h.min(safe_h * MAX_STATUS_SHARE);

    let content_x = sidebar_w;
    let content_w = (safe_w - content_x).max(0.0);
    let content_h = (safe_h - status_h).max(0.0);

    let card_pad = if content_w < 520.0 {
        10.0
    } else if content_w < 960.0 {
        14.0
    } else {
        18.0
    };

    let raw_cols = ((content_w + card_pad) / (MIN_TEMPLATE_CARD_W + card_pad)).floor() as usize;
    let template_cols = raw_cols.clamp(1, MAX_TEMPLATE_COLS);

    HubLayoutMetrics {
        sidebar_w,
        status_h,
        content_x,
        content_w,
        content_h,
        template_cols,
        card_pad,
    }
}

/// Shortens `text` to at most `max_chars` Unicode scalar values by replacing the
/// middle with `"..."` when `text` exceeds the budget.
///
/// Useful for displaying long Windows paths while keeping both the drive/root
/// prefix and the trailing directory or filename readable.
pub fn truncate_middle(text: &str, max_chars: usize) -> String {
    let total_chars = text.chars().count();
    if total_chars <= max_chars {
        return text.to_string();
    }
    if max_chars == 0 {
        return String::new();
    }
    if max_chars <= ELLIPSIS.len() {
        return text.chars().take(max_chars).collect();
    }

    let keep = max_chars - ELLIPSIS.len();
    let head_len = keep.div_ceil(2);
    let tail_len = keep - head_len;

    let head_end_byte = text
        .char_indices()
        .nth(head_len)
        .map_or(text.len(), |(idx, _)| idx);
    let tail_start_byte = if tail_len == 0 {
        text.len()
    } else {
        text.char_indices()
            .nth(total_chars - tail_len)
            .map_or(0, |(idx, _)| idx)
    };

    let mut out =
        String::with_capacity(head_end_byte + ELLIPSIS.len() + (text.len() - tail_start_byte));
    out.push_str(&text[..head_end_byte]);
    out.push_str(ELLIPSIS);
    out.push_str(&text[tail_start_byte..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_desktop_layout_partitions_viewport_cleanly() {
        let m = compute_hub_layout(1280.0, 720.0);
        assert_eq!(m.content_x, m.sidebar_w);
        assert!((m.sidebar_w + m.content_w - 1280.0).abs() < 1e-4);
        assert!((m.status_h + m.content_h - 720.0).abs() < 1e-4);
        assert!(m.sidebar_w >= 160.0 && m.sidebar_w <= 240.0);
        assert_eq!(m.status_h, STANDARD_STATUS_H);
        assert_eq!(m.template_cols, 3);
        assert_eq!(m.card_pad, 18.0);
    }

    #[test]
    fn responsive_columns_scale_from_narrow_to_ultrawide() {
        let narrow = compute_hub_layout(600.0, 500.0);
        let medium = compute_hub_layout(900.0, 700.0);
        let wide = compute_hub_layout(1440.0, 900.0);
        let ultrawide = compute_hub_layout(2560.0, 1440.0);

        assert_eq!(narrow.template_cols, 1);
        assert_eq!(narrow.card_pad, 10.0);
        assert_eq!(narrow.status_h, COMPACT_STATUS_H);

        assert_eq!(medium.template_cols, 2);
        assert_eq!(medium.card_pad, 14.0);

        assert_eq!(wide.template_cols, 4);
        assert_eq!(wide.card_pad, 18.0);

        assert_eq!(ultrawide.template_cols, MAX_TEMPLATE_COLS);
        assert_eq!(ultrawide.sidebar_w, MAX_SIDEBAR_W);
    }

    #[test]
    fn zero_negative_and_non_finite_dimensions_are_safe() {
        for (w, h) in [
            (0.0, 0.0),
            (-320.0, -240.0),
            (f32::NAN, f32::INFINITY),
            (f32::NEG_INFINITY, 100.0),
        ] {
            let m = compute_hub_layout(w, h);
            assert!(m.sidebar_w >= 0.0 && m.sidebar_w.is_finite());
            assert!(m.status_h >= 0.0 && m.status_h.is_finite());
            assert!(m.content_x >= 0.0 && m.content_x.is_finite());
            assert!(m.content_w >= 0.0 && m.content_w.is_finite());
            assert!(m.content_h >= 0.0 && m.content_h.is_finite());
            assert!(m.template_cols >= 1);
            assert!(m.card_pad > 0.0);
        }
    }

    #[test]
    fn tiny_viewport_preserves_positive_content_region() {
        let m = compute_hub_layout(200.0, 60.0);
        assert!((m.sidebar_w + m.content_w - 200.0).abs() < 1e-4);
        assert!((m.status_h + m.content_h - 60.0).abs() < 1e-4);
        assert!(m.content_w > 0.0);
        assert!(m.content_h > 0.0);
        assert_eq!(m.template_cols, 1);
    }

    #[test]
    fn truncate_middle_leaves_short_strings_unchanged() {
        let path = r"C:\Games\Cairn";
        assert_eq!(truncate_middle(path, 64), path);
        assert_eq!(truncate_middle(path, path.chars().count()), path);
        assert_eq!(truncate_middle("", 10), "");
        assert_eq!(truncate_middle("", 0), "");
    }

    #[test]
    fn truncate_middle_preserves_windows_drive_and_leaf_name() {
        let path =
            r"C:\Users\Developer\Documents\UnrealAndCairnProjects\MyAwesomeGame\cairn.project.json";
        let truncated = truncate_middle(path, 40);
        assert_eq!(truncated.chars().count(), 40);
        assert!(truncated.starts_with(r"C:\Users\"));
        assert!(truncated.contains("..."));
        assert!(truncated.ends_with("cairn.project.json"));
    }

    #[test]
    fn truncate_middle_handles_small_budgets_and_multibyte_utf8() {
        assert_eq!(truncate_middle("abcdef", 0), "");
        assert_eq!(truncate_middle("abcdef", 2), "ab");
        assert_eq!(truncate_middle("abcdef", 3), "abc");
        assert_eq!(truncate_middle("abcdef", 4), "a...");
        assert_eq!(truncate_middle("abcdef", 5), "a...f");

        let unicode_path = r"C:\Users\Łukasz\Źdźbło\Ścieżka\ProjektGłówny";
        let truncated = truncate_middle(unicode_path, 22);
        assert_eq!(truncated.chars().count(), 22);
        assert!(truncated.starts_with(r"C:\Users\"));
        assert!(truncated.contains("..."));
        assert!(truncated.ends_with("Główny"));
    }
}
