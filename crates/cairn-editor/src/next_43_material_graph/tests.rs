use super::*;
use cairn_scene::MeshKind;
use rimgui::{Cond, Context, WindowFlags, build_builtin_font_atlas};

fn cube() -> Entity {
    Entity::new(
        13,
        "Copper\n@fragment fn injected() {}",
        Default::default(),
        MeshKind::Cube,
    )
}

fn output(albedo: Option<NodeId>, roughness: Option<NodeId>) -> Node {
    Node::Output {
        albedo,
        roughness,
        metallic: None,
        ao: None,
    }
}

#[test]
fn default_channels_and_complete_fragment_validate() {
    let mut graph = MaterialGraph::new();
    graph.add_node(output(None, None));
    let p = compile(&graph).unwrap();
    assert_eq!(p.preview(), PbrMaterialOutput::default());
    let fragment = format!(
        "{}\n@fragment fn fs_preview() -> @location(0) vec4<f32> {{
            let p = cairn_graph_eval();
            return p.albedo * vec4<f32>(p.roughness, p.metallic, p.ao, 1.0);
        }}",
        p.wgsl()
    );
    cairn_render::validate_wgsl_source(&fragment, "test material fragment").unwrap();
}

#[test]
fn typed_dag_broadcasts_once_and_matches_scene() {
    let mut graph = MaterialGraph::new();
    let a = graph.add_node(Node::Color {
        rgba: [1.0, 0.0, 0.5, 1.0],
    });
    let b = graph.add_node(Node::Constant { value: 0.25 });
    let scaled = graph.add_node(Node::Multiply { a, b });
    let r = graph.add_node(Node::Add { a: b, b });
    let blend = graph.add_node(Node::Lerp { a, b: scaled, t: r });
    graph.add_node(Node::Output {
        albedo: Some(blend),
        roughness: Some(r),
        metallic: Some(b),
        ao: None,
    });
    let compiled = compile(&graph).unwrap();
    assert_eq!(compiled.preview(), graph.evaluate().unwrap());
    assert_eq!(compiled.preview().albedo, [0.625, 0.0, 0.3125, 0.625]);
    assert_eq!(compiled.output_type(scaled), Some(PortType::Rgba));
    assert_eq!(compiled.output_type(r), Some(PortType::Scalar));
    assert_eq!(compiled.output_type(blend), Some(PortType::Rgba));
    assert_eq!(compiled.output_type(graph.output_node().unwrap()), None);
    let wgsl = compiled.wgsl();
    assert_eq!(wgsl.matches("let n1 =").count(), 1);
    assert!(wgsl.contains("n0 * vec4<f32>(n1)"));
    assert!(wgsl.contains("clamp(n3, 0.0, 1.0)"));
    assert_eq!(wgsl, compile(&graph).unwrap().wgsl());
}

#[test]
fn clamps_factor_and_surface_preserves_small_and_negative_literals() {
    let mut g = MaterialGraph::new();
    let a = g.add_node(Node::Constant { value: -2.0 });
    let b = g.add_node(Node::Constant { value: 1.25e-8 });
    let t = g.add_node(Node::Constant { value: 3.0 });
    let x = g.add_node(Node::Lerp { a, b, t });
    g.add_node(Node::Output {
        albedo: None,
        roughness: Some(x),
        metallic: Some(t),
        ao: Some(a),
    });
    let p = compile(&g).unwrap();
    assert_eq!(p.preview(), g.evaluate().unwrap());
    assert_eq!((p.preview().metallic, p.preview().ao), (1.0, 0.0));
    assert!(p.wgsl().contains("1.25e-8f"));
}

#[test]
fn unknown_references_cycles_and_output_as_source_are_rejected() {
    let mut g = MaterialGraph::new();
    assert!(compile(&g).is_err());
    let a = g.add_node(Node::Constant { value: 0.5 });
    let sink = g.add_node(output(None, Some(99)));
    assert!(compile(&g).is_err());
    g.set_node(sink, output(None, Some(a)));
    let b = g.add_node(Node::Add { a, b: a });
    g.set_node(a, Node::Multiply { a: b, b });
    assert!(compile(&g).unwrap_err().to_string().contains("cycle"));
    g.set_node(a, Node::Multiply { a: sink, b: sink });
    assert!(compile(&g).is_err());
    g.set_output_node(b);
    assert!(compile(&g).is_err());
}

#[test]
fn invalid_wires_and_shared_downstream_type_changes_are_atomic() {
    let mut editor = Editor::new(&cube()).unwrap();
    let sink = editor.graph.output_node().unwrap();
    let sum = editor.add(Node::Add { a: 1, b: 2 }).unwrap();
    editor.wire(sink, Input::Roughness, Some(sum)).unwrap();
    editor.wire(sink, Input::Ao, Some(sum)).unwrap();
    let before = editor.compiled.wgsl().to_owned();
    for (dst, port, src) in [
        (sum, Input::A, Some(0)), // would turn both scalar consumers into RGBA
        (sum, Input::B, Some(sum)),
        (sum, Input::A, None),
        (sum, Input::T, Some(2)),
        (sink, Input::Metallic, Some(0)),
        (sink, Input::Albedo, Some(2)),
        (sink, Input::Albedo, Some(sink)),
        (sink, Input::Roughness, Some(700)),
        (999, Input::A, Some(2)),
    ] {
        assert!(editor.wire(dst, port, src).is_err());
        assert_eq!(editor.compiled.wgsl(), before);
        assert_eq!(editor.graph.evaluate().unwrap(), editor.compiled.preview());
    }
    assert!(editor.add(Node::Lerp { a: 1, b: 2, t: 0 }).is_err());
    assert!(editor.remove(sum).is_err());
    assert!(editor.remove(sink).is_err());
    assert!(editor.add(output(None, None)).is_err());
    assert_eq!(editor.compiled.wgsl(), before);
    assert_eq!(Input::A.source(editor.graph.node(sum).unwrap()), Some(1));
}

#[test]
fn non_finite_parameters_and_intermediate_overflow_never_reach_wgsl() {
    let mut e = Editor::new(&cube()).unwrap();
    let old = e.compiled.wgsl().to_owned();
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(e.set_parameter(2, Node::Constant { value }).is_err());
        assert!(
            e.set_parameter(
                0,
                Node::Color {
                    rgba: [0.0, value, 0.3, 1.0]
                }
            )
            .is_err()
        );
    }
    let n = e.add(Node::Constant { value: 1.0e30 }).unwrap();
    assert!(e.add(Node::Multiply { a: n, b: n }).is_err());
    assert_eq!(e.compiled.wgsl(), old);
}

#[test]
fn overly_large_or_deep_inputs_stop_before_scene_recursion() {
    let mut g = MaterialGraph::new();
    let first = g.add_node(Node::Constant { value: 0.5 });
    let mut a = first;
    for _ in 0..35 {
        a = g.add_node(Node::Add { a, b: first });
    }
    g.add_node(output(None, Some(a)));
    assert!(compile(&g).unwrap_err().to_string().contains("levels"));
    for _ in 0..compiler::MAX_NODES {
        g.add_node(Node::Constant { value: 0.0 });
    }
    assert!(compile(&g).unwrap_err().to_string().contains("limit"));
}

#[test]
fn reset_rewire_and_reopen_preserve_detached_nodes_without_emitting_them() {
    let mut e = Editor::new(&cube()).unwrap();
    let sink = e.graph.output_node().unwrap();
    e.wire(sink, Input::Ao, None).unwrap();
    assert_eq!(e.compiled.preview().ao, PbrMaterialOutput::default().ao);
    assert!(!e.compiled.wgsl().contains("let n3 ="));
    assert!(Editor::from_graph(&cube(), e.graph.clone(), &[]).is_err());
    let bytes = serde_json::to_vec(&(e.graph(), e.node_ids())).unwrap();
    let (graph, ids): (MaterialGraph, Vec<NodeId>) = serde_json::from_slice(&bytes).unwrap();
    let mut reopened = Editor::from_graph(&cube(), graph, &ids).unwrap();
    reopened.remove(3).unwrap();
    let added = reopened.add(Node::Constant { value: 0.15 }).unwrap();
    reopened.wire(sink, Input::Ao, Some(added)).unwrap();
    assert_eq!(reopened.compiled().preview().ao, 0.15);
}

#[test]
fn applies_only_to_the_bound_builtin_mesh_and_only_when_changed() {
    let mut target = cube();
    target.normal_map = true;
    let mut editor = Editor::new(&target).unwrap();
    assert!(!editor.apply_to(&mut target));
    assert!(!editor.compiled.wgsl().contains("injected"));
    editor
        .set_parameter(
            0,
            Node::Color {
                rgba: [0.1, 0.3, 0.6, 0.2],
            },
        )
        .unwrap();
    editor
        .set_parameter(1, Node::Constant { value: -0.4 })
        .unwrap();
    assert!(editor.would_change(&target));
    let mut other = target.clone();
    other.id += 1;
    assert!(!editor.apply_to(&mut other));
    other.id = target.id;
    other.mesh_path = Some("mesh.glb".into());
    assert!(Editor::new(&other).is_err());
    assert!(!editor.apply_to(&mut other));
    other.mesh_path = None;
    other.has_mesh_renderer = false;
    assert!(!editor.apply_to(&mut other));
    assert!(editor.apply_to(&mut target));
    assert_eq!(target.color, [0.1, 0.3, 0.6]);
    assert_eq!(target.roughness, 0.0);
    assert!(target.normal_map);
    assert!(!editor.apply_to(&mut target));
    editor
        .set_parameter(
            0,
            Node::Color {
                rgba: [0.1, 0.3, 0.6, 0.9],
            },
        )
        .unwrap();
    assert!(!editor.would_change(&target));
}

#[test]
fn panel_draws_compiled_graph_and_code_without_mutating_the_scene() {
    let target = cube();
    let before = entity_channels(&target);
    let mut editor = Editor::new(&target).unwrap();
    let mut ctx = Context::new();
    let _atlas = build_builtin_font_atlas(&mut ctx.fonts, 1);
    for (w, code) in [(840.0, false), (840.0, true), (390.0, false)] {
        ctx.io.display_size = Vec2::new(w, 640.0);
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(ctx.io.display_size, Cond::ALWAYS);
        assert!(ctx.begin_ex("Material Graph", None, WindowFlags::NONE));
        editor.show_code = code;
        assert!(!editor.show(&mut ctx));
        ctx.end();
        let frame = ctx.render();
        assert!(frame.valid && !frame.indices.is_empty());
        assert!(
            frame
                .vertices
                .iter()
                .all(|v| v.pos.iter().all(|n| n.is_finite()))
        );
    }
    assert_eq!(before, entity_channels(&target));
}

#[test]
fn canvas_mouse_events_rewire_reset_and_reject_wrong_type() {
    use rimgui::MouseButton;
    let mut editor = Editor::new(&cube()).unwrap();
    let mut ctx = Context::new();
    let _atlas = build_builtin_font_atlas(&mut ctx.fonts, 1);
    ctx.io.display_size = Vec2::new(800.0, 480.0);
    let mut frame = |editor: &mut Editor, event: Option<(Vec2, bool)>| {
        if let Some((mouse, down)) = event {
            ctx.add_mouse_pos_event(mouse.x, mouse.y);
            ctx.add_mouse_button_event(MouseButton::Left, down);
        }
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(ctx.io.display_size, Cond::ALWAYS);
        ctx.begin_ex("Wiring", None, WindowFlags::NONE);
        let origin = ctx.get_cursor_screen_pos();
        editor.canvas(&mut ctx, Vec2::new(740.0, 400.0));
        ctx.end();
        let _ = ctx.render();
        origin
    };
    let origin = frame(&mut editor, None);
    let sink = editor.graph.output_node().unwrap();
    let roughness =
        origin + panel::inlet(editor.positions[&sink], editor.graph.node(sink).unwrap(), 1);
    let color = origin + panel::outlet(editor.positions[&0]);
    let metallic = origin + panel::outlet(editor.positions[&2]);
    let mut click = |editor: &mut Editor, p| {
        frame(editor, Some((p, true)));
        frame(editor, Some((p, false)));
    };
    click(&mut editor, color);
    click(&mut editor, roughness);
    assert!(editor.message.is_some());
    assert_eq!(
        Input::Roughness.source(editor.graph.node(sink).unwrap()),
        Some(1)
    );
    click(&mut editor, metallic);
    click(&mut editor, roughness);
    assert_eq!(editor.compiled().preview().roughness, cube().metallic);
    click(&mut editor, roughness);
    assert_eq!(
        editor.compiled().preview().roughness,
        PbrMaterialOutput::default().roughness
    );
    frame(&mut editor, Some((metallic, true)));
    frame(&mut editor, Some((roughness, false)));
    assert_eq!(
        Input::Roughness.source(editor.graph.node(sink).unwrap()),
        Some(2)
    );

    let original = editor.positions[&0];
    let start = origin + original + Vec2::new(20.0, 15.0);
    let moved = Vec2::new(41.0, 9.0);
    frame(&mut editor, Some((start, true)));
    frame(&mut editor, Some((start + moved, true)));
    frame(&mut editor, Some((start + moved, false)));
    assert_eq!(editor.positions[&0], original + moved);
    editor.add(Node::Constant { value: 0.3 }).unwrap();
    assert_eq!(editor.positions[&0], original + moved);
}
