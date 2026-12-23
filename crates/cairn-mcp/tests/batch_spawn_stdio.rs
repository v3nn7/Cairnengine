use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn call(id: u64, name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    })
}

fn payload(result: &Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

#[test]
fn rejected_batch_preserves_scene_and_ids() {
    let first = json!({"name": "Wall A", "position": [1, 2, 3]});
    let valid = json!({"entities": [first, {"name": "Wall B", "position": [4, 5, 6]}]});
    let requests = [
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "cairn-stdio-test", "version": "1"},
            },
        }),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        call(2, "scene_tree", json!({})),
        call(
            3,
            "batch_spawn",
            json!({"entities": [
                first,
                {"name": "Wall B", "position": [4, 5, 6], "scale": [1, "invalid", 1]},
            ]}),
        ),
        call(4, "scene_tree", json!({})),
        call(5, "batch_spawn", valid.clone()),
        call(6, "scene_reset", json!({})),
        call(7, "batch_spawn", valid),
    ];

    let mut server = Command::new(env!("CARGO_BIN_EXE_cairn-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    for request in requests {
        writeln!(stdin, "{request}").unwrap();
    }
    drop(stdin);

    let output = server.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", output.status);
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 7);
    for (index, reply) in replies.iter().enumerate() {
        assert_eq!(reply["id"], index + 1);
    }

    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "cairn-mcp");
    let rejected = &replies[2]["result"];
    assert_eq!(rejected["isError"], true);
    let error = rejected["content"][0]["text"].as_str().unwrap();
    assert!(error.contains("entities[1].scale"), "{error}");
    assert_eq!(
        payload(&replies[1]["result"]),
        payload(&replies[3]["result"])
    );

    let retried = payload(&replies[4]["result"]);
    assert_eq!(retried["spawned"].as_array().unwrap().len(), 2);
    assert_eq!(retried, payload(&replies[6]["result"]));
}
