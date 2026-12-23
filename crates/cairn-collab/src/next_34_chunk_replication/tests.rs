use super::*;

const KEY: ChunkKey = ChunkKey {
    epoch: 42,
    seed: 77,
    generator_version: 1,
    coord: [-1, 1, -2],
};
const CELL: [i32; 3] = [-1, 16, -32];

fn seeded() -> ChunkPublisher {
    ChunkPublisher::new(KEY, 0, (0..16).map(|i| ([-16 + i, 16, -32], 7))).unwrap()
}

fn wire(packet: &ChunkUpdate) -> ChunkUpdate {
    let bytes = serde_json::to_vec(packet).unwrap();
    assert!(bytes.len() <= UPDATE_LIMIT);
    serde_json::from_slice(&bytes).unwrap()
}

fn advance(publisher: &mut ChunkPublisher, value: u16) -> ChunkUpdate {
    let before = publisher.snapshot().revision();
    assert!(publisher.publish([(CELL, Some(value))]).unwrap());
    let update = publisher.for_peer(Some(before)).unwrap();
    assert_eq!(update.base_revision(), Some(before));
    assert!(
        serde_json::to_vec(update).unwrap().len()
            < serde_json::to_vec(publisher.snapshot()).unwrap().len()
    );
    wire(update)
}

#[test]
fn deterministic_snapshots_reset_missing_edits_and_distinguish_air_from_restore() {
    let mut publisher = seeded();
    let reversed =
        ChunkPublisher::new(KEY, 0, (0..16).rev().map(|i| ([-16 + i, 16, -32], 7))).unwrap();
    assert_eq!(publisher.snapshot(), reversed.snapshot());
    assert!(publisher.for_peer(Some(0)).is_none());
    let stale = [-1, 31, -17];
    let mut client = ChunkReplica::new(KEY, [(stale, 4)]).unwrap();
    let mut writes = vec![];
    client
        .receive(wire(publisher.for_peer(None).unwrap()), |p, v| {
            writes.push((p, v))
        })
        .unwrap();
    assert_eq!(writes.len(), 17);
    assert!(writes.contains(&(stale, None)));
    assert!(writes.contains(&(CELL, Some(7))));

    assert!(!publisher.publish([(CELL, None), (CELL, Some(7))]).unwrap());
    assert_eq!(publisher.snapshot().revision(), 0);
    let dig = advance(&mut publisher, 0);
    assert!(!publisher.publish([(CELL, Some(0))]).unwrap());
    assert_eq!(publisher.for_peer(Some(0)), Some(&dig));
    writes.clear();
    client.receive(dig, |p, v| writes.push((p, v))).unwrap();
    assert!(publisher.publish([(CELL, None)]).unwrap());
    let reset = publisher.for_peer(Some(1)).unwrap();
    assert_eq!(reset.base_revision(), Some(1));
    client
        .receive(wire(reset), |p, v| writes.push((p, v)))
        .unwrap();
    assert_eq!(writes, [(CELL, Some(0)), (CELL, None)]);

    let removed = (0..16).map(|i| ([-16 + i, 16, -32], None));
    assert!(publisher.publish(removed).unwrap());
    let full = publisher.for_peer(Some(2)).unwrap();
    assert_eq!(full.base_revision(), None);
    client
        .receive(wire(full), |_, v| assert_eq!(v, None))
        .unwrap();
    assert!(client.cells.is_empty());
}

#[test]
fn every_order_of_a_baseline_and_three_deltas_converges_even_with_duplicates() {
    let mut p = seeded();
    let packets = [
        wire(p.snapshot()),
        advance(&mut p, 1),
        advance(&mut p, 2),
        advance(&mut p, 3),
    ];
    for a in 0..4 {
        for b in 0..4 {
            for c in 0..4 {
                if a == b || a == c || b == c {
                    continue;
                }
                let mut replica = ChunkReplica::new(KEY, []).unwrap();
                let mut sink = BTreeMap::new();
                for i in [a, b, c, 6 - a - b - c] {
                    let previous = replica.revision();
                    replica
                        .receive(packets[i].clone(), |pos, value| {
                            sink.insert(pos, value.unwrap());
                        })
                        .unwrap();
                    assert!(replica.revision() >= previous);
                    assert_eq!(
                        replica.receive(packets[i].clone(), |_, _| panic!()),
                        Ok(Delivery::Ignored)
                    );
                }
                assert_eq!(replica.revision(), Some(3));
                assert!(!replica.needs_resync());
                assert_eq!(sink.len(), 16);
                assert_eq!(sink[&CELL], 3);
                assert_eq!(
                    replica.receive(packets[0].clone(), |_, _| panic!()),
                    Ok(Delivery::Ignored)
                );
            }
        }
    }
}

#[test]
fn gap_retries_are_throttled_and_full_reply_is_independent_of_peer_baseline() {
    let mut p = seeded();
    let mut r = ChunkReplica::new(KEY, []).unwrap();
    let now = Instant::now();
    let retry = Duration::from_millis(250);
    let join = r.poll_resync(now, retry).unwrap();
    assert_eq!(join.installed, None);
    r.receive(wire(p.resync(&join).unwrap()), |_, _| {})
        .unwrap();
    advance(&mut p, 8);
    let missing = wire(p.snapshot());
    let later = advance(&mut p, 9);
    assert_eq!(r.receive(later, |_, _| panic!()), Ok(Delivery::Waiting));
    let request = r.poll_resync(now, retry).unwrap();
    assert_eq!((request.installed, request.wanted), (Some(0), 2));
    assert!(r.poll_resync(now + retry / 2, retry).is_none());
    assert_eq!(r.poll_resync(now + retry, retry), Some(request));
    let bytes = serde_json::to_vec(&request).unwrap();
    assert!(bytes.len() <= REQUEST_LIMIT);
    let request = serde_json::from_slice(&bytes).unwrap();
    let full = p.resync(&request).unwrap();
    assert_eq!(p.for_peer(Some(0)), Some(full));
    assert_eq!(full.base_revision(), None);
    assert_eq!(
        p.resync(&ResyncRequest {
            installed: Some(1),
            ..request
        }),
        Ok(full)
    );
    assert_eq!(
        p.resync(&ResyncRequest {
            wanted: 3,
            ..request
        }),
        Err(ReplicationError::FutureRevision)
    );

    // An older full reply can still bridge the gap. The later reply becomes stale.
    let mut writes = vec![];
    assert_eq!(
        r.receive(missing, |p, v| writes.push((p, v))),
        Ok(Delivery::Applied(2))
    );
    assert_eq!(writes, [(CELL, Some(9))]);
    assert_eq!(
        r.receive(wire(full), |_, _| panic!()),
        Ok(Delivery::Ignored)
    );
    assert!(r.poll_resync(now + retry * 2, retry).is_none());
}

#[test]
fn explicit_resync_survives_in_flight_deltas_and_stale_replies() {
    let mut p = seeded();
    let mut r = ChunkReplica::new(KEY, []).unwrap();
    let old = wire(p.snapshot());
    r.receive(old.clone(), |_, _| {}).unwrap();
    r.request_resync();
    let delta = advance(&mut p, 8);
    assert_eq!(r.receive(delta, |_, _| {}), Ok(Delivery::Applied(1)));
    assert_eq!(r.receive(old, |_, _| panic!()), Ok(Delivery::Ignored));
    let request = r.poll_resync(Instant::now(), Duration::ZERO).unwrap();
    let latest = wire(p.resync(&request).unwrap());
    assert_eq!(r.receive(latest, |_, _| panic!()), Ok(Delivery::Applied(1)));
    assert!(!r.needs_resync());

    // The transport can flag loss of the very last update before another delta exists.
    advance(&mut p, 9);
    r.request_resync();
    let request = r.poll_resync(Instant::now(), Duration::ZERO).unwrap();
    let mut writes = vec![];
    r.receive(wire(p.resync(&request).unwrap()), |pos, id| {
        writes.push((pos, id))
    })
    .unwrap();
    assert_eq!(writes, [(CELL, Some(9))]);
    assert!(!r.needs_resync());
}

#[test]
fn bounded_queue_does_not_forget_a_dropped_target() {
    let mut p = seeded();
    let mut r = ChunkReplica::new(KEY, []).unwrap();
    r.receive(wire(p.snapshot()), |_, _| {}).unwrap();
    let first = advance(&mut p, 8);
    let late: Vec<_> = (9..20).map(|id| advance(&mut p, id)).collect();
    for packet in late.into_iter().rev() {
        assert_eq!(r.receive(packet, |_, _| panic!()), Ok(Delivery::Waiting));
        assert!(r.buffered.len() <= REORDER_CAPACITY);
    }
    let reached = 1 + REORDER_CAPACITY as u64;
    assert_eq!(r.receive(first, |_, _| {}), Ok(Delivery::Applied(reached)));
    let request = r
        .poll_resync(Instant::now(), Duration::from_secs(1))
        .unwrap();
    assert_eq!(request.wanted, 12);
    let reply = p.resync(&request).unwrap();
    assert_eq!(
        r.receive(wire(reply), |p, v| assert_eq!((p, v), (CELL, Some(19)))),
        Ok(Delivery::Applied(12))
    );
    assert!(!r.needs_resync());
    assert!(r.buffered.is_empty());
}

#[test]
fn malformed_frames_cannot_partially_apply_or_poison_revision_watermark() {
    let mut p = seeded();
    let mut r = ChunkReplica::new(KEY, []).unwrap();
    r.receive(wire(p.snapshot()), |_, _| {}).unwrap();
    let mut damaged = advance(&mut p, 8);
    damaged.revision = u64::MAX;
    damaged.payload = Payload::Delta {
        base: u64::MAX - 1,
        changes: vec![(0, Some(4))],
    };
    assert_eq!(
        r.receive(damaged, |_, _| panic!()),
        Err(ReplicationError::ChecksumMismatch)
    );

    let before = r.cells.clone();
    for payload in [
        Payload::Delta {
            base: 0,
            changes: vec![],
        },
        Payload::Delta {
            base: 0,
            changes: vec![(1, None), (1, Some(9))],
        },
        Payload::Delta {
            base: 0,
            changes: vec![(1, Some(9)), (VOLUME, None)],
        },
        Payload::Delta {
            base: 1,
            changes: vec![(1, None)],
        },
        Payload::Delta {
            base: u64::MAX,
            changes: vec![(1, None)],
        },
        Payload::Snapshot(vec![(2, 0), (1, 0)]),
        Payload::Snapshot(vec![(VOLUME, 0)]),
    ] {
        let packet = ChunkUpdate::prepare(KEY, 1, payload).0;
        assert_eq!(
            r.receive(packet, |_, _| panic!()),
            Err(ReplicationError::InvalidUpdate)
        );
        assert_eq!(r.revision(), Some(0));
        assert_eq!(r.cells, before);
        assert!(r.buffered.is_empty());
    }
    let request = r.poll_resync(Instant::now(), Duration::ZERO).unwrap();
    assert_eq!(request.wanted, 0);
    r.receive(wire(p.resync(&request).unwrap()), |_, _| {})
        .unwrap();
    assert!(!r.needs_resync());
    let mut value = serde_json::to_value(p.snapshot()).unwrap();
    value["extra"] = true.into();
    assert!(serde_json::from_value::<ChunkUpdate>(value).is_err());
}

#[test]
fn protocol_and_world_are_pinned_by_the_subscriber() {
    let p = seeded();
    let mut r = ChunkReplica::new(KEY, []).unwrap();
    let request = r.poll_resync(Instant::now(), Duration::ZERO).unwrap();
    for other in [
        ChunkKey { epoch: 43, ..KEY },
        ChunkKey { seed: 1, ..KEY },
        ChunkKey {
            generator_version: 2,
            ..KEY
        },
        ChunkKey {
            coord: [0; 3],
            ..KEY
        },
    ] {
        let foreign = ChunkPublisher::new(other, 100, []).unwrap();
        assert_eq!(
            r.receive(wire(foreign.snapshot()), |_, _| panic!()),
            Err(ReplicationError::WrongChunk)
        );
        assert_eq!(foreign.resync(&request), Err(ReplicationError::WrongChunk));
    }
    let mut wrong = wire(p.snapshot());
    wrong.protocol += 1;
    assert_eq!(
        r.receive(wrong, |_, _| panic!()),
        Err(ReplicationError::WrongProtocol)
    );
    assert_eq!(
        p.resync(&ResyncRequest {
            protocol: 2,
            ..request
        }),
        Err(ReplicationError::WrongProtocol)
    );
    assert_eq!(r.revision(), None);
    assert!(r.buffered.is_empty());
}

#[test]
fn bad_local_batches_and_exhaustion_preserve_the_last_good_publication() {
    assert!(matches!(
        ChunkPublisher::new(KEY, 0, [(CELL, 7), (CELL, 8)]),
        Err(ReplicationError::DuplicateOverride)
    ));
    let mut p = seeded();
    let previous = advance(&mut p, 3);
    let snapshot = p.snapshot().clone();
    for outside in [[0, 16, -32], [i32::MAX; 3], [i32::MIN; 3]] {
        assert_eq!(
            p.publish([(CELL, None), (outside, Some(2))]),
            Err(ReplicationError::CellOutsideChunk)
        );
        assert_eq!(p.snapshot(), &snapshot);
        assert_eq!(p.for_peer(Some(0)), Some(&previous));
    }
    assert!(matches!(
        ChunkReplica::new(
            ChunkKey {
                coord: [i32::MAX; 3],
                ..KEY
            },
            []
        ),
        Err(ReplicationError::InvalidChunk)
    ));
    let mut exhausted = ChunkPublisher::new(KEY, u64::MAX - 1, []).unwrap();
    assert!(exhausted.publish([(CELL, Some(0))]).unwrap());
    let last = exhausted.snapshot().clone();
    assert_eq!(
        exhausted.publish([(CELL, None)]),
        Err(ReplicationError::RevisionExhausted)
    );
    assert_eq!(exhausted.snapshot(), &last);
}

#[test]
fn full_volume_fits_frame_and_preserves_extreme_signed_cells() {
    let key = ChunkKey {
        coord: [i32::MIN / 16, i32::MAX / 16, -1],
        epoch: u64::MAX,
        seed: u64::MAX,
        generator_version: u16::MAX,
    };
    assert_eq!(key.position(0), [i32::MIN, i32::MAX - 15, -16]);
    assert_eq!(key.position(VOLUME - 1), [i32::MIN + 15, i32::MAX, -1]);
    let edits = (0..VOLUME).map(|i| (key.position(i), u16::MAX));
    let p = ChunkPublisher::new(key, u64::MAX, edits).unwrap();
    let mut r = ChunkReplica::new(key, []).unwrap();
    let mut n = 0;
    r.receive(wire(p.snapshot()), |pos, value| {
        assert_eq!(pos, key.position(n));
        assert_eq!(value, Some(u16::MAX));
        n += 1;
    })
    .unwrap();
    assert_eq!(n, VOLUME);
    assert_eq!(r.revision(), Some(u64::MAX));
}
