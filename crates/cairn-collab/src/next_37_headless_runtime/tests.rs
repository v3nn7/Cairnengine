use super::*;
use crate::multiplayer::MultiplayerClient;
use crate::network_sync::{QuantizationConfig, WorldSnapshot};
use glam::Vec3;
use std::net::Ipv4Addr;
use std::time::Instant;

const STEP: Duration = Duration::from_millis(250);

fn runtime(slots: usize) -> io::Result<HeadlessRuntime> {
    let host = MultiplayerHost::bind((Ipv4Addr::LOCALHOST, 0).into(), "headless")?;
    HeadlessRuntime::new(
        host,
        TickBudget {
            tick_hz: 4,
            max_steps: 2,
            max_players: slots,
        },
    )
}

fn idle(_: Tick<'_>) -> io::Result<()> {
    Ok(())
}

fn move_players(tick: Tick<'_>) -> io::Result<()> {
    for (&id, input) in tick.players {
        let entity = tick.entities.get_mut(&id).unwrap();
        let velocity = input.direction * 2.0;
        entity.position = (entity.position_vec3() + velocity * tick.dt_seconds).to_array();
        entity.velocity = velocity.to_array();
    }
    Ok(())
}

// Pump only I/O. Simulated time is controlled entirely by the calling test.
fn sync(
    runtime: &mut HeadlessRuntime,
    clients: &mut [&mut MultiplayerClient],
    ready: impl Fn(&MultiplayerHost) -> bool,
) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let report = runtime.advance(Duration::ZERO, |_| panic!("unexpected tick"))?;
        for client in clients.iter_mut() {
            client.poll()?;
        }
        let world = runtime.host().snapshot();
        if report.connected == clients.len()
            && ready(runtime.host())
            && clients
                .iter()
                .all(|c| c.snapshot().is_some_and(|w| w.tick == world.tick))
        {
            let config = QuantizationConfig::default();
            for client in clients {
                assert_eq!(
                    client.snapshot().unwrap().quantize(&config),
                    world.quantize(&config)
                );
            }
            return Ok(());
        }
        assert!(Instant::now() < deadline, "loopback stalled at {report:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn invalid_budgets_are_rejected() {
    let default = TickBudget::default();
    for budget in [
        TickBudget {
            tick_hz: 0,
            ..default
        },
        TickBudget {
            tick_hz: 1001,
            ..default
        },
        TickBudget {
            max_steps: 0,
            ..default
        },
        TickBudget {
            max_steps: 65,
            ..default
        },
        TickBudget {
            max_players: 0,
            ..default
        },
        TickBudget {
            max_players: DEFAULT_MAX_PEERS + 1,
            ..default
        },
    ] {
        assert_eq!(
            budget.validate().unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
    }
}

#[test]
fn fractional_steps_do_not_drift_or_accumulate_unbounded_debt() {
    let budget = TickBudget::default();
    let mut phase = 0;
    let mut total = 0;
    for _ in 0..1000 {
        let (steps, dropped, next) = budget.schedule(Duration::from_millis(1), phase);
        assert_eq!(dropped, 0);
        total += steps;
        phase = next;
    }
    assert_eq!((total, phase), (60, 0));
    let (steps, dropped, phase) = budget.schedule(Duration::MAX, 0);
    assert_eq!(steps, budget.max_steps);
    assert!(dropped > u128::from(u64::MAX));
    assert_eq!(budget.schedule(Duration::ZERO, phase), (0, 0, phase));
}

#[test]
fn loopback_late_join_disconnect_and_new_identity() -> io::Result<()> {
    let mut runtime = runtime(2)?;
    let addr = runtime.host().local_addr()?;
    assert!(addr.ip().is_loopback());
    let mut a = MultiplayerClient::connect(addr, "headless")?;
    sync(&mut runtime, &mut [&mut a], |_| true)?;
    let alice = a.client_id().unwrap();
    a.send_input(Vec3::Z)?;
    a.send_input(Vec3::X)?;
    sync(&mut runtime, &mut [&mut a], |host| {
        host.players()
            .any(|(id, input)| id == alice && input.seq == 2)
    })?;
    assert!(runtime.host().snapshot().entities.is_empty());

    let mut calls = Vec::new();
    let report = runtime.advance(Duration::from_millis(875), |tick| {
        calls.push((tick.number, tick.joined.to_vec()));
        move_players(tick)
    })?;
    assert_eq!(calls, [(1, vec![alice]), (2, vec![])]);
    assert_eq!((report.tick, report.steps, report.dropped_steps), (2, 2, 1));
    assert_eq!(report.joined, [alice]);
    assert_eq!(
        runtime.host().snapshot().entities[&alice].position,
        [1.0, 0.0, 0.0]
    );

    let mut b = MultiplayerClient::connect(addr, "headless")?;
    sync(&mut runtime, &mut [&mut a, &mut b], |_| true)?;
    let bob = b.client_id().unwrap();
    assert_eq!(a.snapshot(), b.snapshot());
    b.send_input(-Vec3::Z)?;
    sync(&mut runtime, &mut [&mut a, &mut b], |host| {
        host.players()
            .any(|(id, input)| id == bob && input.seq == 1)
    })?;
    let report = runtime.advance(STEP / 2, move_players)?;
    assert_eq!((report.tick, report.active), (3, 2));
    assert_eq!(report.joined, [bob]);
    assert_eq!(
        runtime.host().snapshot().entities[&bob].position,
        [0.0, 0.0, -0.5]
    );
    sync(&mut runtime, &mut [&mut a, &mut b], |_| true)?;

    drop(a);
    sync(&mut runtime, &mut [&mut b], |_| true)?;
    let report = runtime.advance(STEP, move_players)?;
    assert_eq!(report.left, [alice]);
    sync(&mut runtime, &mut [&mut b], |_| true)?;
    assert!(!b.snapshot().unwrap().entities.contains_key(&alice));
    assert!(b.snapshot().unwrap().entities.contains_key(&bob));

    let mut again = MultiplayerClient::connect(addr, "headless")?;
    sync(&mut runtime, &mut [&mut b, &mut again], |_| true)?;
    let fresh = again.client_id().unwrap();
    assert_ne!(fresh, alice);
    let report = runtime.advance(STEP, move_players)?;
    assert_eq!(report.joined, [fresh]);
    assert!(report.left.is_empty());
    assert_eq!(
        runtime.host().snapshot().entities[&fresh],
        EntityState::default()
    );
    sync(&mut runtime, &mut [&mut b, &mut again], |_| true)
}

#[test]
fn waiting_peer_takes_vacated_slot_without_displacing_world_entities() -> io::Result<()> {
    let mut runtime = runtime(1)?;
    let addr = runtime.host().local_addr()?;
    let mut first = MultiplayerClient::connect(addr, "headless")?;
    sync(&mut runtime, &mut [&mut first], |_| true)?;
    let old = first.client_id().unwrap();
    runtime.advance(STEP, |tick| {
        tick.entities.insert(u64::MAX, EntityState::default());
        Ok(())
    })?;
    let mut waiting = MultiplayerClient::connect(addr, "headless")?;
    sync(&mut runtime, &mut [&mut first, &mut waiting], |_| true)?;
    let new = waiting.client_id().unwrap();
    let report = runtime.advance(STEP, |tick| {
        assert_eq!(tick.players.keys().copied().collect::<Vec<_>>(), [old]);
        Ok(())
    })?;
    assert_eq!((report.active, report.connected), (1, 2));
    assert!(report.joined.is_empty());
    drop(first);
    sync(&mut runtime, &mut [&mut waiting], |_| true)?;
    let report = runtime.advance(STEP, idle)?;
    assert_eq!(report.left, [old]);
    assert_eq!(report.joined, [new]);
    sync(&mut runtime, &mut [&mut waiting], |_| true)?;
    let entities = &waiting.snapshot().unwrap().entities;
    assert_eq!(
        entities.keys().copied().collect::<Vec<_>>(),
        [new, u64::MAX]
    );
    Ok(())
}

#[test]
fn rejected_batch_preserves_clock_world_and_pending_join() -> io::Result<()> {
    let mut runtime = runtime(1)?;
    let mut client = MultiplayerClient::connect(runtime.host().local_addr()?, "headless")?;
    sync(&mut runtime, &mut [&mut client], |_| true)?;
    let id = client.client_id().unwrap();
    runtime.advance(STEP / 2, idle)?;
    let failure = runtime.advance(STEP + STEP / 2, |tick| {
        if tick.number == 2 {
            return Err(io::Error::other("game rejected second step"));
        }
        move_players(tick)
    });
    assert!(failure.is_err());
    assert!(
        runtime
            .advance(STEP / 2, |tick| {
                tick.entities.remove(&id);
                Ok(())
            })
            .is_err()
    );
    assert!(
        runtime
            .advance(STEP / 2, |tick| {
                tick.entities.get_mut(&id).unwrap().velocity[0] = f32::NAN;
                Ok(())
            })
            .is_err()
    );
    assert_eq!(runtime.host().snapshot(), &WorldSnapshot::new(0));
    let report = runtime.advance(STEP / 2, idle)?;
    assert_eq!(report.tick, 1);
    assert_eq!(report.joined, [id]);
    sync(&mut runtime, &mut [&mut client], |_| true)
}

#[test]
fn tick_overflow_is_rejected_before_game_work() -> io::Result<()> {
    let mut host = MultiplayerHost::bind((Ipv4Addr::LOCALHOST, 0).into(), "overflow")?;
    host.publish(WorldSnapshot::new(u64::MAX - 1))?;
    let mut runtime = HeadlessRuntime::new(host, TickBudget::default())?;
    assert!(
        runtime
            .advance(Duration::from_secs(1), |_| panic!("overflow"))
            .is_err()
    );
    assert_eq!(runtime.host().snapshot().tick, u64::MAX - 1);
    Ok(())
}

#[test]
fn admission_never_replaces_an_existing_entity() -> io::Result<()> {
    let mut runtime = runtime(1)?;
    runtime.advance(STEP, |tick| {
        tick.entities.insert(
            1,
            EntityState {
                flags: 42,
                ..Default::default()
            },
        );
        Ok(())
    })?;
    let mut client = MultiplayerClient::connect(runtime.host().local_addr()?, "headless")?;
    sync(&mut runtime, &mut [&mut client], |_| true)?;
    assert_eq!(client.client_id(), Some(1));
    let error = runtime
        .advance(STEP, |_| panic!("ID collision"))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(runtime.host().snapshot().tick, 1);
    assert_eq!(runtime.host().snapshot().entities[&1].flags, 42);
    drop(client);
    sync(&mut runtime, &mut [], |_| true)?;
    let report = runtime.advance(STEP, idle)?;
    assert_eq!(report.tick, 2);
    assert!(report.joined.is_empty() && report.left.is_empty());
    assert_eq!(runtime.host().snapshot().entities[&1].flags, 42);
    Ok(())
}
