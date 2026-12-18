use std::time::Instant;

/// Tracks frame delta time, total elapsed time, and smoothed FPS.
#[derive(Debug, Clone)]
pub struct Time {
    start: Instant,
    last_frame: Instant,
    delta_seconds: f32,
    elapsed_seconds: f64,
    frame_count: u64,
    fps_accumulator: f32,
    fps_frames: u32,
    fps: f32,
}

impl Default for Time {
    fn default() -> Self {
        Self::new()
    }
}

impl Time {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            start: now,
            last_frame: now,
            delta_seconds: 1.0 / 60.0,
            elapsed_seconds: 0.0,
            frame_count: 0,
            fps_accumulator: 0.0,
            fps_frames: 0,
            fps: 0.0,
        }
    }

    /// Advances the clock by one frame and returns the clamped delta time in seconds.
    pub fn tick(&mut self) -> f32 {
        let now = Instant::now();
        let raw_dt = now.duration_since(self.last_frame).as_secs_f32();
        self.last_frame = now;

        // Clamp delta time to avoid huge jumps after window resize or debugger pause.
        self.delta_seconds = raw_dt.clamp(0.0001, 0.1);
        self.elapsed_seconds = now.duration_since(self.start).as_secs_f64();
        self.frame_count += 1;

        self.fps_accumulator += raw_dt;
        self.fps_frames += 1;
        if self.fps_accumulator >= 0.5 {
            self.fps = self.fps_frames as f32 / self.fps_accumulator;
            self.fps_accumulator = 0.0;
            self.fps_frames = 0;
        }

        self.delta_seconds
    }

    pub fn delta_seconds(&self) -> f32 {
        self.delta_seconds
    }

    pub fn elapsed_seconds(&self) -> f64 {
        self.elapsed_seconds
    }

    pub fn frame_count(&self) -> u64 {
        self.frame_count
    }

    pub fn fps(&self) -> f32 {
        self.fps
    }
}
