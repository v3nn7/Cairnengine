//! Standalone rustc --test root. Keep this outside the crate's module tree.
//! Reuse cached collab types and the actual gameplay and framing code.
#![cfg(test)]
#![allow(dead_code)]
use cairn_collab::{collab_server, network_sync};
#[rustfmt::skip]
#[path = "mod.rs"]
pub mod next_39_inventory_replication;
#[rustfmt::skip]
#[path = "../../../cairn-gameplay/src/inventory.rs"]
mod inventory;
#[rustfmt::skip]
#[path = "../multiplayer/transport.rs"]
mod transport;

#[test]
fn real_gameplay_transfer_uses_ordered_transport_and_preserves_metadata() {
    use inventory::{Inventory, ItemDef, ItemRegistry, ItemStack};
    use next_39_inventory_replication::*;
    use std::num::NonZeroU64;
    let mut registry = ItemRegistry::new();
    registry
        .register(ItemDef::new("seed", "Seed", 5).with_weight(1.0))
        .unwrap();
    let mut bag = Inventory::new(3);
    let seeds = ItemStack::new("seed", 5).with_metadata("variant", "blue");
    bag.set_slot(&registry, 2, Some(seeds.clone())).unwrap();
    let mut chest = Inventory::with_max_weight(3, 8.0);
    chest
        .set_slot(
            &registry,
            0,
            Some(ItemStack::new("seed", 4).with_metadata("variant", "blue")),
        )
        .unwrap();
    chest
        .set_slot(
            &registry,
            1,
            Some(ItemStack::new("seed", 1).with_metadata("variant", "red")),
        )
        .unwrap();
    let mut host = InventoryHost::new(NonZeroU64::MIN);
    let session = host.join(1).unwrap();
    let source = host.put(10, bag.clone()).unwrap();
    let destination = host.put(20, chest.clone()).unwrap();
    host.set_access(1, 10, Some(Access::Withdraw)).unwrap();
    host.set_access(1, 20, Some(Access::Deposit)).unwrap();
    let mut replica = InventoryReplica::<Inventory>::new(session);
    let mut send = |f: &InventoryUpdate<&Inventory>| {
        let bytes = transport::encode(f, transport::SERVER_LIMIT)?;
        let frame = serde_json::from_slice::<InventoryUpdate<Inventory>>(
            bytes.strip_suffix(b"\n").unwrap(),
        )?;
        replica
            .apply(frame, |i| i.total_weight(&registry).is_ok())
            .unwrap();
        Ok(())
    };
    assert!(host.replicate(1, &mut send).unwrap());
    let mut cmd = TransferCommand {
        transaction: TransactionId {
            session,
            sequence: 1,
        },
        source,
        destination,
        source_slot: 2,
        quantity: 4,
    };
    let rejected = host
        .execute(1, cmd, &registry, Inventory::transfer_slot_to_exact)
        .unwrap();
    assert_eq!(rejected.receipt.outcome, Err(Denial::InventoryRejected));
    assert_eq!(host.get(10), Some((source, &bag)));
    assert_eq!(host.get(20), Some((destination, &chest)));
    cmd.transaction.sequence += 1;
    cmd.quantity = 3;
    let request = transport::encode(&cmd, transport::CLIENT_LIMIT).unwrap();
    let decoded = serde_json::from_slice(&request).unwrap();
    let committed = host
        .execute(1, decoded, &registry, Inventory::transfer_slot_to_exact)
        .unwrap();
    assert!(committed.committed());
    assert!(
        host.execute(1, cmd, &registry, Inventory::transfer_slot_to_exact)
            .unwrap()
            .replayed
    );
    assert!(host.replicate(1, &mut send).unwrap());
    assert!(!host.replicate(1, &mut send).unwrap());
    assert_eq!(
        replica
            .get(10)
            .unwrap()
            .inventory
            .slot(2)
            .unwrap()
            .unwrap()
            .quantity,
        2
    );
    let result = &replica.get(20).unwrap().inventory;
    assert_eq!(result.slot(0).unwrap(), Some(&seeds));
    assert_eq!(result.slot(1).unwrap(), chest.slot(1).unwrap());
    assert_eq!(result.slot(2).unwrap().unwrap().metadata, seeds.metadata);
    assert_eq!(result.total_weight(&registry).unwrap(), 8.0);
    assert_eq!(result, host.get(20).unwrap().1);
}
