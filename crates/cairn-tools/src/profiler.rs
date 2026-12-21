//! Lightweight CPU frame & scope profiler for editor telemetry and performance diagnostics.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct ScopeSample {
    pub last_ms: f32,
    pub max_ms: f32,
    pub avg_ms: f32,
    pub calls: u64,
}

#[derive(Debug, Default)]
pub struct Profiler {
    scopes: BTreeMap<String, ScopeSample>,
}

impl Profiler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, name: &str, duration: Duration) {
        let ms = duration.as_secs_f32() * 1000.0;
        let entry = self.scopes.entry(name.to_string()).or_insert(ScopeSample {
            last_ms: ms,
            max_ms: ms,
            avg_ms: ms,
            calls: 0,
        });
        entry.last_ms = ms;
        entry.max_ms = entry.max_ms.max(ms);
        entry.calls += 1;
        // Exponential moving average for smooth HUD readout
        entry.avg_ms = if entry.calls == 1 {
            ms
        } else {
            entry.avg_ms * 0.85 + ms * 0.15
        };
    }

    pub fn measure<R>(&mut self, name: &str, f: impl FnOnce() -> R) -> R {
        let start = Instant::now();
        let out = f();
        self.record(name, start.elapsed());
        out
    }

    pub fn scopes(&self) -> &BTreeMap<String, ScopeSample> {
        &self.scopes
    }

    pub fn clear(&mut self) {
        self.scopes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiler_tracks_last_avg_and_max() {
        let mut p = Profiler::new();
        p.record("Render", Duration::from_millis(4));
        p.record("Render", Duration::from_millis(8));
        let s = p.scopes().get("Render").unwrap();
        assert_eq!(s.calls, 2);
        assert!((s.last_ms - 8.0).abs() < 0.5);
        assert!((s.max_ms - 8.0).abs() < 0.5);
        assert!(s.avg_ms > 4.0 && s.avg_ms < 8.0);
    }
}
