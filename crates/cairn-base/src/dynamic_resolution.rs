//! Backend-independent dynamic render-resolution policy.
//! This is a controller, not an upscaler and not yet a rendering feature. Callers
//! must supply fresh, whole-frame GPU timing and use the proposed render extent.
const SCALE_STEP: u8 = 5;
const LOWER_CONFIRM: u8 = 3;
const RAISE_CONFIRM: u8 = 10;
const COOLDOWN_SAMPLES: u8 = 6;
const SMOOTHING: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
    pub target_gpu_ms: f32,
    pub min_percent: u8,
    pub max_percent: u8,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            target_gpu_ms: 16.67,
            min_percent: 60,
            max_percent: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub width: u32,
    pub height: u32,
}
impl Extent {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }
    pub const fn valid(self) -> bool {
        self.width > 0 && self.height > 0
    }
    /// Rounds each axis independently to the nearest pixel explicitly. Do not
    /// pad the active region to a workgroup multiple: dispatch groups round up.
    fn scale(self, percent: u8) -> Self {
        let dim =
            |d: u32| ((u64::from(d) * u64::from(percent) + 50) / 100).clamp(1, u64::from(d)) as u32;
        Self::new(dim(self.width), dim(self.height))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Physical output pixels, including native-resolution UI.
    pub output: Extent,
    /// Exact scene attachment extent. All depth/color/motion inputs must agree.
    pub render: Extent,
    pub percent: u8,
    /// Tag timing submissions with this value. Generation changes also invalidate
    /// history in an initial spatial implementation. A later temporal upscaler may
    /// support variable input sizes under its documented history contract.
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingScope {
    /// Measured complete GPU work for a presented frame, including fixed-cost passes.
    WholeGpuFrame,
    /// Opaque-only, incomplete or other partial timing is not sufficient.
    PartialGpu,
    /// CPU encoding, wall clock, display-vsync or CPU-only timings are not sufficient.
    CpuOrPresentation,
}
#[derive(Clone, Copy, Debug)]
pub struct TimingSample {
    pub frame: u64,
    pub generation: u64,
    pub gpu_ms: f32,
    pub scope: TimingScope,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Ignored,
    Hold,
    Changed(Plan),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidConfig {
    InvalidTarget,
    InvalidScaleRange,
    UnalignedScale,
}
impl Config {
    pub fn validate(self) -> Result<(), InvalidConfig> {
        if !self.target_gpu_ms.is_finite() || !(4.0..=100.0).contains(&self.target_gpu_ms) {
            return Err(InvalidConfig::InvalidTarget);
        }
        if self.min_percent < 50 || self.min_percent > self.max_percent || self.max_percent > 100 {
            return Err(InvalidConfig::InvalidScaleRange);
        }
        if !self.min_percent.is_multiple_of(SCALE_STEP)
            || !self.max_percent.is_multiple_of(SCALE_STEP)
        {
            return Err(InvalidConfig::UnalignedScale);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidStart {
    Config(InvalidConfig),
    ZeroExtent,
}

pub struct Controller {
    cfg: Config,
    plan: Plan,
    average: Option<f32>,
    last_frame: Option<u64>,
    overloaded: u8,
    headroom: u8,
    cooldown: u8,
}
impl Controller {
    pub fn new(cfg: Config, output: Extent) -> Result<Self, InvalidStart> {
        cfg.validate().map_err(InvalidStart::Config)?;
        if !output.valid() {
            return Err(InvalidStart::ZeroExtent);
        }
        Ok(Self {
            cfg,
            plan: Plan {
                output,
                render: output.scale(cfg.max_percent),
                percent: cfg.max_percent,
                generation: 1,
            },
            average: None,
            last_frame: None,
            overloaded: 0,
            headroom: 0,
            cooldown: 0,
        })
    }
    pub const fn plan(&self) -> Plan {
        self.plan
    }
    pub const fn average_gpu_ms(&self) -> Option<f32> {
        self.average
    }
    /// Invalidates delayed GPU timings, for example on a camera cut or mode change.
    /// No resize is proposed by this call, and no display size is altered.
    pub fn invalidate_samples(&mut self) {
        self.plan.generation = self.plan.generation.wrapping_add(1);
        self.average = None;
        self.last_frame = None;
        self.overloaded = 0;
        self.headroom = 0;
        self.cooldown = 0;
    }
    /// A zero-sized output (minimized window) must be suspended by its renderer.
    /// It never causes an allocation nor replaces the last valid control state.
    pub fn resize_output(&mut self, output: Extent) -> bool {
        if !output.valid() || self.plan.output == output {
            return false;
        }
        self.plan.output = output;
        self.plan.render = output.scale(self.plan.percent);
        self.invalidate_samples();
        true
    }
    /// Consume each completed full GPU sample once. Ignore old-generation or
    /// out-of-order results, missing/partial metrics and invalid durations.
    /// Resolution steps are deliberately slow and quantized to avoid allocation
    /// churn, unstable oscillations and changing temporal histories every frame.
    pub fn observe(&mut self, sample: TimingSample) -> Decision {
        if sample.scope != TimingScope::WholeGpuFrame
            || sample.generation != self.plan.generation
            || !sample.gpu_ms.is_finite()
            || !(0.001..=1000.0).contains(&sample.gpu_ms)
            || self.last_frame.is_some_and(|last| sample.frame <= last)
        {
            return Decision::Ignored;
        }
        self.last_frame = Some(sample.frame);
        let avg = self.average.map_or(sample.gpu_ms, |prev| {
            prev + (sample.gpu_ms - prev) * SMOOTHING
        });
        self.average = Some(avg);
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return Decision::Hold;
        }
        if avg > self.cfg.target_gpu_ms * 1.08 {
            self.overloaded = self.overloaded.saturating_add(1);
            self.headroom = 0;
        } else if avg < self.cfg.target_gpu_ms * 0.80 {
            self.headroom = self.headroom.saturating_add(1);
            self.overloaded = 0;
        } else {
            self.overloaded = 0;
            self.headroom = 0;
        }
        let current = self.plan.percent;
        let next = if self.overloaded >= LOWER_CONFIRM {
            current.saturating_sub(SCALE_STEP).max(self.cfg.min_percent)
        } else if self.headroom >= RAISE_CONFIRM {
            current.saturating_add(SCALE_STEP).min(self.cfg.max_percent)
        } else {
            current
        };
        if next == current {
            return Decision::Hold;
        }
        self.plan.percent = next;
        self.plan.render = self.plan.output.scale(next);
        self.invalidate_samples();
        self.cooldown = COOLDOWN_SAMPLES;
        Decision::Changed(self.plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ctl() -> Controller {
        Controller::new(Config::default(), Extent::new(1920, 1080)).unwrap()
    }
    fn feed(c: &mut Controller, frame: u64, ms: f32) -> Decision {
        c.observe(TimingSample {
            frame,
            generation: c.plan().generation,
            gpu_ms: ms,
            scope: TimingScope::WholeGpuFrame,
        })
    }
    #[test]
    fn extent_and_config() {
        let out = Extent::new(1919, 1081);
        let c = Controller::new(Config::default(), out).unwrap();
        assert_eq!(c.plan().render, out);
        assert_eq!(out.scale(50), Extent::new(960, 541));
        assert_eq!(Extent::new(1, 1).scale(50), Extent::new(1, 1));
        assert_eq!(
            Extent::new(u32::MAX, u32::MAX).scale(100),
            Extent::new(u32::MAX, u32::MAX)
        );
        assert!(Controller::new(Config::default(), Extent::new(0, 720)).is_err());
        assert_eq!(
            Config {
                target_gpu_ms: f32::NAN,
                ..Default::default()
            }
            .validate(),
            Err(InvalidConfig::InvalidTarget)
        );
        assert_eq!(
            Config {
                min_percent: 52,
                ..Default::default()
            }
            .validate(),
            Err(InvalidConfig::UnalignedScale)
        );
    }
    #[test]
    fn only_fresh_whole_gpu_samples_can_change_resolution() {
        let mut c = ctl();
        let old = c.plan().generation;
        for frame in 0..15 {
            for scope in [TimingScope::PartialGpu, TimingScope::CpuOrPresentation] {
                assert_eq!(
                    c.observe(TimingSample {
                        frame,
                        generation: old,
                        gpu_ms: 90.,
                        scope
                    }),
                    Decision::Ignored
                );
            }
        }
        assert_eq!(feed(&mut c, 0, 40.), Decision::Hold);
        assert_eq!(feed(&mut c, 0, 40.), Decision::Ignored);
        assert_eq!(feed(&mut c, 1, 40.), Decision::Hold);
        assert!(matches!(feed(&mut c, 2, 40.), Decision::Changed(_)));
        assert_eq!(c.plan().render, Extent::new(1824, 1026));
        assert_eq!(
            c.observe(TimingSample {
                frame: 3,
                generation: old,
                gpu_ms: 40.,
                scope: TimingScope::WholeGpuFrame
            }),
            Decision::Ignored
        );
        assert_eq!(c.plan().percent, 95);
    }
    #[test]
    fn cooldown_and_bounds() {
        let mut c = ctl();
        let mut changes = Vec::new();
        for frame in 0..200 {
            if let Decision::Changed(p) = feed(&mut c, frame, 100.) {
                changes.push((frame, p.percent));
            }
        }
        assert_eq!(changes.first(), Some(&(2, 95)));
        assert!(
            changes
                .windows(2)
                .all(|a| a[1].0 - a[0].0 >= u64::from(LOWER_CONFIRM + COOLDOWN_SAMPLES))
        );
        assert_eq!(c.plan().percent, 60);
        let at_min = c.plan().generation;
        for frame in 200..250 {
            assert_eq!(feed(&mut c, frame, 100.), Decision::Hold);
        }
        assert_eq!(c.plan().generation, at_min);
        // Recovery is intentionally slower and can never overshoot max.
        let mut first = None;
        for frame in 250..500 {
            if let Decision::Changed(p) = feed(&mut c, frame, 4.) {
                first.get_or_insert(frame);
                assert!(p.percent <= 100);
            }
        }
        assert!(first.unwrap() >= 250 + u64::from(RAISE_CONFIRM) - 1);
        assert_eq!(c.plan().percent, 100);
    }
    #[test]
    fn sustained_in_band_and_single_outlier() {
        let mut c = ctl();
        for frame in 0..32 {
            assert_eq!(feed(&mut c, frame, 16.0), Decision::Hold);
        }
        assert_eq!(feed(&mut c, 32, 20.), Decision::Hold);
        for frame in 33..96 {
            assert_eq!(feed(&mut c, frame, 16.0), Decision::Hold);
        }
        assert_eq!(c.plan().percent, 100);
    }
    #[test]
    fn resize_and_invalid_samples() {
        let mut c = ctl();
        let a = c.plan();
        assert!(!c.resize_output(Extent::new(0, 720)));
        assert_eq!(c.plan(), a);
        assert!(c.resize_output(Extent::new(1281, 721)));
        let b = c.plan();
        assert_eq!(b.render, b.output);
        assert_ne!(a.generation, b.generation);
        assert_eq!(
            c.observe(TimingSample {
                frame: 0,
                generation: a.generation,
                gpu_ms: 100.,
                scope: TimingScope::WholeGpuFrame
            }),
            Decision::Ignored
        );
        for ms in [0., f32::NAN, f32::INFINITY, -1.] {
            assert_eq!(feed(&mut c, 1, ms), Decision::Ignored);
        }
        assert_eq!(c.average_gpu_ms(), None);
        c.invalidate_samples();
        assert_ne!(b.generation, c.plan().generation);
    }
}
