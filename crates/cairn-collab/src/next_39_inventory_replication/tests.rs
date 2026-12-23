use super::*;
use std::{io, num::NonZeroU64};

const PEER: u64 = 7;
const A: u64 = 11;
const B: u64 = 22;

// A single counter per container keeps these protocol tests independent of
// gameplay. The real callback is Inventory::transfer_slot_to_exact.
fn transfer(a: &mut u32, limit: &u32, b: &mut u32, slot: usize, qty: u32) -> Result<(), ()> {
    if slot != 0 {
        return Err(());
    }
    *a = a.checked_sub(qty).ok_or(())?;
    *b = b.checked_add(qty).filter(|n| n <= limit).ok_or(())?;
    Ok(())
}

fn setup() -> (InventoryHost<u32>, TransferCommand) {
    let mut host = InventoryHost::new(NonZeroU64::MIN);
    let session = host.join(PEER).unwrap();
    let source = host.put(A, 10).unwrap();
    let destination = host.put(B, 1).unwrap();
    host.set_access(PEER, A, Some(Access::Withdraw)).unwrap();
    host.set_access(PEER, B, Some(Access::Deposit)).unwrap();
    (
        host,
        TransferCommand {
            transaction: TransactionId {
                session,
                sequence: 1,
            },
            source,
            destination,
            source_slot: 0,
            quantity: 3,
        },
    )
}

fn frame(host: &mut InventoryHost<u32>, client: u64) -> InventoryUpdate<u32> {
    let mut received = None;
    assert!(
        host.replicate(client, |update| {
            let bytes = serde_json::to_vec(update)?;
            received = Some(serde_json::from_slice(&bytes)?);
            Ok(())
        })
        .unwrap()
    );
    received.unwrap()
}

#[test]
fn ordered_retries_cache_final_outcomes_and_reject_id_reuse() {
    let (mut host, cmd) = setup();
    let run = |host: &mut InventoryHost<_>, cmd| host.execute(PEER, cmd, &10, transfer);
    let mut other = cmd;
    other.transaction.sequence = 0;
    assert_eq!(run(&mut host, other), Err(ProtocolError::InvalidSequence));
    other.transaction.sequence = u64::MAX;
    assert_eq!(run(&mut host, other), Err(ProtocolError::SequenceGap));

    let first = run(&mut host, cmd).unwrap();
    assert!(first.committed());
    let revision = first.receipt.outcome.unwrap();
    assert_eq!(host.get(A), Some((ContainerRef { id: A, revision }, &7)));
    assert_eq!(host.get(B), Some((ContainerRef { id: B, revision }, &4)));
    let duplicate = host
        .execute(PEER, cmd, &(), |_, _, _, _, _| -> Result<(), ()> {
            panic!("replayed gameplay")
        })
        .unwrap();
    assert!(duplicate.replayed && !duplicate.committed());
    assert_eq!(duplicate.receipt, first.receipt);
    other = cmd;
    other.quantity += 1;
    assert_eq!(run(&mut host, other), Err(ProtocolError::IdConflict));

    // Even after the receipt falls out of the window, its ID cannot execute.
    for sequence in 2..=RECEIPT_WINDOW as u64 + 1 {
        other.transaction.sequence = sequence;
        assert_eq!(
            run(&mut host, other).unwrap().receipt.outcome,
            Err(Denial::StaleRevision)
        );
    }
    assert_eq!(run(&mut host, cmd), Err(ProtocolError::Expired));
    assert_eq!(host.get(A).unwrap().1, &7);
    assert_eq!(host.get(B).unwrap().1, &4);
}

#[test]
fn failed_operations_are_atomic_and_rejected_retries_stay_rejected() {
    let (mut host, mut cmd) = setup();
    let rejected = host.execute(PEER, cmd, &2, transfer).unwrap();
    assert_eq!(rejected.receipt.outcome, Err(Denial::InventoryRejected));
    assert_eq!(
        host.execute(PEER, cmd, &99, transfer).unwrap().receipt,
        rejected.receipt
    );
    for (seq, slot, qty, denial) in [
        (2, 0, 0, Denial::InvalidRequest),
        (3, 0, 11, Denial::InventoryRejected),
        (4, u32::MAX, 1, Denial::InventoryRejected),
    ] {
        cmd.transaction.sequence = seq;
        cmd.quantity = qty;
        cmd.source_slot = slot;
        assert_eq!(
            host.execute(PEER, cmd, &99, transfer)
                .unwrap()
                .receipt
                .outcome,
            Err(denial)
        );
    }
    cmd.transaction.sequence = 5;
    let same = TransferCommand {
        destination: cmd.source,
        ..cmd
    };
    assert_eq!(
        host.execute(PEER, same, &99, transfer)
            .unwrap()
            .receipt
            .outcome,
        Err(Denial::InvalidRequest)
    );
    assert_eq!(host.get(A), Some((cmd.source, &10)));
    assert_eq!(host.get(B), Some((cmd.destination, &1)));
}

#[test]
fn session_and_both_directional_grants_are_authoritative() {
    let (mut host, cmd) = setup();
    assert_eq!(host.join(PEER), Err(HostError::AlreadyJoined));
    assert_eq!(
        host.execute(8, cmd, &10, transfer),
        Err(ProtocolError::UnknownPeer)
    );
    let session = host.join(8).unwrap();
    assert_eq!(
        host.execute(8, cmd, &10, transfer),
        Err(ProtocolError::WrongSession)
    );
    let mut next = cmd;
    next.transaction.session = session;
    host.set_access(8, A, Some(Access::View)).unwrap();
    host.set_access(8, B, Some(Access::Both)).unwrap();
    assert_eq!(
        host.execute(8, next, &10, transfer)
            .unwrap()
            .receipt
            .outcome,
        Err(Denial::AccessDenied)
    );
    next.transaction.sequence += 1;
    host.set_access(8, A, Some(Access::Both)).unwrap();
    host.set_access(8, B, Some(Access::Withdraw)).unwrap();
    assert_eq!(
        host.execute(8, next, &10, transfer)
            .unwrap()
            .receipt
            .outcome,
        Err(Denial::AccessDenied)
    );
    host.set_access(8, B, Some(Access::Both)).unwrap();
    assert!(host.execute(8, next, &10, transfer).unwrap().replayed);
    assert!(host.execute(PEER, cmd, &10, transfer).unwrap().committed());
    next.transaction.sequence += 1;
    assert_eq!(
        host.execute(8, next, &10, transfer)
            .unwrap()
            .receipt
            .outcome,
        Err(Denial::StaleRevision)
    );
    assert!(host.disconnect(PEER));
    assert_ne!(host.join(PEER).unwrap(), cmd.transaction.session);
    assert_eq!(
        host.execute(PEER, cmd, &10, transfer),
        Err(ProtocolError::WrongSession)
    );
    assert!(frame(&mut host, PEER).changed.is_empty());
}

#[test]
fn visible_updates_coalesce_under_backpressure_and_revoke_cleanly() {
    let (mut host, cmd) = setup();
    let mut replica = InventoryReplica::new(cmd.transaction.session);
    let full = frame(&mut host, PEER);
    assert_eq!(full.base, UpdateBase::Full);
    replica.apply(full.clone(), |_| true).unwrap();
    let watcher = host.join(8).unwrap();
    host.set_access(8, A, Some(Access::View)).unwrap();
    let mut view = InventoryReplica::new(watcher);
    view.apply(frame(&mut host, 8), |_| true).unwrap();
    assert!(view.get(B).is_none());

    assert!(host.execute(PEER, cmd, &10, transfer).unwrap().committed());
    let blocked = host.replicate(PEER, |_| Err(io::ErrorKind::WouldBlock.into()));
    assert_eq!(blocked.unwrap_err().kind(), io::ErrorKind::WouldBlock);
    host.set_access(PEER, A, Some(Access::View)).unwrap();
    let update = frame(&mut host, PEER);
    assert_eq!(update.base, UpdateBase::Delta(full.revision));
    assert_eq!(update.changed.len(), 2);
    replica.apply(update.clone(), |_| true).unwrap();
    assert_eq!(replica.get(A).unwrap().inventory, 7);
    assert_eq!(replica.get(A).unwrap().access, Access::View);
    assert_eq!(replica.get(B).unwrap().inventory, 4);
    assert_eq!(replica.apply(update, |_| true), Err(ReplicaError::Stale));
    let restricted = frame(&mut host, 8);
    assert_eq!(restricted.changed.len(), 1);
    assert_eq!(restricted.changed[0].reference.id, A);
    view.apply(restricted, |_| true).unwrap();
    host.put(B, 9).unwrap();
    assert!(!host.replicate(8, |_| panic!("hidden change")).unwrap());
    host.set_access(8, A, None).unwrap();
    let removal = frame(&mut host, 8);
    assert_eq!(removal.removed, [A]);
    view.apply(removal, |_| true).unwrap();
    assert_eq!(view.containers().count(), 0);
    assert!(!host.replicate(8, |_| panic!("redundant update")).unwrap());
}

#[test]
fn malformed_frames_and_wrong_bases_do_not_partially_install() {
    let (mut host, cmd) = setup();
    let mut replica = InventoryReplica::new(cmd.transaction.session);
    let full = frame(&mut host, PEER);
    host.execute(PEER, cmd, &10, transfer).unwrap();
    let delta = frame(&mut host, PEER);
    assert_eq!(
        replica.apply(delta.clone(), |_| true),
        Err(ReplicaError::NeedBaseline)
    );
    replica.apply(full.clone(), |_| true).unwrap();
    let mut bad = delta.clone();
    bad.changed[1].inventory = 100;
    assert_eq!(
        replica.apply(bad, |count| *count <= 10),
        Err(ReplicaError::InvalidUpdate)
    );
    let mut bad = delta.clone();
    bad.changed[1].reference.id = A;
    assert_eq!(
        replica.apply(bad, |_| true),
        Err(ReplicaError::InvalidUpdate)
    );
    let mut bad = delta.clone();
    bad.changed[1].reference = cmd.destination;
    assert_eq!(
        replica.apply(bad, |_| true),
        Err(ReplicaError::InvalidUpdate)
    );
    let mut bad = delta.clone();
    bad.removed.push(A);
    assert_eq!(
        replica.apply(bad, |_| true),
        Err(ReplicaError::InvalidUpdate)
    );
    let mut bad = delta.clone();
    bad.session = host.join(8).unwrap();
    assert_eq!(
        replica.apply(bad, |_| true),
        Err(ReplicaError::WrongSession)
    );
    assert_eq!(replica.revision(), Some(full.revision));
    assert_eq!(replica.get(A).unwrap().inventory, 10);
    assert_eq!(replica.get(B).unwrap().inventory, 1);

    // Simulate one missing delta, then explicitly request a full recovery.
    host.remove(B).unwrap();
    assert_eq!(
        replica.apply(frame(&mut host, PEER), |_| true),
        Err(ReplicaError::NeedBaseline)
    );
    host.resync(PEER).unwrap();
    let recovery = frame(&mut host, PEER);
    assert_eq!(recovery.base, UpdateBase::Full);
    replica.apply(recovery, |_| true).unwrap();
    assert_eq!(replica.get(A).unwrap().inventory, 7);
    assert!(replica.get(B).is_none());
}

#[test]
fn deleting_and_reusing_a_container_drops_grants_and_invalidates_old_refs() {
    let (mut host, mut cmd) = setup();
    host.remove(B).unwrap();
    host.put(B, 1).unwrap();
    assert_eq!(
        host.execute(PEER, cmd, &10, transfer)
            .unwrap()
            .receipt
            .outcome,
        Err(Denial::AccessDenied)
    );
    host.set_access(PEER, B, Some(Access::Deposit)).unwrap();
    cmd.transaction.sequence += 1;
    assert_eq!(
        host.execute(PEER, cmd, &10, transfer)
            .unwrap()
            .receipt
            .outcome,
        Err(Denial::StaleRevision)
    );
    assert_eq!(host.get(A).unwrap().1, &10);
}

#[test]
fn commands_reject_identity_or_inventory_fields_and_echo_receipts() {
    let (mut host, cmd) = setup();
    let payload = serde_json::to_vec(&cmd).unwrap();
    assert!(payload.len() < 1024);
    assert_eq!(
        serde_json::from_slice::<TransferCommand>(&payload).unwrap(),
        cmd
    );
    for forged in ["client_id", "inventory", "item_id"] {
        let mut body = serde_json::to_value(cmd).unwrap();
        body[forged] = 42.into();
        assert!(serde_json::from_value::<TransferCommand>(body).is_err());
    }
    let receipt = host.execute(PEER, cmd, &10, transfer).unwrap().receipt;
    let response = serde_json::to_vec(&receipt).unwrap();
    assert_eq!(
        serde_json::from_slice::<Receipt>(&response).unwrap(),
        receipt
    );
}

#[test]
fn baseline_budget_covers_maximum_view_and_oversized_commit_rolls_back() {
    let mut host = InventoryHost::new(NonZeroU64::MAX);
    let session = host.join(PEER).unwrap();
    let largest = "x".repeat(MAX_INVENTORY_BYTES - 2);
    for i in 0..MAX_VISIBLE as u64 {
        let id = u64::MAX - i;
        host.put(id, largest.clone()).unwrap();
        host.set_access(PEER, id, Some(Access::Both)).unwrap();
    }
    host.put(A, String::new()).unwrap();
    assert_eq!(
        host.set_access(PEER, A, Some(Access::View)),
        Err(HostError::VisibilityLimit)
    );
    assert_eq!(host.put(A, largest.clone() + "x"), Err(HostError::TooLarge));
    host.replicate(PEER, |update| {
        assert!(serde_json::to_vec(update)?.len() < 1024 * 1024);
        Ok(())
    })
    .unwrap();
    let source = host.get(u64::MAX).unwrap().0;
    let destination = host.get(u64::MAX - 1).unwrap().0;
    let cmd = TransferCommand {
        transaction: TransactionId {
            session,
            sequence: 1,
        },
        source,
        destination,
        source_slot: 0,
        quantity: 1,
    };
    let result = host
        .execute(PEER, cmd, &(), |a, _, b, _, _| {
            b.push(a.pop().unwrap());
            Ok::<_, ()>(())
        })
        .unwrap();
    assert_eq!(result.receipt.outcome, Err(Denial::TooLarge));
    assert_eq!(host.get(source.id), Some((source, &largest)));
    assert_eq!(host.get(destination.id), Some((destination, &largest)));
}

#[test]
fn pending_intent_survives_new_frames_and_only_matching_receipts_advance() {
    let (mut host, cmd) = setup();
    let mut replica = InventoryReplica::new(cmd.transaction.session);
    assert_eq!(
        replica.prepare_transfer(A, B, 0, 3),
        Err(CommandError::UnknownContainer)
    );
    replica.apply(frame(&mut host, PEER), |_| true).unwrap();
    assert_eq!(replica.prepare_transfer(A, B, 0, 3).unwrap(), cmd);
    assert_eq!(
        replica.prepare_transfer(A, B, 0, 1),
        Err(CommandError::AwaitingReceipt)
    );

    let first = host.execute(PEER, cmd, &10, transfer).unwrap();
    replica.apply(frame(&mut host, PEER), |_| true).unwrap();
    assert_eq!(replica.pending(), Some(cmd));
    let retry = host
        .execute(PEER, replica.pending().unwrap(), &10, transfer)
        .unwrap();
    assert!(retry.replayed && replica.acknowledge(retry.receipt));
    let next = replica.prepare_transfer(A, B, 0, 8).unwrap();
    assert_eq!(next.transaction.sequence, 2);
    assert_eq!(next.source.revision, first.receipt.outcome.unwrap());
    assert!(!replica.acknowledge(first.receipt));
    assert_eq!(replica.pending(), Some(next));
    let rejected = host.execute(PEER, next, &10, transfer).unwrap();
    assert_eq!(rejected.receipt.outcome, Err(Denial::InventoryRejected));
    assert!(replica.acknowledge(rejected.receipt));
    assert!(!replica.acknowledge(rejected.receipt));
    let third = replica.prepare_transfer(A, B, 0, 1).unwrap();
    assert_eq!(third.transaction.sequence, 3);
    let success = host.execute(PEER, third, &10, transfer).unwrap();
    assert!(replica.acknowledge(success.receipt));
    assert_eq!(replica.get(A).unwrap().inventory, 7);
    replica.apply(frame(&mut host, PEER), |_| true).unwrap();
    assert_eq!(replica.get(A).unwrap().inventory, 6);
}

#[test]
fn host_epoch_and_revision_exhaustion_cannot_revalidate_earlier_commands() {
    let (mut host, cmd) = setup();
    let mut restarted = InventoryHost::new(NonZeroU64::new(2).unwrap());
    restarted.join(PEER).unwrap();
    assert_eq!(
        restarted.execute(PEER, cmd, &10, transfer),
        Err(ProtocolError::WrongSession)
    );

    host.revision = u64::MAX;
    let denied = host.execute(PEER, cmd, &10, transfer).unwrap();
    assert_eq!(denied.receipt.outcome, Err(Denial::RevisionExhausted));
    assert_eq!(host.remove(A), Err(HostError::RevisionExhausted));
    assert_eq!(host.put(B, 9), Err(HostError::RevisionExhausted));
    assert_eq!(host.get(A), Some((cmd.source, &10)));
    assert_eq!(host.get(B), Some((cmd.destination, &1)));
}
