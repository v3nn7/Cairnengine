use super::*;
use crate::network_sync::{EntityState, QuantizationConfig, SnapshotDelta, encode_delta};
use glam::Quat;
use std::io::Write;
use std::net::Ipv4Addr;

fn host() -> MultiplayerHost {
    MultiplayerHost::bind((Ipv4Addr::LOCALHOST, 0).into(), "local").unwrap()
}

fn until(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out polling loopback");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn invalid_handshakes_and_forged_inputs_only_drop_the_sender() {
    let mut host = host();
    let addr = host.local_addr().unwrap();
    let mut client = MultiplayerClient::connect(addr, "local").unwrap();
    until(|| {
        host.poll().unwrap();
        client.poll().unwrap()
    });
    let id = client.client_id().unwrap();
    let join = r#"{"Join":{"version":1,"session":"local"}}"#;
    for payload in [
        r#"{"Join":{"version":2,"session":"local"}}"#.to_owned(),
        r#"{"Join":{"version":1,"session":"other"}}"#.to_owned(),
        r#"{"Input":{"seq":1,"direction":[1,0,0]}}"#.to_owned(),
        format!("{join}\n{join}"),
        format!("{join}\n{{\"Input\":{{\"seq\":1,\"direction\":[2,0,0]}}}}"),
        format!("{join}\n{{\"Input\":{{\"seq\":2,\"direction\":[1,0,0],\"client_id\":{id}}}}}"),
        "x".repeat(CLIENT_LIMIT + 1),
    ] {
        let prior_id = host.last_id;
        let mut other = TcpStream::connect(addr).unwrap();
        writeln!(other, "{payload}").unwrap();
        until(|| {
            host.poll().unwrap();
            host.last_id > prior_id && host.peers.len() == 1
        });
        assert_eq!(
            host.players().collect::<Vec<_>>(),
            [(id, PlayerInput::default())]
        );
    }
    client.send_input(Vec3::Y).unwrap();
    until(|| {
        host.poll().unwrap();
        host.players()
            .any(|(player, input)| player == id && input.direction == Vec3::Y)
    });
}

#[test]
fn stale_or_duplicate_input_cannot_overwrite_the_latest_intent() {
    let mut latest = PlayerInput::default();
    for (seq, direction) in [(2, Vec3::X), (1, Vec3::Y), (2, Vec3::Z)] {
        latest.accept(PlayerInput { seq, direction }).unwrap();
    }
    assert_eq!(latest.seq, 2);
    assert_eq!(latest.direction, Vec3::X);
}

#[test]
fn client_delivers_final_snapshot_before_eof() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut client = MultiplayerClient::connect(listener.local_addr().unwrap(), "local").unwrap();
    let (mut server, _) = listener.accept().unwrap();
    let welcome = Welcome {
        version: VERSION,
        client_id: 1,
    };
    server
        .write_all(&encode(&welcome, CLIENT_LIMIT).unwrap())
        .unwrap();
    let last = Published::new(None, WorldSnapshot::new(42)).unwrap();
    server.write_all(&last.frame(None)).unwrap();
    server.shutdown(std::net::Shutdown::Write).unwrap();
    until(|| client.poll().unwrap());
    assert_eq!(client.snapshot().unwrap().tick, 42);
    until(|| match client.poll() {
        Ok(false) => false,
        Ok(true) => panic!("unexpected second snapshot"),
        Err(e) => {
            assert_eq!(e.kind(), ErrorKind::UnexpectedEof);
            true
        }
    });
}

#[test]
fn raw_simulation_baseline_still_obeys_wire_precision() {
    let config = QuantizationConfig::default();
    let mut base = WorldSnapshot::new(1);
    base.insert(
        7,
        EntityState {
            position: [0.001; 3],
            ..Default::default()
        },
    );
    let mut next = base.clone();
    next.tick += 1;
    let delta = encode_delta(&base, &next, &config).unwrap();
    assert!(delta.is_empty());
    let decoded = crate::network_sync::decode_delta(Some(&base), &delta, &config).unwrap();
    assert_eq!(decoded.entities[&7].position, [0.0; 3]);
}

#[test]
fn invalid_publish_keeps_last_good_tick() {
    let mut host = host();
    host.publish(WorldSnapshot::new(1)).unwrap();
    assert!(host.publish(WorldSnapshot::new(1)).is_err());
    for entity in [
        EntityState {
            velocity: [f32::NAN; 3],
            ..Default::default()
        },
        EntityState {
            position: [2048.0; 3],
            ..Default::default()
        },
        EntityState {
            rotation: [0.0; 4],
            ..Default::default()
        },
    ] {
        let mut next = WorldSnapshot::new(2);
        next.insert(1, entity);
        assert_eq!(
            host.publish(next).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert_eq!(host.snapshot(), &WorldSnapshot::new(1));
    }
    host.publish(WorldSnapshot::new(2)).unwrap();
}

#[test]
fn client_rejects_stale_inconsistent_or_malformed_updates() {
    let mut base = WorldSnapshot::new(5);
    base.insert(7, EntityState::default());
    let mut next = base.clone();
    next.tick += 1;
    next.entities.get_mut(&7).unwrap().flags = 1;
    let delta = encode_delta(&base, &next, &QuantizationConfig::default()).unwrap();
    assert!(reconstruct(None, delta.clone()).is_err());
    assert!(reconstruct(Some(&next), delta.clone()).is_err());
    let mut stale = delta.clone();
    stale.target_tick = 5;
    assert!(reconstruct(Some(&base), stale).is_err());
    let mut bad_mask = delta.clone();
    bad_mask.updated.get_mut(&7).unwrap().mask |= 0x80;
    assert!(reconstruct(Some(&base), bad_mask).is_err());
    let mut overlap = delta.clone();
    overlap.despawned.push(7);
    assert!(reconstruct(Some(&base), overlap).is_err());
    assert_eq!(
        reconstruct(Some(&base), delta).unwrap().entities[&7].flags,
        1
    );
}

#[test]
fn late_join_and_incremental_replica_agree_even_at_rotation_ties() {
    let mut base = WorldSnapshot::new(1);
    base.insert(
        7,
        EntityState {
            rotation: Quat::from_xyzw(0.5, 0.5, 0.5, 0.5).to_array(),
            ..Default::default()
        },
    );
    let parse = |frame: transport::Frame| serde_json::from_slice::<SnapshotDelta>(&frame).unwrap();
    let initial = Published::new(None, base.clone()).unwrap();
    let replica = reconstruct(None, parse(initial.frame(None))).unwrap();
    let mut next = base.clone();
    next.tick = 2;
    next.entities.get_mut(&7).unwrap().flags = 99;
    let published = Published::new(Some(&base), next).unwrap();
    let delta = parse(published.frame(Some(1)));
    assert_eq!(delta.base_tick, Some(1));
    let incremental = reconstruct(Some(&replica), delta).unwrap();
    let full = reconstruct(None, parse(published.frame(None))).unwrap();
    assert_eq!(incremental, full);
}
