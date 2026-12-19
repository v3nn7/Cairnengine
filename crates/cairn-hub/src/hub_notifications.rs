//! Lightweight toast notification queue for Cairn Hub.
//!
//! Manages a bounded FIFO list of transient status notifications with
//! per-frame lifetime ticking and smooth fade-out alpha calculation.

/// Maximum number of simultaneous toast notifications retained in [`ToastQueue`].
pub const MAX_TOASTS: usize = 5;

/// Default fade-out duration in seconds at the end of a toast's lifetime.
pub const FADE_OUT_SECS: f32 = 0.5;

/// Severity level for a Hub toast notification.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToastLevel {
    /// Informational message.
    #[default]
    Info,
    /// Success / completion confirmation.
    Ok,
    /// Non-fatal warning.
    Warn,
    /// Error / failure notification.
    Error,
}

impl ToastLevel {
    /// Returns a short uppercase tag suitable for compact UI badges or logs.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Ok => "OK",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// A single transient notification displayed by Cairn Hub.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    /// Visual severity category.
    pub level: ToastLevel,
    /// Human-readable notification text.
    pub message: String,
    /// Time remaining before expiration, in seconds.
    pub remaining_secs: f32,
    /// Initial lifetime configured when the toast was created, in seconds.
    pub total_secs: f32,
}

impl Toast {
    /// Computes the current opacity in `[0.0, 1.0]` for this toast.
    #[must_use]
    pub fn alpha(&self) -> f32 {
        ToastQueue::alpha(self)
    }
}

/// Bounded queue of active [`Toast`] notifications.
#[derive(Debug, Default, Clone)]
pub struct ToastQueue {
    /// Active notifications ordered from oldest (`index 0`) to newest.
    pub items: Vec<Toast>,
}

impl ToastQueue {
    /// Maximum capacity enforced by [`Self::push`].
    pub const MAX_CAPACITY: usize = MAX_TOASTS;

    /// Creates an empty [`ToastQueue`].
    #[must_use]
    pub fn new() -> Self {
        Self { items: Vec::new() }
    }

    /// Appends a new toast notification, evicting the oldest if at capacity.
    ///
    /// Non-finite or negative durations are clamped to `0.0`.
    pub fn push(&mut self, level: ToastLevel, message: impl Into<String>, duration_secs: f32) {
        while self.items.len() >= Self::MAX_CAPACITY {
            self.items.remove(0);
        }

        let total = if duration_secs.is_finite() {
            duration_secs.max(0.0)
        } else {
            0.0
        };

        self.items.push(Toast {
            level,
            message: message.into(),
            remaining_secs: total,
            total_secs: total,
        });
    }

    /// Advances all active toasts by `dt` seconds and removes expired ones.
    ///
    /// Negative or non-finite `dt` values are ignored for time subtraction,
    /// though any already-expired toasts are still pruned.
    pub fn tick(&mut self, dt: f32) {
        let delta = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        if delta > 0.0 {
            for toast in &mut self.items {
                toast.remaining_secs -= delta;
            }
        }
        self.items.retain(|toast| toast.remaining_secs > 0.0);
    }

    /// Returns the most recently pushed active toast, if any.
    #[must_use]
    pub fn latest(&self) -> Option<&Toast> {
        self.items.last()
    }

    /// Returns the number of currently active toasts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` when there are no active toasts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Clears all active toasts immediately.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Computes normalized opacity `[0.0, 1.0]` for `toast`.
    ///
    /// Returns `1.0` until entering the trailing fade-out window (`min(total_secs, FADE_OUT_SECS)`),
    /// then linearly fades to `0.0` as `remaining_secs` approaches `0.0`.
    #[must_use]
    pub fn alpha(toast: &Toast) -> f32 {
        if !toast.remaining_secs.is_finite()
            || !toast.total_secs.is_finite()
            || toast.total_secs <= 0.0
            || toast.remaining_secs <= 0.0
        {
            return 0.0;
        }

        let fade_secs = toast.total_secs.min(FADE_OUT_SECS);
        if toast.remaining_secs >= fade_secs {
            1.0
        } else {
            (toast.remaining_secs / fade_secs).clamp(0.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-5,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn push_and_latest_track_most_recent_toast() {
        let mut queue = ToastQueue::new();
        assert!(queue.is_empty());
        assert!(queue.latest().is_none());

        queue.push(ToastLevel::Info, "Scanning projects", 3.0);
        queue.push(ToastLevel::Ok, "Project created", 4.0);

        assert_eq!(queue.len(), 2);
        let latest = queue.latest().expect("latest toast should exist");
        assert_eq!(latest.level, ToastLevel::Ok);
        assert_eq!(latest.message, "Project created");
        assert_approx(latest.remaining_secs, 4.0);
        assert_approx(latest.total_secs, 4.0);
    }

    #[test]
    fn capacity_caps_at_five_evicting_oldest() {
        let mut queue = ToastQueue::new();
        for i in 1..=7 {
            queue.push(ToastLevel::Info, format!("Toast {i}"), 5.0);
        }

        assert_eq!(queue.len(), 5);
        let messages: Vec<&str> = queue.items.iter().map(|t| t.message.as_str()).collect();
        assert_eq!(
            messages,
            vec!["Toast 3", "Toast 4", "Toast 5", "Toast 6", "Toast 7"]
        );
        assert_eq!(queue.latest().unwrap().message, "Toast 7");
    }

    #[test]
    fn tick_decrements_and_expires_elapsed_toasts() {
        let mut queue = ToastQueue::new();
        queue.push(ToastLevel::Warn, "Short", 1.0);
        queue.push(ToastLevel::Error, "Long", 3.0);

        queue.tick(0.4);
        assert_eq!(queue.len(), 2);
        assert_approx(queue.items[0].remaining_secs, 0.6);
        assert_approx(queue.items[1].remaining_secs, 2.6);

        // Exactly reaches 0.0 for "Short", which should be evicted.
        queue.tick(0.6);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue.items[0].message, "Long");
        assert_approx(queue.items[0].remaining_secs, 2.0);

        // Remaining toast expires after passing total duration.
        queue.tick(2.5);
        assert!(queue.is_empty());
        assert!(queue.latest().is_none());
    }

    #[test]
    fn tick_ignores_negative_and_non_finite_dt() {
        let mut queue = ToastQueue::new();
        queue.push(ToastLevel::Info, "Stable", 2.0);

        queue.tick(-1.0);
        queue.tick(f32::NAN);
        queue.tick(f32::INFINITY);

        assert_eq!(queue.len(), 1);
        assert_approx(queue.items[0].remaining_secs, 2.0);
    }

    #[test]
    fn alpha_holds_one_then_fades_smoothly_at_end() {
        let mut toast = Toast {
            level: ToastLevel::Ok,
            message: "Saved".to_string(),
            remaining_secs: 3.0,
            total_secs: 3.0,
        };
        assert_approx(ToastQueue::alpha(&toast), 1.0);

        toast.remaining_secs = 0.5;
        assert_approx(ToastQueue::alpha(&toast), 1.0);

        toast.remaining_secs = 0.25;
        assert_approx(ToastQueue::alpha(&toast), 0.5);

        toast.remaining_secs = 0.0;
        assert_approx(ToastQueue::alpha(&toast), 0.0);

        toast.remaining_secs = -0.2;
        assert_approx(ToastQueue::alpha(&toast), 0.0);
    }

    #[test]
    fn alpha_handles_short_and_zero_durations() {
        let short = Toast {
            level: ToastLevel::Info,
            message: "Brief".to_string(),
            remaining_secs: 0.1,
            total_secs: 0.2,
        };
        assert_approx(ToastQueue::alpha(&short), 0.5);

        let zero = Toast {
            level: ToastLevel::Warn,
            message: "Zero".to_string(),
            remaining_secs: 0.0,
            total_secs: 0.0,
        };
        assert_approx(ToastQueue::alpha(&zero), 0.0);
    }

    #[test]
    fn toast_level_labels_and_clear() {
        assert_eq!(ToastLevel::Info.label(), "INFO");
        assert_eq!(ToastLevel::Ok.label(), "OK");
        assert_eq!(ToastLevel::Warn.label(), "WARN");
        assert_eq!(ToastLevel::Error.label(), "ERROR");

        let mut queue = ToastQueue::new();
        queue.push(ToastLevel::Error, "Failed", 5.0);
        queue.clear();
        assert!(queue.is_empty());
    }
}
