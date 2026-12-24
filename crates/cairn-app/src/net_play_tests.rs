use super::*;
use crate::net_server::step_players;
use cairn_collab::{
    multiplayer::MultiplayerHost,
    next_37_headless_runtime::{HeadlessRuntime, TickBudget},
};
#[test]
fn strict_local_args() -> Result<()> {
    assert!(JoinArgs::parse(["--port".into(), "0".into()]).is_err());
    assert!(JoinArgs::parse(["--address".into(), "8.8.8.8".into()]).is_err());
    assert!(JoinArgs::parse(["--move".into(), "east".into()]).is_err());
    let a = JoinArgs::parse([
        "--ticks".into(),
        "5".into(),
        "--move".into(),
        "north".into(),
    ])?;
    assert!(a.addr.ip().is_loopback());
    assert_eq!(a.movement, Vec3::NEG_Z);
    Ok(())
}
#[test]
fn scene_replication_never_mutates_authored_entities() {
    let mut scene = playground();
    let ground = scene.entities[0].clone();
    let mut p = Presentation::default();
    let mut actor = EntityState {
        position: [2., 0.5, 4.],
        ..Default::default()
    };
    p.sync(&mut scene, 1, [(1, actor), (2, actor)]);
    let id = p.local[&1];
    assert_ne!(id, ground.id);
    actor.position = [3., 0.5, 4.];
    p.sync(&mut scene, 1, [(1, actor)]);
    assert_eq!(id, p.local[&1]);
    assert!(!p.local.contains_key(&2));
    assert_eq!(
        scene
            .entities
            .iter()
            .find(|e| e.id == id)
            .unwrap()
            .position
            .to_array(),
        actor.position
    );
    p.clear(&mut scene);
    assert_eq!(scene.entities.len(), 1);
    assert_eq!(scene.entities[0].id, ground.id);
    assert_eq!(scene.entities[0].position, ground.position);
}
#[test]
fn real_two_clients_distinct_movement_interpolation_and_disconnect() -> Result<()> {
    let h = MultiplayerHost::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), "play-test")?;
    let addr = h.local_addr()?;
    let mut h = HeadlessRuntime::new(h, TickBudget::default())?;
    let mut a = NetPlay::connect(addr, "play-test")?;
    let mut b = NetPlay::connect(addr, "play-test")?;
    let mut sa = playground();
    let mut sb = playground();
    let begin = Instant::now();
    loop {
        h.advance(Duration::from_millis(17), |mut t| {
            step_players(&mut t);
            Ok(())
        })?;
        a.pump(&mut sa, Vec3::ZERO)?;
        b.pump(&mut sb, Vec3::ZERO)?;
        if a.presentation.local.len() == 2 && b.presentation.local.len() == 2 {
            break;
        }
        ensure!(begin.elapsed() < Duration::from_secs(5), "join timed out");
        std::thread::sleep(Duration::from_millis(3));
    }
    let id_a = a.wire.as_ref().unwrap().client_id().unwrap();
    let id_b = b.wire.as_ref().unwrap().client_id().unwrap();
    assert_ne!(id_a, id_b);
    assert_eq!(
        a.wire.as_ref().unwrap().snapshot().unwrap().entities.len(),
        2
    );
    let initial = h.host().snapshot().entities.clone();
    assert_ne!(initial[&id_a].position, initial[&id_b].position);
    for _ in 0..70 {
        h.advance(Duration::from_millis(17), |mut t| {
            step_players(&mut t);
            Ok(())
        })?;
        a.pump(&mut sa, Vec3::X)?;
        b.pump(&mut sb, Vec3::NEG_Z)?;
        std::thread::sleep(Duration::from_millis(17));
    }
    let truth = h.host().snapshot();
    assert!(truth.entities[&id_a].position[0] > initial[&id_a].position[0] + 1.);
    assert!(truth.entities[&id_b].position[2] < initial[&id_b].position[2] - 1.);
    for client in [&a, &b] {
        let wire = client.wire.as_ref().unwrap();
        let latest = wire.snapshot().unwrap();
        assert!(latest.entities[&id_a].position[0] > initial[&id_a].position[0] + 0.5);
        assert!(latest.entities[&id_b].position[2] < initial[&id_b].position[2] - 0.5);
        assert!(wire.render_sample().unwrap().entity(id_a).is_some());
        assert_eq!(client.presentation.local.len(), 2);
    }
    let own_local = a.presentation.local[&id_a];
    drop(b);
    let begin = Instant::now();
    while a.presentation.local.contains_key(&id_b) {
        h.advance(Duration::from_millis(17), |mut t| {
            step_players(&mut t);
            Ok(())
        })?;
        a.pump(&mut sa, Vec3::ZERO)?;
        ensure!(
            begin.elapsed() < Duration::from_secs(5),
            "disconnect timed out"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(a.presentation.local[&id_a], own_local);
    assert!(!h.host().snapshot().entities.contains_key(&id_b));
    assert_eq!(sa.entities.len(), 2); // authored floor + own actor
    Ok(())
}
