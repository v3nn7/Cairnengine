use super::*;
use crate::script_host::{
    AbiVersion, ScriptDispatchTable, ScriptHostContext, ScriptHostDelta, ScriptHostStatus,
    ScriptHostVTable,
};
use crate::scripting::{CAIRN_SCRIPT_ABI_VERSION, ScriptTickContext, ScriptTransformDelta};
use crate::visual_script::{ScriptNode::*, VisualScript};
use std::cell::Cell;

fn height_graph() -> VisualScript {
    let mut g = VisualScript::new();
    let a = g.add_node(ConstFloat { value: 2.5 });
    let b = g.add_node(ConstFloat { value: 1.5 });
    let sum = g.add_node(Add { a, b });
    let factor = g.add_node(ConstFloat { value: 3.0 });
    let height = g.add_node(Multiply { a: sum, b: factor });
    let log = g.add_node(Log {
        message: "height".into(),
        value: Some(height),
        next: None,
    });
    let start = g.add_node(SetEntityY {
        entity_id: 42,
        y: height,
        next: Some(log),
    });
    g.set_entry(Some(start));
    g
}

fn paused<T>(run: &mut Session<'_, T>, cmd: Command, reason: Reason, at: Site) -> Snapshot {
    let Progress::Paused(why, snapshot) = run.resume(cmd).unwrap() else {
        panic!("expected a pause at {at:?}");
    };
    assert_eq!((why, snapshot.stack[0].site), (reason, at));
    assert!(snapshot.stack.len() <= MAX_FRAMES);
    assert!(snapshot.locals.len() <= MAX_LOCALS);
    snapshot
}

#[test]
fn step_through_height() {
    use Command::*;
    use Reason::*;
    use Site::Node;
    let graph = height_graph();
    let mut dbg = Debugger::new("height");
    assert!(dbg.set_breakpoint(Node(4), true));
    assert!(!dbg.set_breakpoint(Node(4), true));
    let mut run = dbg.visual(&graph).unwrap();
    for (cmd, why, node, port, watch) in [
        (Continue, Breakpoint, 4, None, ("a", Value::Pending)),
        (StepInto, Step, 2, None, ("b", Value::Pending)),
        (
            StepOver,
            Step,
            4,
            Some(ScriptPort::A),
            ("a", Value::Float(4.0)),
        ),
        (StepInto, Step, 3, None, ("value", Value::Float(3.0))),
        (
            StepOut,
            Step,
            4,
            Some(ScriptPort::B),
            ("b", Value::Float(3.0)),
        ),
        (
            StepOut,
            Step,
            6,
            Some(ScriptPort::Y),
            ("y", Value::Float(12.0)),
        ),
        (StepOver, Step, 5, None, ("value", Value::Float(12.0))),
    ] {
        let view = paused(&mut run, cmd, why, Node(node));
        assert_eq!(view.stack[0].port, port);
        let actual = view.locals.iter().find(|v| v.0 == watch.0).unwrap();
        assert_eq!(actual, &watch);
        let path = view
            .stack
            .iter()
            .map(|frame| {
                let Site::Node(id) = frame.site else {
                    unreachable!()
                };
                format!("#{id} {}", frame.operation)
            })
            .collect::<Vec<_>>()
            .join("  <  ");
        println!(
            "TRACE | {cmd:?} | {why:?} | {path} | {} = {:?}",
            actual.0, actual.1
        );
    }
    let Progress::Complete(out) = run.resume(Continue).unwrap() else {
        panic!()
    };
    assert_eq!(out, graph.execute().unwrap());
    assert_eq!(out.position_updates.len(), 1);
    assert_eq!(out.logs, ["height: 12"]);
    let change = out.position_updates[0];
    println!(
        "RESULT | entity {} | Y = {} | {}",
        change.entity_id, change.y, out.logs[0]
    );
    assert_eq!(run.resume(Continue).unwrap(), Progress::Ended);
}

#[test]
fn breakpoints_override_filters_and_can_change_during_pause() {
    let graph = height_graph();
    let mut dbg = Debugger::new("height");
    for site in [Site::Entry, Site::Node(0), Site::Node(1)] {
        assert!(dbg.set_breakpoint(site, true));
    }
    let mut run = dbg.visual(&graph).unwrap();
    paused(
        &mut run,
        Command::Continue,
        Reason::Breakpoint,
        Site::Node(6),
    );
    let s = paused(
        &mut run,
        Command::StepOver,
        Reason::Breakpoint,
        Site::Node(0),
    );
    assert_eq!(
        s.stack.iter().map(|f| f.port).collect::<Vec<_>>(),
        [
            None,
            Some(ScriptPort::A),
            Some(ScriptPort::A),
            Some(ScriptPort::Y)
        ]
    );
    assert!(run.set_breakpoint(Site::Node(1), false));
    assert!(run.set_breakpoint(Site::Node(5), true));
    assert!(!run.set_breakpoint(Site::Node(5), true));
    paused(
        &mut run,
        Command::Continue,
        Reason::Breakpoint,
        Site::Node(5),
    );
    assert_eq!(
        run.resume(Command::StepOut).unwrap(),
        Progress::Complete(graph.execute().unwrap())
    );
    drop(run);
    assert_eq!(dbg.breakpoints().count(), 3);
}

#[test]
fn source_breakpoints_match_full_paths_and_bind_multiple_sites() {
    let graph = height_graph();
    let mut dbg = Debugger::new("height");
    let prefix = "a".repeat(MAX_TEXT_BYTES);
    let left = format!("{prefix}/left");
    let right = format!("{prefix}/right");
    let line = NonZeroU32::new(2).unwrap();
    dbg.map_source(Site::Node(6), &left, line, line);
    dbg.map_source(Site::Node(4), &right, line, line);
    dbg.map_source(Site::Node(5), &right, line, line);
    assert_eq!(dbg.set_line_breakpoint(&prefix, line, true), 0);
    assert_eq!(dbg.set_line_breakpoint(&right, line, true), 2);
    let mut run = dbg.visual(&graph).unwrap();
    let s = paused(
        &mut run,
        Command::Continue,
        Reason::Breakpoint,
        Site::Node(4),
    );
    assert!(s.stack[0].source.as_ref().unwrap().file.len() <= MAX_TEXT_BYTES);
    assert_eq!(s.stack[0].source, s.stack[1].source);
    paused(&mut run, Command::StepOut, Reason::Step, Site::Node(6));
    paused(
        &mut run,
        Command::StepOut,
        Reason::Breakpoint,
        Site::Node(5),
    );
    drop(run);
    assert_eq!(dbg.set_line_breakpoint(&right, line, false), 2);
    assert_eq!(dbg.breakpoints().count(), 0);
}

#[test]
fn stepping_every_boundary_preserves_shared_and_nested_graph_outputs() {
    let mut results = BTreeSet::new();
    for seed in 0..32 {
        let mut graph = VisualScript::new();
        let mut value = graph.add_node(ConstFloat { value: 1.0 });
        for (bit, prime) in [3.0, 5.0, 7.0, 11.0, 13.0].into_iter().enumerate() {
            let condition = graph.add_node(ConstFloat {
                value: ((seed >> bit) & 1) as f32,
            });
            let factor = graph.add_node(ConstFloat { value: prime });
            let a = graph.add_node(Add { a: value, b: value });
            let b = graph.add_node(Multiply {
                a: value,
                b: factor,
            });
            value = graph.add_node(Branch {
                condition,
                when_true: a,
                when_false: b,
            });
        }
        let last = graph.add_node(Log {
            message: "last".into(),
            value: Some(value),
            next: None,
        });
        let first = graph.add_node(Log {
            message: "first".into(),
            value: Some(value),
            next: Some(last),
        });
        graph.set_entry(Some(first));
        let mut dbg = Debugger::new("nested");
        let mut run = dbg.visual(&graph).unwrap();
        let mut entries = BTreeSet::new();
        let mut stops = 0;
        loop {
            match run.resume(Command::StepInto).unwrap() {
                Progress::Paused(Reason::Step, view) => {
                    stops += 1;
                    assert!(stops <= 2 * graph.len());
                    let top = &view.stack[0];
                    if top.port.is_none() {
                        assert!(entries.insert(top.site));
                    }
                }
                Progress::Complete(out) => {
                    assert_eq!(out, graph.execute().unwrap());
                    assert!(
                        results.insert(out.logs[0].clone()),
                        "distinct branch outputs"
                    );
                    break;
                }
                _ => panic!("unexpected state"),
            }
        }
    }
}

#[test]
fn inspection_is_passive_bounded_and_redacted_by_default() {
    let raw = format!("secret\n\u{1b}\u{202e}{}", "🗝".repeat(10_000));
    let mut graph = VisualScript::new();
    let id = graph.add_node(Log {
        message: raw.clone(),
        value: None,
        next: None,
    });
    graph.set_entry(Some(id));
    let mut dbg = Debugger::new("height\ntrace");
    let mut run = dbg.visual(&graph).unwrap();
    let hidden = paused(&mut run, Command::StepInto, Reason::Step, Site::Node(id));
    assert_eq!(hidden.script, "height\\ntrace");
    assert!(hidden.locals.contains(&("message", Value::Redacted)));
    assert!(!format!("{hidden:?}").contains("secret"));
    drop(run);
    dbg.preview_log_text = true;
    let mut run = dbg.visual(&graph).unwrap();
    let view = paused(&mut run, Command::StepInto, Reason::Step, Site::Node(id));
    let Value::Text(text) = &view.locals[1].1 else {
        panic!()
    };
    assert!(text.ends_with('…') && text.len() <= MAX_TEXT_BYTES);
    assert!(!text.contains(['\n', '\u{1b}', '\u{202e}']));
    let Progress::Complete(output) = run.resume(Command::Continue).unwrap() else {
        panic!()
    };
    assert_eq!(output.logs, [raw]);
}

#[test]
fn lazy_branches_skip_unselected_nodes_and_disconnected_drafts() {
    for (condition, picked) in [(0.0, 1), (f32::NAN, 1), (-2.0, 2)] {
        let mut graph = VisualScript::new();
        let condition = graph.add_node(ConstFloat { value: condition });
        let lo = graph.add_node(ConstFloat { value: 9.0 });
        let hi = graph.add_node(ConstFloat { value: 15.0 });
        let value = graph.add_node(Branch {
            condition,
            when_true: hi,
            when_false: lo,
        });
        let active = graph.add_node(Log {
            message: "chosen".into(),
            value: Some(value),
            next: None,
        });
        let idle = graph.add_node(Log {
            message: "idle".into(),
            value: None,
            next: None,
        });
        let (when_true, when_false) = if picked == hi {
            (active, idle)
        } else {
            (idle, active)
        };
        let start = graph.add_node(Branch {
            condition,
            when_true,
            when_false,
        });
        graph.add_node(Add { a: 99, b: 100 });
        graph.set_entry(Some(start));
        let mut dbg = Debugger::new("branch");
        for id in [hi, lo, idle] {
            dbg.set_breakpoint(Site::Node(id), true);
        }
        let mut run = dbg.visual(&graph).unwrap();
        paused(
            &mut run,
            Command::Continue,
            Reason::Breakpoint,
            Site::Node(picked),
        );
        assert_eq!(
            run.resume(Command::Continue).unwrap(),
            Progress::Complete(graph.execute().unwrap())
        );
    }
}

#[test]
fn errors_locate_the_socket_and_source_before_execution() {
    let mut graph = height_graph();
    graph.set_node(2, Add { a: 0, b: 99 });
    let mut dbg = Debugger::new("height");
    dbg.map_source(
        Site::Node(2),
        "height.graph",
        18.try_into().unwrap(),
        7.try_into().unwrap(),
    );
    let err = dbg.visual(&graph).err().unwrap();
    assert_eq!(
        err.error,
        RuntimeError::Visual(graph.execute().unwrap_err())
    );
    assert_eq!(err.snapshot.stack[0].port, Some(ScriptPort::B));
    assert_eq!(
        err.snapshot
            .stack
            .iter()
            .map(|f| f.site)
            .collect::<Vec<_>>(),
        [Site::Node(2), Site::Node(4), Site::Node(6)]
    );
    assert!(err.to_string().contains("height.graph:18:7"));
    println!("FAULT | {err}");
}

#[test]
fn missing_entry_node_cycle_and_untaken_type_error_match_runtime() {
    let mut dbg = Debugger::new("faults");
    let mut graph = VisualScript::new();
    let err = dbg.visual(&graph).err().unwrap();
    assert_eq!(err.snapshot.stack[0].site, Site::Entry);
    assert_eq!(
        err.error,
        RuntimeError::Visual(VisualScriptError::MissingEntry)
    );
    graph.set_entry(Some(50));
    let err = dbg.visual(&graph).err().unwrap();
    assert_eq!(err.snapshot.stack[0].site, Site::Node(50));
    assert_eq!(
        err.error,
        RuntimeError::Visual(VisualScriptError::MissingNode(50))
    );
    graph.set_node(50, Add { a: 50, b: 50 });
    let err = dbg.visual(&graph).err().unwrap();
    assert_eq!(
        err.error,
        RuntimeError::Visual(graph.execute().unwrap_err())
    );
    assert_eq!(err.snapshot.stack[0].port, Some(ScriptPort::A));
    graph.set_node(0, ConstFloat { value: 1.0 });
    graph.set_node(
        1,
        Log {
            message: String::new(),
            value: None,
            next: None,
        },
    );
    graph.set_node(
        50,
        Branch {
            condition: 0,
            when_true: 0,
            when_false: 1,
        },
    );
    let err = dbg.visual(&graph).err().unwrap();
    assert_eq!(
        err.error,
        RuntimeError::Visual(graph.execute().unwrap_err())
    );
    assert_eq!(err.snapshot.stack[0].port, Some(ScriptPort::WhenFalse));
}

#[test]
fn depth_and_execution_budget_match_the_engine_without_recursion() {
    let mut graph = VisualScript::new();
    let mut id = graph.add_node(ConstFloat { value: 0.0 });
    for _ in 1..4096 {
        id = graph.add_node(Add { a: id, b: id });
    }
    graph.set_entry(Some(id));
    let mut dbg = Debugger::new("deep");
    dbg.set_breakpoint(Site::Node(0), true);
    let mut run = dbg.visual(&graph).unwrap();
    let view = paused(
        &mut run,
        Command::Continue,
        Reason::Breakpoint,
        Site::Node(0),
    );
    assert_eq!(view.stack.len(), MAX_FRAMES);
    assert_eq!(view.omitted_frames + view.stack.len(), 4096);
    assert_eq!(
        run.resume(Command::Continue).unwrap(),
        Progress::Complete(graph.execute().unwrap())
    );
    drop(run);
    dbg.set_breakpoint(Site::Node(0), false);
    let id = graph.add_node(Add { a: id, b: id });
    graph.set_entry(Some(id));
    let mut run = dbg.visual(&graph).unwrap();
    let err = run.resume(Command::Continue).unwrap_err();
    assert_eq!(
        err.error,
        RuntimeError::Visual(graph.execute().unwrap_err())
    );
    assert_eq!(err.snapshot.stack[0].site, Site::Node(0));
    assert_eq!(err.snapshot.omitted_frames + MAX_FRAMES, 4097);
    assert_eq!(run.resume(Command::Continue).unwrap(), Progress::Ended);
}

fn tick_ctx() -> ScriptTickContext {
    ScriptTickContext {
        abi_version: CAIRN_SCRIPT_ABI_VERSION,
        entity_id: 7,
        dt: 0.125,
        elapsed: 3.0,
        position: [1.0, 0.0, 2.0],
        rotation_deg: [0.0; 3],
        scale: [1.0; 3],
    }
}

#[test]
fn editor_tick_suspends_before_call_and_never_replays() {
    let called = Cell::new(0);
    let mut dbg = Debugger::new("spin");
    dbg.set_breakpoint(Site::OnUpdate, true);
    let mut run = dbg.tick(tick_ctx(), |ctx| {
        called.set(called.get() + 1);
        ScriptTransformDelta {
            position_offset: [ctx.dt, 0.0, 0.0],
            ..Default::default()
        }
    });
    let view = paused(
        &mut run,
        Command::Continue,
        Reason::Breakpoint,
        Site::OnUpdate,
    );
    assert!(view.locals.contains(&("dt", Value::Float(0.125))));
    assert_eq!(called.get(), 0);
    let Progress::Complete(delta) = run.resume(Command::StepInto).unwrap() else {
        panic!()
    };
    assert_eq!(delta.position_offset[0], 0.125);
    assert!(matches!(run.resume(Command::Continue), Ok(Progress::Ended)));
    assert_eq!(called.get(), 1);
}

#[test]
fn tick_rejects_incompatible_context_and_locates_non_finite_output() {
    let mut dbg = Debugger::new("spin");
    let mut ctx = tick_ctx();
    ctx.abi_version += 1;
    let err = dbg
        .tick(ctx, |_| panic!("ABI mismatch must block call"))
        .resume(Command::Continue)
        .unwrap_err();
    assert!(matches!(err.error, RuntimeError::TickAbi { .. }));
    let err = dbg
        .tick(tick_ctx(), |_| ScriptTransformDelta {
            scale_mul: [1.0, f32::INFINITY, 1.0],
            ..Default::default()
        })
        .resume(Command::Continue)
        .unwrap_err();
    assert_eq!(
        err.error,
        RuntimeError::NonFiniteDelta {
            field: "scale_mul",
            component: 1
        }
    );
    assert_eq!(err.snapshot.stack[0].site, Site::OnUpdate);
}

#[test]
fn host_start_runs_once_per_generation_and_entity() {
    let mut dbg = Debugger::new("live");
    let mut table = ScriptDispatchTable::default();
    let ctx = ScriptHostContext {
        entity_id: 7,
        frame_index: 15,
        ..Default::default()
    };
    for generation in 1..=2 {
        table
            .register("live", generation, ScriptHostVTable::new(None, None, None))
            .unwrap();
        let mut run = dbg.dispatch(&mut table, ctx);
        let view = paused(&mut run, Command::StepInto, Reason::Step, Site::OnStart);
        assert!(
            view.locals
                .contains(&("generation", Value::Unsigned(generation)))
        );
        paused(&mut run, Command::StepOver, Reason::Step, Site::OnUpdate);
        drop(run);
        let stats = table.stats("live").unwrap();
        assert_eq!((stats.start_count, stats.update_count), (1, 0));
        let mut run = dbg.dispatch(&mut table, ctx);
        paused(&mut run, Command::StepInto, Reason::Step, Site::OnUpdate);
        assert_eq!(
            run.resume(Command::Continue).unwrap(),
            Progress::Complete(ScriptHostDelta::default())
        );
        drop(run);
        let stats = table.stats("live").unwrap();
        assert_eq!((stats.start_count, stats.update_count), (1, 1));
    }
}

#[test]
fn native_failures_retain_status_hook_and_frame() {
    extern "C" fn fail_start(_: *const ScriptHostContext) -> ScriptHostStatus {
        ScriptHostStatus::InvalidHandle
    }
    extern "C" fn fail_update(
        _: *const ScriptHostContext,
        _: *mut ScriptHostDelta,
    ) -> ScriptHostStatus {
        ScriptHostStatus::PanicTrapped
    }
    let mut table = ScriptDispatchTable::default();
    let mut dbg = Debugger::new("live");
    let ctx = ScriptHostContext {
        frame_index: 27,
        ..Default::default()
    };
    let missing = dbg
        .dispatch(&mut table, ctx)
        .resume(Command::Continue)
        .unwrap_err();
    assert!(matches!(
        missing.error,
        RuntimeError::Host(ScriptHostError::ModuleNotFound { .. })
    ));
    for (vtable, hook, expected) in [
        (
            ScriptHostVTable::new(Some(fail_start), None, None),
            Site::OnStart,
            ScriptHostStatus::InvalidHandle,
        ),
        (
            ScriptHostVTable::new(None, Some(fail_update), None),
            Site::OnUpdate,
            ScriptHostStatus::PanicTrapped,
        ),
    ] {
        table.register("live", 1, vtable).unwrap();
        let err = dbg
            .dispatch(&mut table, ctx)
            .resume(Command::Continue)
            .unwrap_err();
        assert!(
            matches!(err.error, RuntimeError::Host(ScriptHostError::CallbackFailed { status, .. }) if status == expected)
        );
        assert_eq!(err.snapshot.stack[0].site, hook);
        assert!(
            err.snapshot
                .locals
                .contains(&("frame_index", Value::Unsigned(27)))
        );
        assert_eq!(table.stats("live").unwrap().update_count, 0);
    }
    let bad = ScriptHostContext {
        abi_version: AbiVersion::new(90, 1),
        ..ctx
    };
    let err = dbg
        .dispatch(&mut table, bad)
        .resume(Command::Continue)
        .unwrap_err();
    assert!(matches!(
        err.error,
        RuntimeError::Host(ScriptHostError::IncompatibleAbi { .. })
    ));
}
