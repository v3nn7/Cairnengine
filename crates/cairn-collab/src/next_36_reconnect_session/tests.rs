use super::*;

const GRACE: Duration = Duration::from_secs(10);

fn offline<T>(state: T, now: Instant) -> (ReconnectSessions<T>, SessionGrant) {
    let mut room = ReconnectSessions::new(GRACE);
    let grant = room.join(1, state, now).unwrap();
    assert_eq!(room.disconnect(1, now), Some(1));
    (room, grant)
}

#[test]
fn a_new_socket_recovers_the_same_player_and_host_owned_state() {
    struct Avatar {
        hp: u32,
    }
    let now = Instant::now();
    let mut room = ReconnectSessions::new(GRACE);
    let initial = room.join(7, Avatar { hp: 100 }, now).unwrap();
    room.state_mut(7).unwrap().hp -= 4;
    assert_eq!(
        room.prepare_resume(8, &initial.ticket, now).unwrap_err(),
        SessionError::Denied
    );
    let lost = now + GRACE;
    assert_eq!(room.disconnect(7, lost), Some(7));
    assert!(room.state_mut(7).is_none());
    assert!(room.live_state(7).is_none());
    let t = lost + GRACE - Duration::from_nanos(1);
    let pending = room.prepare_resume(9, &initial.ticket, t).unwrap();
    let fresh = pending.grant().ticket.clone();
    assert!(!initial.ticket.matches(&fresh));
    assert!(room.client_id(9).is_none());
    assert_eq!(room.confirm_resume(9, pending, &fresh, t), Ok(7));
    assert_eq!(room.disconnect(7, t), None);
    assert!(room.state_mut(7).is_none());
    assert_eq!(room.client_id(9), Some(7));
    assert_eq!(room.state_mut(9).unwrap().hp, 96);
    assert_eq!(room.live_state(7).unwrap().hp, 96);
    assert!(room.live_state(9).is_none());
    assert_eq!(room.expire(t + GRACE), 0);
    room.disconnect(9, t + GRACE);
    assert_eq!(
        room.prepare_resume(10, &initial.ticket, t + GRACE)
            .unwrap_err(),
        SessionError::Denied
    );
    assert!(room.prepare_resume(11, &fresh, t + GRACE).is_ok());
}

#[test]
fn handles_invalid_sockets_and_credentials_without_overwriting_others() {
    let now = Instant::now();
    let (mut room, grant) = offline(17, now);
    let (mut other, foreign) = offline(19, now);
    assert_eq!(
        room.join(0, 0, now).unwrap_err(),
        SessionError::InvalidConnection
    );
    assert_eq!(
        room.join(1, 0, now).unwrap_err(),
        SessionError::InvalidConnection
    );
    let active = room.join(2, 44, now).unwrap();
    assert_eq!(
        room.prepare_resume(2, &grant.ticket, now).unwrap_err(),
        SessionError::InvalidConnection
    );
    let mut changed = *grant.ticket.for_wire();
    changed[31] ^= 1;
    for wrong in [
        foreign.ticket,
        active.ticket,
        ResumeTicket::from_wire(changed),
        ResumeTicket::from_wire([0; 32]),
    ] {
        assert_eq!(
            room.prepare_resume(3, &wrong, now).unwrap_err(),
            SessionError::Denied
        );
    }
    assert_eq!(
        other.prepare_resume(3, &grant.ticket, now).unwrap_err(),
        SessionError::Denied
    );
    let pending = room.prepare_resume(3, &grant.ticket, now).unwrap();
    let fresh = pending.grant().ticket.clone();
    assert_eq!(
        other.confirm_resume(3, pending, &fresh, now),
        Err(SessionError::Denied)
    );
    assert_eq!(room.state_mut(2).copied(), Some(44));
    assert_eq!(room.revoke(1), Some(17));
    assert_eq!(other.revoke(1), Some(19));
}

#[test]
fn no_replay_after_a_racing_offer_even_if_the_winner_disconnects_again() {
    let t = Instant::now();
    let (mut room, initial) = offline(42, t);
    let first = room.prepare_resume(2, &initial.ticket, t).unwrap();
    let second = room.prepare_resume(3, &initial.ticket, t).unwrap();
    let receipt = first.grant().ticket.clone();
    let stale = second.grant().ticket.clone();
    assert_eq!(room.confirm_resume(2, first, &receipt, t), Ok(1));
    assert_eq!(room.disconnect(2, t), Some(1));
    assert_eq!(
        room.confirm_resume(3, second, &stale, t),
        Err(SessionError::Denied)
    );
    assert_eq!(
        room.prepare_resume(4, &stale, t).unwrap_err(),
        SessionError::Denied
    );
    assert!(room.prepare_resume(5, &receipt, t).is_ok());
}

#[test]
fn socket_receipt_and_revocation_are_checked_before_activation() {
    let t = Instant::now();
    let (mut room, grant) = offline(42, t);
    let first = room.prepare_resume(2, &grant.ticket, t).unwrap();
    let proof = first.grant().ticket.clone();
    assert_eq!(
        room.confirm_resume(3, first, &proof, t),
        Err(SessionError::Denied)
    );
    let second = room.prepare_resume(4, &grant.ticket, t).unwrap();
    assert_eq!(
        room.confirm_resume(4, second, &proof, t),
        Err(SessionError::Denied)
    );
    let last = room.prepare_resume(5, &grant.ticket, t).unwrap();
    let receipt = last.grant().ticket.clone();
    assert_eq!(room.revoke(1), Some(42));
    assert_eq!(
        room.confirm_resume(5, last, &receipt, t),
        Err(SessionError::Denied)
    );
    assert_eq!(
        room.prepare_resume(6, &grant.ticket, t).unwrap_err(),
        SessionError::Denied
    );
}

#[test]
fn neither_repeated_loss_nor_pending_offers_move_the_deadline() {
    let t = Instant::now();
    let state = std::rc::Rc::new(());
    let weak = std::rc::Rc::downgrade(&state);
    let (mut room, grant) = offline(state, t);
    let end = t + GRACE;
    let before = end - Duration::from_nanos(1);
    assert_eq!(room.disconnect(1, before), None);
    let pending = room.prepare_resume(2, &grant.ticket, before).unwrap();
    let proof = pending.grant().ticket.clone();
    assert!(weak.upgrade().is_some());
    assert_eq!(
        room.confirm_resume(2, pending, &proof, end),
        Err(SessionError::Denied)
    );
    assert!(weak.upgrade().is_none());
    assert_eq!(
        room.prepare_resume(3, &grant.ticket, end).unwrap_err(),
        SessionError::Denied
    );
}

#[test]
fn capacity_counts_reservations_and_reclaims_them_without_an_idle_poll() {
    let t = Instant::now();
    let (mut room, grant) = offline((), t);
    for id in 2..=DEFAULT_MAX_PEERS as u64 {
        room.join(id, (), t).unwrap();
    }
    let next = DEFAULT_MAX_PEERS as u64 + 1;
    assert_eq!(room.join(next, (), t).unwrap_err(), SessionError::Full);
    let offer = room.prepare_resume(next + 1, &grant.ticket, t).unwrap();
    let receipt = offer.grant().ticket.clone();
    assert_eq!(room.confirm_resume(next + 1, offer, &receipt, t), Ok(1));
    assert_eq!(room.disconnect(next + 1, t), Some(1));
    assert!(room.join(next + 2, (), t + GRACE).is_ok());
    assert_eq!(room.expire(t + GRACE), 0);
    assert_eq!(room.client_id(2), Some(2));
}

#[test]
fn zero_grace_releases_immediately_and_debug_never_formats_the_secret() {
    let t = Instant::now();
    let mut room = ReconnectSessions::new(Duration::ZERO);
    let grant = room.join(5, (), t).unwrap();
    assert_eq!(format!("{:?}", grant.ticket), "ResumeTicket([redacted])");
    assert_eq!(room.disconnect(5, t), Some(5));
    assert!(room.revoke(5).is_none());
    assert_eq!(
        room.prepare_resume(6, &grant.ticket, t).unwrap_err(),
        SessionError::Denied
    );
}

#[test]
fn retry_is_serial_exponential_bounded_and_expires_even_mid_attempt() {
    let t = Instant::now();
    let (_, grant) = offline((), t);
    let mut client = Reconnect::new(grant, GRACE, t);
    for ms in [0, 100, 300, 700, 1500, 3100, 5100, 7100, 9100] {
        let due = t + Duration::from_millis(ms);
        if ms > 0 {
            assert!(
                client
                    .poll(due - Duration::from_nanos(1))
                    .unwrap()
                    .is_none()
            );
        }
        assert!(client.poll(due).unwrap().is_some());
        assert!(client.poll(due).unwrap().is_none());
        if ms != 9100 {
            client.disconnected(due).unwrap();
        }
    }
    assert_eq!(client.poll(t + GRACE).unwrap_err(), SessionError::Denied);
}

#[test]
fn lost_receipt_or_lost_welcome_both_recover_without_a_fresh_join() {
    for (receipt_arrived, silent_close) in [(false, false), (false, true), (true, false)] {
        let t = Instant::now();
        let (mut room, grant) = offline(73, t);
        let mut client = Reconnect::new(grant, GRACE, t);
        let ticket = client.poll(t).unwrap().unwrap();
        let pending = room.prepare_resume(2, ticket, t).unwrap();
        let receipt = client.acknowledge(pending.grant().clone(), t).unwrap();
        if receipt_arrived {
            let id = room.confirm_resume(2, pending, receipt, t).unwrap();
            assert_eq!(room.disconnect(2, t), Some(id));
        } else {
            drop(pending);
        }
        client.disconnected(t).unwrap();
        let mut retry = t + Duration::from_millis(100);
        let attempt = room.prepare_resume(3, client.poll(retry).unwrap().unwrap(), retry);
        let (socket, pending) = if receipt_arrived {
            (3, attempt.unwrap())
        } else {
            assert_eq!(attempt.unwrap_err(), SessionError::Denied);
            if silent_close {
                client.disconnected(retry).unwrap();
            } else {
                client.rejected(retry).unwrap();
            }
            retry += Duration::from_millis(200);
            (
                4,
                room.prepare_resume(4, client.poll(retry).unwrap().unwrap(), retry)
                    .unwrap(),
            )
        };
        let proof = client.acknowledge(pending.grant().clone(), retry).unwrap();
        let id = room.confirm_resume(socket, pending, proof, retry).unwrap();
        let grant = client.finish(id, retry).unwrap();
        assert_eq!(grant.client_id, 1);
        assert_eq!(room.state_mut(socket).copied(), Some(73));
    }
}

#[test]
fn client_does_not_accept_another_identity_or_an_unsolicited_welcome() {
    let t = Instant::now();
    let (mut room, grant) = offline((), t);
    let mut client = Reconnect::new(grant.clone(), GRACE, t);
    let other = room.join(2, (), t).unwrap();
    assert!(client.poll(t).unwrap().is_some());
    assert_eq!(
        client.acknowledge(other, t).unwrap_err(),
        SessionError::Denied
    );
    assert_eq!(client.finish(1, t).unwrap_err(), SessionError::Denied);
    let mut client = Reconnect::new(grant, GRACE, t);
    assert!(client.poll(t).unwrap().is_some());
    assert_eq!(client.rejected(t), Err(SessionError::Denied));
}

#[test]
fn idle_sweep_drops_only_expired_reservations() {
    let start = Instant::now();
    let (mut room, grant) = offline("early", start);
    let later = start + Duration::from_secs(1);
    let other = room.join(2, "later", later).unwrap();
    room.join(3, "still here", later).unwrap();
    room.disconnect(2, later);
    let end = start + GRACE;
    assert_eq!(room.expire(end), 1);
    assert_eq!(
        room.prepare_resume(4, &grant.ticket, end).unwrap_err(),
        SessionError::Denied
    );
    assert!(room.prepare_resume(5, &other.ticket, end).is_ok());
    assert_eq!(room.expire(later + GRACE), 1);
    assert_eq!(room.live_state(3).copied(), Some("still here"));
}

#[test]
fn private_ticket_exchange_round_trips_on_loopback() -> std::io::Result<()> {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};

    // Exercise real wire bytes locally, independently of the versioned JSON codec.
    fn transfer(
        from: &mut TcpStream,
        to: &mut TcpStream,
        ticket: &ResumeTicket,
    ) -> std::io::Result<ResumeTicket> {
        from.write_all(ticket.for_wire())?;
        let mut frame = [0; 32];
        to.read_exact(&mut frame)?;
        Ok(ResumeTicket::from_wire(frame))
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let timeout = Duration::from_secs(2);
    let mut client = TcpStream::connect_timeout(&listener.local_addr()?, timeout)?;
    let (mut server, peer) = listener.accept()?;
    assert_eq!(peer, client.local_addr()?);
    for socket in [&server, &client] {
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
    }
    let t = Instant::now();
    let (mut room, initial) = offline("saved", t);
    let mut recovery = Reconnect::new(initial, GRACE, t);
    let request = transfer(&mut client, &mut server, recovery.poll(t).unwrap().unwrap())?;
    let pending = room.prepare_resume(2, &request, t).unwrap();
    let offer = SessionGrant {
        client_id: pending.grant().client_id,
        ticket: transfer(&mut server, &mut client, &pending.grant().ticket)?,
    };
    let ack = recovery.acknowledge(offer, t).unwrap();
    let proof = transfer(&mut client, &mut server, ack)?;
    let id = room.confirm_resume(2, pending, &proof, t).unwrap();
    assert_eq!(recovery.finish(id, t).unwrap().client_id, 1);
    assert_eq!(room.state_mut(2).copied(), Some("saved"));
    Ok(())
}
