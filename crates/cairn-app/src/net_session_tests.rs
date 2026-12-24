use super::observer::Observer;
use super::*;
use cairn_collab::next_39_inventory_replication::InventoryReplica;

#[test]
fn direct_server_admission_accepts_native_and_disabled_but_rejects_enabled_csharp() -> Result<()> {
    use cairn_scene::scene::ScriptComponent;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = std::env::temp_dir().join(format!(
        "cairn_server_admission_{}_{stamp}",
        std::process::id()
    ));
    std::fs::create_dir(&root)?;
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _scratch = Scratch(root.clone());
    let meta = cairn_tools::ProjectManifest::new("Server admission");
    meta.save(&root)?;
    let entry = root.join(&meta.entry_scene);
    std::fs::create_dir_all(entry.parent().unwrap())?;
    let mut scene = Scene::default_demo();
    let launch = |flag: &str, path: &Path| {
        super::run([
            flag.to_owned(),
            path.to_string_lossy().into_owned(),
            "--port".into(),
            "0".into(),
            "--ticks".into(),
            "1".into(),
        ])
    };
    scene.save(&entry)?;
    launch("--project", &root)?;
    scene.entities[0].script = Some(ScriptComponent {
        name: "NativeController".into(),
        enabled: true,
    });
    scene.save(&entry)?;
    launch("--scene", &entry)?;
    scene.entities[0].script = Some(ScriptComponent {
        name: "cs:MoveProbe".into(),
        enabled: false,
    });
    scene.save(&entry)?;
    launch("--project", &root)?;
    scene.entities[0].script.as_mut().unwrap().enabled = true;
    scene.save(&entry)?;
    for (flag, path) in [("--project", root.as_path()), ("--scene", entry.as_path())] {
        let err = launch(flag, path).expect_err("enabled C# must not start a dedicated host");
        assert!(
            err.to_string()
                .contains("C# gameplay is not implemented for the dedicated server")
        );
    }
    Ok(())
}

#[test]
fn headless_two_tcp_clients_receive_scoped_inventories_voxel_edits_and_interpolated_snapshots()
-> Result<()> {
    let mut h = MultiplayerHost::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), "integration")?;
    h.enable_interest()?;
    h.enable_local_extensions()?;
    let addr = h.local_addr()?;
    let mut a = Observer::connect(addr, "integration")?;
    let mut b = Observer::connect(addr, "integration")?;
    let mut host = HeadlessRuntime::new(h, TickBudget::default())?;
    let mut services = Services::new(NonZeroU64::MIN, 123)?;
    let mut spin = |a: &mut Observer,
                    b: &mut Observer,
                    done: &mut dyn FnMut(&Observer, &Observer) -> bool|
     -> Result<()> {
        let start = Instant::now();
        loop {
            host.advance(Duration::from_millis(17), |_| Ok(()))?;
            services.pump(host.host_mut())?;
            a.poll()?;
            b.poll()?;
            if done(a, b) {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(8),
                "timeout; client welcome {:?}/{:?}; worlds {:?}/{:?}; private inventories {:?}/{:?}; terrain {:?}/{:?}",
                a.wire.client_id(),
                b.wire.client_id(),
                a.wire.snapshot().map(|w| w.tick),
                b.wire.snapshot().map(|w| w.tick),
                a.inventory.as_ref().and_then(InventoryReplica::revision),
                b.inventory.as_ref().and_then(InventoryReplica::revision),
                a.terrain.is_some(),
                b.terrain.is_some()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    spin(&mut a, &mut b, &mut |a, b| {
        a.ready()
            && b.ready()
            && a.wire.snapshot().unwrap().entities.len() == 2
            && b.wire.snapshot().unwrap().entities.len() == 2
    })?;
    let id = a.wire.client_id().unwrap();
    let other = b.wire.client_id().unwrap();
    assert_ne!(id, other);
    let pocket = id * 2;
    let bag = pocket + 1;
    assert!(a.inventory.as_ref().unwrap().get(other * 2).is_none());
    assert!(b.inventory.as_ref().unwrap().get(pocket).is_none());
    assert!(a.wire.snapshot().unwrap().entities.contains_key(&other));
    let cmd = a
        .inventory
        .as_mut()
        .unwrap()
        .prepare_transfer(pocket, bag, 0, 1)
        .map_err(mapped)?;
    a.wire.send_action(SessionAction::InventoryTransfer(cmd))?;
    spin(&mut a, &mut b, &mut |a, _| {
        let i = a.inventory.as_ref().unwrap();
        i.pending().is_none()
            && i.get(bag).is_some_and(|c| {
                c.inventory
                    .slot(0)
                    .ok()
                    .flatten()
                    .is_some_and(|s| s.quantity == 1)
            })
    })?;
    assert!(
        a.inventory
            .as_ref()
            .unwrap()
            .get(pocket)
            .unwrap()
            .inventory
            .slot(0)?
            .is_none()
    );
    let cell = [1, 0, 1];
    let base = base_voxel(123, cell);
    let material = if base == 2 { 3 } else { 2 };
    a.wire
        .send_action(SessionAction::VoxelEdit { cell, material })?;
    spin(&mut a, &mut b, &mut |a, b| {
        [a, b].iter().all(|p| {
            p.terrain
                .as_ref()
                .unwrap()
                .snapshot()
                .edits
                .iter()
                .any(|e| e.position == cell && e.value == material)
        })
    })?;
    a.wire.send_action(SessionAction::VoxelEdit {
        cell,
        material: base,
    })?;
    spin(&mut a, &mut b, &mut |a, b| {
        [a, b]
            .iter()
            .all(|p| p.terrain.as_ref().unwrap().snapshot().edits.is_empty())
    })?;
    assert!(a.wire.render_sample().is_some() && b.wire.render_sample().is_some());
    Ok(())
}
