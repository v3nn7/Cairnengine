use super::*;
use crate::network_sync::{QuantizationConfig, decode_delta, encode_delta, encode_full_snapshot};
use glam::{Quat, Vec3};

const ID: NetworkEntityId = 7;

fn world(tick: u64, x: f32) -> WorldSnapshot {
    let mut world = WorldSnapshot::new(tick);
    world.insert(
        ID,
        EntityState::new(Vec3::X * x, Quat::IDENTITY, Vec3::X * 4.0, Vec3::ONE, 1),
    );
    world
}

fn config() -> SnapshotConfig {
    SnapshotConfig {
        tick_hz: NonZeroU32::new(20).unwrap(),
        delay: Duration::ZERO,
        ..SnapshotConfig::default()
    }
}

fn x(sample: Sample<'_>) -> f32 {
    sample.entity(ID).unwrap().position[0]
}

#[test]
fn empty_warmup_and_exact_boundaries() {
    let mut buffer = SnapshotBuffer::new(SnapshotConfig::default());
    assert!(buffer.sample(0, Duration::ZERO).is_none());
    buffer.push(world(0, 2.0)).unwrap();
    assert!(matches!(
        buffer.sample(0, Duration::from_millis(99)),
        Some(Sample::BeforeHistory(_))
    ));
    assert!(matches!(
        buffer.sample(6, Duration::ZERO),
        Some(Sample::Exact(_))
    ));
    buffer.push(world(9, 5.0)).unwrap();
    assert_eq!(x(buffer.sample(15, Duration::ZERO).unwrap()), 5.0);
}

#[test]
fn reordering_correction_and_eviction_keep_indices_aligned() {
    let mut buffer = SnapshotBuffer::new(SnapshotConfig {
        capacity: 3,
        ..config()
    });
    for (tick, position) in [(10, 1.0), (18, 5.0), (14, 2.0), (14, 3.0), (8, 100.0)] {
        buffer.push(world(tick, position)).unwrap();
    }
    assert_eq!(x(buffer.sample(12, Duration::ZERO).unwrap()), 2.0);
    assert_eq!(x(buffer.sample(16, Duration::ZERO).unwrap()), 4.0);
    buffer.push(world(22, 7.0)).unwrap();
    let early = buffer.sample(10, Duration::ZERO).unwrap();
    assert!(matches!(early, Sample::BeforeHistory(_)));
    assert_eq!(x(early), 3.0);
    assert_eq!(buffer.history.len(), 3);
    assert_eq!(buffer.ticks.len(), 3);
}

#[test]
fn delayed_fraction_uses_real_gap_and_shortest_quaternion_arc() {
    let mut buffer = SnapshotBuffer::new(SnapshotConfig {
        delay: Duration::from_millis(125),
        ..config()
    });
    buffer.push(world(100, 0.0)).unwrap();
    let mut next = world(106, 8.0);
    let state = next.entities.get_mut(&ID).unwrap();
    state.rotation = (-Quat::from_rotation_z(120_f32.to_radians())).to_array();
    state.velocity = [0.0, 4.0, -8.0];
    state.scale = [5.0, 1.0, 9.0];
    state.flags = 9;
    buffer.push(next).unwrap();

    // At 20 Hz, 107 minus 125 ms lands at 104.5, 75% through the gap.
    let sample = buffer.sample(107, Duration::ZERO).unwrap();
    let pose = sample.entity(ID).unwrap();
    assert_eq!(pose.position, [6.0, 0.0, 0.0]);
    assert_eq!(pose.velocity, [1.0, 3.0, -6.0]);
    assert_eq!(pose.scale, [4.0, 1.0, 7.0]);
    assert_eq!(pose.flags, 1);
    assert!(pose.rotation_quat().is_normalized());
    assert!((pose.rotation_quat() * Vec3::X).abs_diff_eq(Vec3::Y, 1e-5));
}

#[test]
fn discrete_state_and_membership_change_at_the_later_tick() {
    let mut buffer = SnapshotBuffer::new(config());
    let mut left = world(0, 0.0);
    left.insert(3, EntityState::default());
    let mut right = world(1, 1.0);
    right.entities.get_mut(&ID).unwrap().flags = 12;
    right.insert(9, EntityState::default());
    buffer.push(left).unwrap();
    buffer.push(right).unwrap();

    let between = buffer.sample(0, Duration::from_millis(49)).unwrap();
    assert_eq!(
        between.entities().map(|(id, _)| id).collect::<Vec<_>>(),
        [3, ID]
    );
    assert_eq!(between.entity(3), Some(EntityState::default()));
    assert_eq!(between.entity(9), None);
    assert_eq!(between.entity(ID).unwrap().flags, 1);
    let at = buffer.sample(0, Duration::from_millis(50)).unwrap();
    assert_eq!(at.entities().map(|(id, _)| id).collect::<Vec<_>>(), [ID, 9]);
    assert_eq!(at.entity(3), None);
    assert_eq!(at.entity(ID).unwrap().flags, 12);
}

#[test]
fn prediction_is_in_seconds_stops_at_limit_and_recovers_without_feedback() {
    let mut buffer = SnapshotBuffer::new(SnapshotConfig {
        delay: Duration::from_millis(100),
        max_extrapolation: Duration::from_millis(75),
        ..config()
    });
    buffer.push(world(10, 1.0)).unwrap();
    let moving = buffer.sample(10, Duration::from_millis(125)).unwrap();
    assert!(matches!(moving, Sample::Extrapolated { capped: false, .. }));
    assert_eq!(x(moving), 1.1);
    let endpoint = buffer.sample(10, Duration::from_millis(175)).unwrap();
    assert_eq!(x(endpoint), 1.3);
    for elapsed in [
        Duration::from_millis(176),
        Duration::from_secs(60),
        Duration::MAX,
    ] {
        let frozen = buffer.sample(10, elapsed).unwrap();
        assert!(matches!(frozen, Sample::Extrapolated { capped: true, .. }));
        assert_eq!(frozen.entity(ID), endpoint.entity(ID));
    }

    buffer.push(world(14, 3.0)).unwrap();
    let recovered = buffer.sample(10, Duration::from_millis(200)).unwrap();
    assert_eq!(x(recovered), 2.0);
    assert_eq!(x(buffer.sample(12, Duration::ZERO).unwrap()), 1.0);
}

#[test]
fn disabled_prediction_and_minimal_capacity_hold_the_newest_world() {
    let mut buffer = SnapshotBuffer::new(SnapshotConfig {
        capacity: 0,
        max_extrapolation: Duration::ZERO,
        ..config()
    });
    buffer.push(world(20, 8.0)).unwrap();
    buffer.push(world(19, 0.0)).unwrap();
    assert_eq!(x(buffer.sample(0, Duration::ZERO).unwrap()), 8.0);
    assert_eq!(x(buffer.sample(99, Duration::ZERO).unwrap()), 8.0);
}

#[test]
fn sub_tick_precision_is_preserved_across_the_u64_boundary() {
    let mut buffer = SnapshotBuffer::new(config());
    buffer.push(world(u64::MAX - 1, 0.0)).unwrap();
    buffer.push(world(u64::MAX, 10.0)).unwrap();
    assert_eq!(
        x(buffer
            .sample(u64::MAX - 1, Duration::from_millis(25))
            .unwrap()),
        5.0
    );
    assert!(matches!(
        buffer.sample(u64::MAX, Duration::ZERO),
        Some(Sample::Exact(_))
    ));
    assert_eq!(
        x(buffer.sample(u64::MAX, Duration::from_millis(25)).unwrap()),
        10.1
    );
}

#[test]
fn invalid_corrections_cannot_poison_valid_history() {
    let mut buffer = SnapshotBuffer::new(config());
    buffer.push(world(2, 4.0)).unwrap();
    for invalid in [
        EntityState {
            rotation: [0.0; 4],
            ..EntityState::default()
        },
        EntityState {
            velocity: [f32::INFINITY; 3],
            ..EntityState::default()
        },
        EntityState {
            scale: [f32::NAN; 3],
            ..EntityState::default()
        },
        EntityState {
            position: [f32::NAN; 3],
            ..EntityState::default()
        },
    ] {
        let mut update = world(2, 6.0);
        update.insert(11, invalid);
        assert_eq!(buffer.push(update), Err(11));
        assert_eq!(x(buffer.sample(2, Duration::ZERO).unwrap()), 4.0);
    }
}

#[test]
fn samples_reconstructed_full_and_delta_snapshots() {
    let quantization = QuantizationConfig::default();
    let full = encode_full_snapshot(&world(3, 1.0), &quantization).unwrap();
    let first = decode_delta(None, &full, &quantization).unwrap();
    let delta = encode_delta(&first, &world(7, 5.0), &quantization).unwrap();
    let next = decode_delta(Some(&first), &delta, &quantization).unwrap();
    let mut buffer = SnapshotBuffer::new(config());
    buffer.push(first).unwrap();
    buffer.push(next).unwrap();
    let sample = buffer.sample(5, Duration::ZERO).unwrap();
    assert!((x(sample) - 3.0).abs() < 0.02);
    assert_eq!(
        sample.entities().next(),
        Some((ID, sample.entity(ID).unwrap()))
    );
}
