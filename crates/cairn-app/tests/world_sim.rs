use std::{path::Path, process::Command};
#[test]
fn actual_player_simulates_world_and_voxel_collision() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/world_sim.json");
    let out = Command::new(env!("CARGO_BIN_EXE_cairn-app"))
        .args(["--world-sim"])
        .arg(fixture)
        .args(["--simulate", "180", "--report-bodies"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(report["published_chunks"].as_u64().unwrap() > 0);
    assert!(report["collision_boxes"].as_u64().unwrap() > 0);
    assert!(report["nav_chunks"].as_u64().unwrap() > 0);
    let pois = report["poi_instances"].as_array().unwrap();
    assert!(!pois.is_empty() && pois.iter().all(|poi| poi["prefab_id"] == 77));
    let roots: std::collections::BTreeSet<_> = pois
        .iter()
        .map(|poi| poi["root"].as_u64().unwrap())
        .collect();
    assert_eq!(roots.len(), pois.len());
    assert_eq!(report["poi_count"].as_u64().unwrap() as usize, roots.len());
    assert_eq!(report["nav_route"]["current"], true);
    assert_eq!(report["character"]["grounded"], true);
    assert!(report["water"]["volume_m3"].is_number());
    let start = report["bodies"][0]["start"][1].as_f64().unwrap();
    let end = report["bodies"][0]["position"][1].as_f64().unwrap();
    assert!(
        (start - end - 1.75).abs() < 0.1,
        "body did not rest on voxel surface: {report}"
    );
}

#[test]
fn actual_player_keeps_half_cell_positions_beyond_the_float_mantissa() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/world_distant.json");
    let out = Command::new(env!("CARGO_BIN_EXE_cairn-app"))
        .arg("--world-sim")
        .arg(fixture)
        .args(["--simulate", "90", "--report-bodies"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let body = &r["bodies"][0];
    assert_eq!(body["position"][0], 100000003.5);
    assert_eq!(body["position"][2], -99999970.5);
    let y = body["position"][1].as_f64().unwrap();
    let start = body["start"][1].as_f64().unwrap();
    assert!(
        (start - y - 1.75).abs() < 0.1,
        "body did not reach streamed ground: {r}"
    );
}

#[test]
fn authored_pieces_hold_identity_and_report_loss_of_support() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/world_construction.json");
    let out = Command::new(env!("CARGO_BIN_EXE_cairn-app"))
        .arg("--world-sim")
        .arg(fixture)
        .args(["--simulate", "30"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let changes = &r["construction"];
    let log = changes["transactions"].as_array().unwrap();
    assert_eq!(log.len(), 5);
    assert_eq!(r["revision"], 5);
    assert_eq!(log[2]["action"], "replace");
    assert_eq!(log[2]["id"], 18);
    assert_eq!(log[2]["changed"], 2);
    assert_eq!(log[3]["lost_support_clusters"], 1);
    assert_eq!(log[3]["unsupported_cells"], 3);
    assert_eq!(log[3]["changed"], 6);
    assert_eq!(log[4]["changed"], 3); // the unsupported upper piece was not automatically destroyed
    assert!(changes["active"].as_array().unwrap().is_empty());
}
