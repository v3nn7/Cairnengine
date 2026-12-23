use super::*;

fn log(message: &str) -> Node {
    Node::Log {
        message: message.into(),
        value: None,
        next: None,
    }
}

pub(super) fn fixture() -> VisualGraph {
    let mut script = VisualScript::new();
    script.set_node(0, Node::ConstFloat { value: 2.0 });
    script.set_node(1, Node::ConstFloat { value: 3.0 });
    script.set_node(2, Node::Add { a: 0, b: 1 });
    script.set_node(
        3,
        Node::Log {
            message: "result".into(),
            value: Some(2),
            next: Some(4),
        },
    );
    script.set_node(
        4,
        Node::SetEntityY {
            entity_id: 7,
            y: 0,
            next: None,
        },
    );
    script.set_entry(Some(3));
    VisualGraph::new(script)
}

#[test]
fn reverse_drag_replaces_a_single_socket_and_roundtrips_through_the_runtime() {
    let mut graph = fixture();
    let before = graph.script().clone();
    graph
        .preview(Pin::Node(1), Pin::Socket(2, Port::A))
        .unwrap();
    assert_eq!(graph.script(), &before);
    assert_eq!(graph.revision(), 0);
    graph
        .connect(Pin::Socket(2, Port::A), Pin::Node(1))
        .unwrap();
    graph
        .connect(Pin::Node(2), Pin::Socket(4, Port::Y))
        .unwrap();
    assert_eq!(graph.script().get_node(2), Some(&Node::Add { a: 1, b: 1 }));
    let json = graph.script().to_json().unwrap();
    let loaded = VisualScript::from_json(&json).unwrap();
    assert_eq!(&loaded, graph.script());
    assert_eq!(graph.validation(), &loaded.validate());
    let output = loaded.execute().unwrap();
    assert_eq!(output.logs, ["result: 6"]);
    assert_eq!(output.position_updates[0].entity_id, 7);
    assert_eq!(output.position_updates[0].y, 6.0);
}

#[test]
fn rejects_nonexistent_duplicate_and_wrong_role_pins() {
    use EditError::*;
    let mut graph = fixture();
    let socket = Pin::Socket(3, Port::Value);
    assert_eq!(graph.connect(socket, Pin::Node(2)), Err(AlreadyConnected));
    assert_eq!(graph.connect(socket, Pin::Node(50)), Err(MissingNode(50)));
    assert_eq!(
        graph.connect(Pin::Node(1), Pin::Node(0)),
        Err(IncompatiblePins)
    );
    assert_eq!(
        graph.connect(socket, Pin::Socket(3, Port::Next)),
        Err(IncompatiblePins)
    );
    assert_eq!(
        graph.connect(Pin::Socket(0, Port::Next), Pin::Node(3)),
        Err(UnknownPort(0, Port::Next))
    );
    assert_eq!(graph.disconnect(2, Port::A), Err(Required(2, Port::A)));
    assert_eq!(graph.set_entry(Some(9)), Err(MissingNode(9)));
    assert_eq!(graph.revision(), 0);
}

#[test]
fn rejects_cycles_and_flow_float_mismatches_without_losing_old_edges() {
    let mut graph = fixture();
    let before = graph.script().clone();
    for (id, port, target, cycle) in [
        (2, Port::A, 2, true),
        (4, Port::Next, 3, true),
        (3, Port::Value, 4, false),
        (3, Port::Next, 1, false),
    ] {
        let a = Pin::Socket(id, port);
        let b = Pin::Node(target);
        let err = graph.preview(a, b).unwrap_err();
        assert_eq!(graph.connect(a, b), Err(err.clone()));
        let EditError::Invalid(d) = err else {
            panic!("Expected core diagnostic")
        };
        if cycle {
            assert!(matches!(d.error, VisualScriptError::CycleDetected(_)));
        } else {
            assert!(matches!(d.error, VisualScriptError::TypeMismatch { .. }));
        }
        assert_eq!(d.socket, Some((id, port)));
    }
    assert_eq!(graph.script(), &before);
    assert_eq!(graph.validation(), &before.validate());
    assert_eq!(graph.revision(), 0);
}

#[test]
fn unresolved_branch_can_be_repaired_while_a_disconnected_draft_is_invalid() {
    let mut script = fixture().script().clone();
    script.set_node(
        20,
        Node::Branch {
            condition: 0,
            when_true: 70,
            when_false: 80,
        },
    );
    script.set_node(21, Node::Multiply { a: 20, b: 1 });
    script.set_node(22, Node::Multiply { a: 99, b: 99 });
    let mut graph = VisualGraph::new(script);
    assert!(!graph.validation().node_types.contains_key(&20));
    // Making the branch a flow would invalidate a float consumer on a different node.
    assert!(matches!(
        graph.connect(Pin::Socket(20, Port::WhenTrue), Pin::Node(4)),
        Err(EditError::Invalid(Diagnostic {
            socket: Some((21, Port::A)),
            ..
        }))
    ));
    graph
        .connect(Pin::Socket(20, Port::WhenFalse), Pin::Node(2))
        .unwrap();
    assert_eq!(graph.validation().node_types[&20], Type::Float);
    // First resolved arm determines the expected type, so the other arm gets the error.
    assert!(matches!(
        graph.connect(Pin::Socket(20, Port::WhenTrue), Pin::Node(4)),
        Err(EditError::Invalid(Diagnostic {
            socket: Some((20, Port::WhenFalse)),
            ..
        }))
    ));
    graph
        .connect(Pin::Socket(20, Port::WhenTrue), Pin::Node(0))
        .unwrap();
    graph
        .connect(Pin::Socket(20, Port::Condition), Pin::Node(1))
        .unwrap();
    graph
        .connect(Pin::Socket(21, Port::B), Pin::Node(0))
        .unwrap();
    assert_eq!(graph.validation().diagnostics.len(), 2);
    assert_eq!(graph.script().execute().unwrap().logs, ["result: 5"]);
}

#[test]
fn deletion_is_atomic_and_clears_only_surviving_optional_references() {
    let mut graph = fixture();
    let original = graph.script().clone();
    graph.select(0, Selection::Replace).unwrap();
    assert_eq!(
        graph.delete_selected(),
        Err(EditError::Required(2, Port::A))
    );
    assert_eq!(graph.script(), &original);
    assert_eq!(graph.selection(), [0]);
    graph.select(2, Selection::Add).unwrap();
    graph.select(4, Selection::Add).unwrap();
    graph.delete_selected().unwrap();
    assert_eq!(graph.script().get_node(3), Some(&log("result")));
    assert_eq!(graph.script().entry(), Some(3));
    assert_eq!(graph.position(0), None);
    assert!(graph.selection().is_empty());
    assert!(graph.validation().diagnostics.is_empty());
    graph.select(3, Selection::Replace).unwrap();
    graph.delete_selected().unwrap();
    assert_eq!(graph.script().entry(), None);
    assert_eq!(
        graph.validation().diagnostics[0].error,
        VisualScriptError::MissingEntry
    );
}

#[test]
fn flow_branch_and_next_use_runtime_execution() {
    let mut graph = fixture();
    let id = graph
        .insert(
            Node::Branch {
                condition: 0,
                when_true: 3,
                when_false: 4,
            },
            Vec2::ZERO,
        )
        .unwrap();
    graph.set_entry(Some(id)).unwrap();
    assert_eq!(graph.validation().node_types[&id], Type::Flow);
    graph.disconnect(3, Port::Next).unwrap();
    graph.disconnect(3, Port::Value).unwrap();
    assert_eq!(graph.script().execute().unwrap().logs, ["result"]);
    graph
        .connect(Pin::Node(4), Pin::Socket(3, Port::Next))
        .unwrap();
    graph.replace(0, Node::ConstFloat { value: 0.0 }).unwrap();
    let out = graph.script().execute().unwrap();
    assert!(out.logs.is_empty());
    assert_eq!(out.position_updates[0].y, 0.0);
}

#[test]
fn sparse_ids_and_allocator_exhaustion_never_overwrite_nodes() {
    let mut script = VisualScript::new();
    script.set_node(Id::MAX, log("stay"));
    let mut graph = VisualGraph::new(script.clone());
    assert_eq!(
        graph.insert(log("new"), Vec2::ZERO),
        Err(EditError::IdUnavailable(Id::MAX))
    );
    assert_eq!(
        graph.set_position(Id::MAX, Vec2::new(f32::NAN, 0.0)),
        Err(EditError::InvalidPosition)
    );
    graph.select(Id::MAX, Selection::Replace).unwrap();
    assert!(graph.select(1, Selection::Replace).is_err());
    assert_eq!(graph.selection(), [Id::MAX]);
    assert_eq!(graph.script(), &script);
}
