//! Select one focus from the stimuli admitted by the host's existing sensors.

/// A sound need not have an identified source. Positions use world coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interest<Id = u64> {
    pub source: Option<Id>,
    pub position: [f32; 3],
    /// Normalized salience in (0, 1].
    pub strength: f32,
}

/// One allocation-free sample. Offer only stimuli that passed the world's
/// visibility, hearing, faction, etc. tests. An empty sample clears focus.
pub struct Senses<Id = u64> {
    pub(super) npc: Id,
    pub(super) origin: [f32; 3],
    pub(super) best: Option<Interest<Id>>,
}

impl<Id: Copy + Ord> Senses<Id> {
    /// Prefer stronger, then nearer signals. Resolve ties by source and
    /// position so the world's candidate iteration order does not matter.
    pub fn offer(&mut self, source: Option<Id>, position: [f32; 3], strength: f32) {
        if source == Some(self.npc)
            || !position.into_iter().all(f32::is_finite)
            || !strength.is_finite()
            || strength <= 0.0
        {
            return;
        }
        let strength = strength.min(1.0);
        if let Some(old) = self.best {
            let order = strength
                .total_cmp(&old.strength)
                .then_with(|| {
                    distance_squared(self.origin, old.position)
                        .total_cmp(&distance_squared(self.origin, position))
                })
                .then_with(|| old.source.cmp(&source))
                .then_with(|| old.position.partial_cmp(&position).unwrap());
            if !order.is_gt() {
                return;
            }
        }
        self.best = Some(Interest {
            source,
            position,
            strength,
        });
    }
}

// Widen before subtraction so even opposite finite f32 endpoints compare safely.
pub(super) fn distance_squared([x, y, z]: [f32; 3], [a, b, c]: [f32; 3]) -> f64 {
    let dx = f64::from(x) - f64::from(a);
    let dy = f64::from(y) - f64::from(b);
    let dz = f64::from(z) - f64::from(c);
    dx * dx + dy * dy + dz * dz
}
