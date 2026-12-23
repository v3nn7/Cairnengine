//! Run with `cargo run -p cairn-collab -j 1 --example multiplayer_loopback`.
//! One process, one TCP listener, two independent clients and no GUI.

use cairn_collab::multiplayer::{MultiplayerClient, MultiplayerHost};
use cairn_collab::network_sync::{EntityState, QuantizationConfig, WorldSnapshot};
use glam::Vec3;
use std::io;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

fn until(mut ready: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready()? {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

// Sample one input per player per simulation step, regardless of message rate.
// This game chooses one entity per connection and one metre per step.
fn step(host: &mut MultiplayerHost) -> io::Result<()> {
    let previous = host.snapshot();
    let mut next = WorldSnapshot::new(previous.tick + 1);
    for (id, input) in host.players() {
        let mut state: EntityState = previous.entities.get(&id).copied().unwrap_or_default();
        state.position = (state.position_vec3() + input.direction).to_array();
        next.insert(id, state);
    }
    host.publish(next)
}

fn synchronize(
    host: &mut MultiplayerHost,
    clients: &mut [&mut MultiplayerClient],
) -> io::Result<()> {
    until(|| {
        host.poll()?;
        let mut ready = true;
        for client in clients.iter_mut() {
            client.poll()?;
            ready &= client
                .snapshot()
                .is_some_and(|world| world.tick == host.snapshot().tick);
        }
        Ok(ready)
    })?;
    let config = QuantizationConfig::default();
    for client in clients {
        assert_eq!(
            client.snapshot().unwrap().quantize(&config),
            host.snapshot().quantize(&config)
        );
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut host = MultiplayerHost::bind((Ipv4Addr::LOCALHOST, 0).into(), "demo")?;
    let address = host.local_addr()?;
    let mut alice = MultiplayerClient::connect(address, "demo")?;
    synchronize(&mut host, &mut [&mut alice])?;
    let a = alice.client_id().unwrap();
    alice.send_input(Vec3::X)?;
    until(|| {
        host.poll()?;
        Ok(host.players().any(|(id, input)| id == a && input.seq == 1))
    })?;
    step(&mut host)?;
    synchronize(&mut host, &mut [&mut alice])?;

    // Bob joins a world that has already advanced.
    let mut bob = MultiplayerClient::connect(address, "demo")?;
    synchronize(&mut host, &mut [&mut alice, &mut bob])?;
    let b = bob.client_id().unwrap();
    assert_ne!(a, b);
    assert_eq!(alice.snapshot(), bob.snapshot());
    println!("{address} | tick 1: late join synchronized, clients {a} and {b}");

    assert_eq!(
        bob.send_input(Vec3::splat(2.0)).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    alice.send_input(Vec3::Y)?;
    alice.send_input(Vec3::X)?;
    bob.send_input(-Vec3::Z)?;
    until(|| {
        host.poll()?;
        Ok(host.players().any(|(id, input)| id == a && input.seq == 3)
            && host.players().any(|(id, input)| id == b && input.seq == 1))
    })?;
    step(&mut host)?;
    synchronize(&mut host, &mut [&mut alice, &mut bob])?;
    assert_eq!(alice.snapshot(), bob.snapshot());
    assert_eq!(host.snapshot().entities[&a].position, [2.0, 0.0, 0.0]);
    assert_eq!(host.snapshot().entities[&b].position, [0.0, 0.0, -1.0]);
    println!("tick 2: both clients agree on two independent movements");

    // Skip a network poll so both clients need a new baseline.
    step(&mut host)?;
    step(&mut host)?;
    synchronize(&mut host, &mut [&mut alice, &mut bob])?;
    assert_eq!(alice.snapshot(), bob.snapshot());
    println!("tick 4: both replicas caught up after a skipped update");

    drop(alice);
    until(|| {
        host.poll()?;
        Ok(host.players().count() == 1)
    })?;
    step(&mut host)?;
    synchronize(&mut host, &mut [&mut bob])?;
    assert!(!bob.snapshot().unwrap().entities.contains_key(&a));
    assert!(bob.snapshot().unwrap().entities.contains_key(&b));
    println!("tick 5: disconnected player removed from the remaining client");
    Ok(())
}

#[test]
fn two_clients_converge_on_loopback() -> io::Result<()> {
    main()
}
