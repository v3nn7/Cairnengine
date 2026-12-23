//! Optional Scene viewport overlay. All sources are borrowed and read-only.
//! See INTEGRATION.md for the frame lifecycle and the render-pass insertion point.

mod collision;
mod gpu;
mod navigation;

#[cfg(test)]
mod tests;

use cairn_render::debug_draw::{DEFAULT_MAX_VERTICES, DebugDrawBatch, DebugVertex};
use glam::Vec4;

/// Hard ceiling shared by the CPU line list and its GPU vertex buffer.
pub const MAX_LINES: usize = DEFAULT_MAX_VERTICES / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Collider,
    Trigger,
    Contact,
    NavBoundary,
    NavPortal,
    NavPath,
}

impl Category {
    pub const ALL: [Self; 6] = [
        Self::Collider,
        Self::Trigger,
        Self::Contact,
        Self::NavBoundary,
        Self::NavPortal,
        Self::NavPath,
    ];

    /// Legend label and display-linear RGBA. The same colors feed the shader.
    pub const fn legend(self) -> (&'static str, [f32; 4]) {
        match self {
            Self::Collider => ("Box colliders", [0.03, 0.58, 1.0, 1.0]),
            Self::Trigger => ("Trigger volumes", [1.0, 0.36, 0.025, 1.0]),
            Self::Contact => ("Contact normals", [1.0, 0.04, 0.08, 1.0]),
            Self::NavBoundary => ("Walkable boundaries", [0.04, 0.95, 0.30, 1.0]),
            Self::NavPortal => ("Navigation portals", [0.80, 0.16, 1.0, 1.0]),
            Self::NavPath => ("Navigation path", [1.0, 0.92, 0.12, 1.0]),
        }
    }
}

/// Disabled by default. A viewport can retain this value alongside its UI state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Layers([bool; Category::ALL.len()]);

impl Layers {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "All-layer preset is covered by tests pending UI exposure"
        )
    )]
    pub const ALL: Self = Self([true; Category::ALL.len()]);

    pub fn set(&mut self, category: Category, visible: bool) {
        self.0[category as usize] = visible;
    }

    pub fn enabled(self, category: Category) -> bool {
        self.0[category as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverlayStats {
    lines: [usize; Category::ALL.len()],
    pub invalid_shapes: usize,
    /// At least one enabled source was cut short by the frame budget.
    pub truncated: bool,
}

impl OverlayStats {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Per-category diagnostic counts await viewport UI integration"
        )
    )]
    pub fn lines(&self, category: Category) -> usize {
        self.lines[category as usize]
    }
}

/// One instance per viewport. The GPU resources are lazy and survive resizes.
pub struct DebugOverlay {
    batch: DebugDrawBatch,
    layers: Layers,
    stats: OverlayStats,
    pass: Option<gpu::LinePass>,
}

impl DebugOverlay {
    pub fn new(max_lines: usize) -> Self {
        Self {
            batch: DebugDrawBatch::new(2 * max_lines.min(MAX_LINES)),
            layers: Layers::default(),
            stats: OverlayStats::default(),
            pass: None,
        }
    }

    pub fn begin_frame(&mut self, layers: Layers) {
        self.batch.clear();
        self.stats = OverlayStats::default();
        self.layers = layers;
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "CPU vertex inspection API is used by overlay tests"
        )
    )]
    pub fn vertices(&self) -> &[DebugVertex] {
        self.batch.vertices()
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Overlay diagnostics await viewport UI integration"
        )
    )]
    pub fn stats(&self) -> OverlayStats {
        self.stats
    }

    fn room(&mut self, lines: usize) -> bool {
        let fits = lines <= self.batch.remaining_lines();
        self.stats.truncated |= !fits;
        fits
    }

    // DebugDrawBatch guarantees complete line pairs. Extend that guarantee to whole
    // shapes, including failures halfway through an arc or a multi-segment path.
    fn emit(
        &mut self,
        category: Category,
        minimum_lines: usize,
        draw: impl FnOnce(&mut DebugDrawBatch, Vec4) -> bool,
    ) {
        if !self.layers.enabled(category) || !self.room(minimum_lines) {
            return;
        }
        let start = self.batch.line_count();
        if draw(&mut self.batch, Vec4::from_array(category.legend().1)) {
            self.stats.lines[category as usize] += self.batch.line_count() - start;
        } else {
            if self.batch.is_full() {
                self.stats.truncated = true;
            } else {
                self.stats.invalid_shapes += 1;
            }
            // Shrinking the logical cap truncates without freeing the allocation.
            let cap = self.batch.max_vertices();
            self.batch.set_max_vertices(start * 2);
            self.batch.set_max_vertices(cap);
        }
    }
}
