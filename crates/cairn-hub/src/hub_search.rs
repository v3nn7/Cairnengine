//! Fast fuzzy scoring, ranking, and tag matching for Cairn Hub projects.

const BASE_MATCH: i32 = 32;
const EXACT_CASE_BONUS: i32 = 2;
const FIRST_CHAR_BONUS: i32 = 16;
const BOUNDARY_BONUS: i32 = 18;
const CONSECUTIVE_BONUS: i32 = 24;
const GAP_PENALTY: i32 = 3;
const MAX_LEADING_GAP_PENALTY: i32 = 16;
const MAX_TRAILING_PENALTY: i32 = 24;
const PREFIX_BONUS: i32 = 28;
const EXACT_MATCH_BONUS: i32 = 64;
const EXACT_CASE_MATCH_BONUS: i32 = 12;

#[inline]
fn fold_char(ch: char) -> char {
    if ch.is_ascii() {
        ch.to_ascii_lowercase()
    } else {
        ch.to_lowercase().next().unwrap_or(ch)
    }
}

#[inline]
fn is_word_boundary(prev: char, curr: char) -> bool {
    matches!(prev, ' ' | '_' | '-' | '/' | '\\' | '.')
        || (prev.is_lowercase() && curr.is_uppercase())
        || (!prev.is_ascii_alphanumeric() && curr.is_ascii_alphanumeric())
}

fn has_subsequence(query: &str, candidate: &str) -> bool {
    let mut q_iter = query.chars().map(fold_char);
    let mut current = match q_iter.next() {
        Some(ch) => ch,
        None => return true,
    };

    for ch in candidate.chars().map(fold_char) {
        if ch == current {
            match q_iter.next() {
                Some(next_q) => current = next_q,
                None => return true,
            }
        }
    }

    false
}

/// Computes a fuzzy match score for `query` against `candidate`.
///
/// Returns `Some(0)` when `query` is empty, `None` when `query` is not a
/// case-insensitive subsequence of `candidate`, and `Some(score)` (`score >= 1`)
/// otherwise, where higher scores indicate better matches (exact > prefix >
/// contiguous/word-boundary > scattered subsequence).
#[must_use]
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    if candidate.is_empty() || !has_subsequence(query, candidate) {
        return None;
    }

    let q_orig: Vec<char> = query.chars().collect();
    let q_low: Vec<char> = q_orig.iter().copied().map(fold_char).collect();
    let c_orig: Vec<char> = candidate.chars().collect();
    let c_low: Vec<char> = c_orig.iter().copied().map(fold_char).collect();

    let m = q_low.len();
    let n = c_low.len();

    let mut prev_dp = vec![i32::MIN; n];
    let mut curr_dp = vec![i32::MIN; n];

    for j in 0..n {
        if c_low[j] == q_low[0] {
            let mut s = BASE_MATCH;
            if q_orig[0] == c_orig[j] {
                s += EXACT_CASE_BONUS;
            }
            if j == 0 {
                s += FIRST_CHAR_BONUS;
            } else {
                if is_word_boundary(c_orig[j - 1], c_orig[j]) {
                    s += BOUNDARY_BONUS;
                }
                s -= (j as i32).min(MAX_LEADING_GAP_PENALTY);
            }
            prev_dp[j] = s;
        }
    }

    for i in 1..m {
        curr_dp.fill(i32::MIN);
        let mut best_gap = i32::MIN;

        for j in 1..n {
            if j >= 2 {
                if best_gap != i32::MIN {
                    best_gap = best_gap.saturating_sub(GAP_PENALTY);
                }
                if prev_dp[j - 2] != i32::MIN {
                    best_gap = best_gap.max(prev_dp[j - 2].saturating_sub(GAP_PENALTY));
                }
            }

            if c_low[j] != q_low[i] {
                continue;
            }

            let consec = if prev_dp[j - 1] != i32::MIN {
                prev_dp[j - 1].saturating_add(CONSECUTIVE_BONUS)
            } else {
                i32::MIN
            };
            let best_prev = consec.max(best_gap);
            if best_prev == i32::MIN {
                continue;
            }

            let mut s = best_prev.saturating_add(BASE_MATCH);
            if q_orig[i] == c_orig[j] {
                s = s.saturating_add(EXACT_CASE_BONUS);
            }
            if is_word_boundary(c_orig[j - 1], c_orig[j]) {
                s = s.saturating_add(BOUNDARY_BONUS);
            }
            curr_dp[j] = s;
        }

        std::mem::swap(&mut prev_dp, &mut curr_dp);
    }

    let mut score = prev_dp.into_iter().filter(|&s| s != i32::MIN).max()?;

    if c_low == q_low {
        score = score.saturating_add(EXACT_MATCH_BONUS);
        if c_orig == q_orig {
            score = score.saturating_add(EXACT_CASE_MATCH_BONUS);
        }
    } else if c_low.starts_with(&q_low) {
        score = score.saturating_add(PREFIX_BONUS);
    }

    let trailing = ((n - m) as i32).min(MAX_TRAILING_PENALTY);
    score = score.saturating_sub(trailing);

    Some(score.max(1))
}

/// Returns the indices of `items` matching `query`, sorted by descending fuzzy score.
///
/// Ties are broken deterministically by original index order. When `query` is
/// empty, all indices `0..items.len()` are returned in original order.
#[must_use]
pub fn rank_indices(query: &str, items: &[&str]) -> Vec<usize> {
    if query.is_empty() {
        return (0..items.len()).collect();
    }

    let mut scored: Vec<(i32, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(idx, &item)| fuzzy_score(query, item).map(|score| (score, idx)))
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, idx)| idx).collect()
}

/// Returns `true` if `tags` contains `required` (case-insensitive, trimmed).
///
/// When `required` is empty or whitespace-only, returns `true`.
#[must_use]
pub fn matches_tag(tags: &[String], required: &str) -> bool {
    let req = required.trim();
    if req.is_empty() {
        return true;
    }

    if req.is_ascii() {
        return tags.iter().any(|tag| {
            let trimmed = tag.trim();
            trimmed.is_ascii() && trimmed.eq_ignore_ascii_case(req)
        });
    }

    let req_lower = req.to_lowercase();
    tags.iter()
        .any(|tag| tag.trim().to_lowercase() == req_lower)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_scores_highest() {
        let exact = fuzzy_score("Cairn", "Cairn").expect("exact match should succeed");
        let prefix = fuzzy_score("Cairn", "Cairn Engine").expect("prefix match should succeed");
        let mid = fuzzy_score("Cairn", "My Cairn App").expect("mid match should succeed");
        let subseq = fuzzy_score("Cairn", "C_a_i_r_n").expect("subsequence should succeed");

        assert!(exact > prefix);
        assert!(prefix > mid);
        assert!(mid > subseq);
    }

    #[test]
    fn prefix_ranks_above_substring_and_subsequence() {
        let items = ["x_cairn_y", "C_a_i_r_n", "CairnDemo", "My Cairn Project"];
        let ranked = rank_indices("cairn", &items);

        assert_eq!(ranked[0], 2);
        assert_eq!(ranked.len(), 4);
    }

    #[test]
    fn subsequence_matches_in_order_and_prefers_tighter_boundaries() {
        let ce_boundary = fuzzy_score("ce", "Cairn Engine").expect("boundary subsequence matches");
        let ce_scattered = fuzzy_score("ce", "CrateOne").expect("scattered subsequence matches");
        let ce_prefix = fuzzy_score("ce", "Cereal").expect("prefix matches");

        assert!(ce_prefix > ce_boundary);
        assert!(ce_boundary > ce_scattered);
    }

    #[test]
    fn case_insensitivity_works_for_queries_and_tags() {
        assert!(fuzzy_score("CAIRN", "cairn engine").is_some());
        assert!(fuzzy_score("cAiRn", "CairnEngine").is_some());

        let exact_case = fuzzy_score("Cairn", "Cairn").unwrap();
        let diff_case = fuzzy_score("cairn", "Cairn").unwrap();
        assert!(exact_case > diff_case);

        let tags = vec!["3D".to_string(), "  RPG ".to_string()];
        assert!(matches_tag(&tags, "3d"));
        assert!(matches_tag(&tags, " rpg "));
        assert!(!matches_tag(&tags, "2d"));
    }

    #[test]
    fn empty_query_matches_everything_in_order() {
        assert_eq!(fuzzy_score("", "Cairn Engine"), Some(0));
        assert_eq!(fuzzy_score("", ""), Some(0));

        let items = ["Alpha", "Beta", "Gamma"];
        assert_eq!(rank_indices("", &items), vec![0, 1, 2]);
        assert!(matches_tag(&[], ""));
        assert!(matches_tag(&["3d".to_string()], "   "));
    }

    #[test]
    fn non_match_returns_none_and_is_filtered_out() {
        assert_eq!(fuzzy_score("xyz", "Cairn Engine"), None);
        assert_eq!(fuzzy_score("engine", ""), None);
        assert_eq!(fuzzy_score("ba", "ab"), None);

        let items = ["Alpha", "Beta", "Cairn"];
        assert_eq!(rank_indices("zzz", &items), Vec::<usize>::new());
        assert!(!matches_tag(&[], "3d"));
    }
}
