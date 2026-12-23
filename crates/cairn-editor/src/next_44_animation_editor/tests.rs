use super::*;
use cairn_scene::{
    InterpolationMode, RigNode, RotationTrack, SkeletonAsset, SkinJoint,
    scene_graph_eval::Transform,
};
use glam::{Mat4, Quat, Vec3};

fn set(clip: &mut Timeline, lane: Lane, t: f32, v: Vec3) {
    *clip = Edit::Set(lane, t, v).prepare(clip).unwrap().unwrap();
}

#[test]
fn atomic_retime_and_no_overwrite() {
    let lane = Lane {
        node: 14,
        channel: Channel::Position,
    };
    let mut clip = Timeline::default();
    set(&mut clip, lane, 1., Vec3::X);
    set(&mut clip, lane, 0., Vec3::ZERO);
    set(&mut clip, lane, 2., Vec3::Y);
    let before = serde_json::to_string(&clip).unwrap();
    assert!(
        Edit::Set(lane, 0., Vec3::ZERO)
            .prepare(&clip)
            .unwrap()
            .is_none()
    );
    assert!(Edit::Move(lane, 0., 1.).prepare(&clip).is_err());
    assert!(Edit::Move(lane, 1., f32::NAN).prepare(&clip).is_err());
    assert!(Edit::Delete(lane, 1.5).prepare(&clip).is_err());
    assert!(Edit::Set(lane, 1., Vec3::NAN).prepare(&clip).is_err());
    assert!(Edit::Duration(1.).prepare(&clip).is_err());
    let moved = Edit::Move(lane, 0., 1.5).prepare(&clip).unwrap().unwrap();
    assert_eq!(serde_json::to_string(&clip).unwrap(), before);
    let track = lane.track(&moved).unwrap();
    assert_eq!(track.times().collect::<Vec<_>>(), vec![1., 1.5, 2.]);
    assert_eq!(track.sample(1.5), Some(Vec3::ZERO));
    set(&mut clip, lane, 1., Vec3::Z);
    assert_eq!(lane.track(&clip).unwrap().times().count(), 3);
    assert_eq!(clip.position_tracks[0].sample(1.), Some(Vec3::Z));
}

#[test]
fn rotation_retime_keeps_imported_values_and_track_mode() {
    let lane = Lane {
        node: 42,
        channel: Channel::Rotation,
    };
    let mut track = RotationTrack::new(lane.node, InterpolationMode::Step);
    let q = Quat::from_rotation_x(0.85);
    assert!(track.add_keyframe(0.031, q));
    assert!(track.add_keyframe(1.25, Quat::IDENTITY));
    let mut clip = Timeline::default();
    clip.rotation_tracks.push(track);
    let original = clip.rotation_tracks[0].keyframes[0].value;
    let moved = Edit::Move(lane, 0.031, 1.5)
        .prepare(&clip)
        .unwrap()
        .unwrap();
    assert_eq!(moved.rotation_tracks[0].keyframes[1].value, original);
    assert_eq!(
        moved.rotation_tracks[0].interpolation,
        InterpolationMode::Step
    );
    let next = Edit::Interpolate(lane, InterpolationMode::SmoothStep)
        .prepare(&moved)
        .unwrap()
        .unwrap();
    let deleted = Edit::Delete(lane, 1.25).prepare(&next).unwrap().unwrap();
    assert_eq!(
        deleted.rotation_tracks[0].interpolation,
        InterpolationMode::SmoothStep
    );
    assert!(
        Edit::Delete(lane, 1.5)
            .prepare(&deleted)
            .unwrap()
            .unwrap()
            .rotation_tracks
            .is_empty()
    );
}

#[test]
fn runtime_skin_and_scene_share_scrubbed_pose_and_rest_channels() {
    let mut scene = Scene::default();
    let mesh = scene.add_empty("mesh", None);
    let bone = scene.add_empty("bone", Some(mesh));
    let rig = SkeletonAsset {
        mesh_node: mesh,
        nodes: vec![
            RigNode {
                id: bone,
                parent: Some(mesh),
                rest: Transform::from_translation(Vec3::Y),
            },
            RigNode {
                id: mesh,
                parent: None,
                rest: Transform::IDENTITY,
            },
        ],
        joints: vec![SkinJoint {
            node: bone,
            inverse_bind: Mat4::IDENTITY,
        }],
    }
    .compile()
    .unwrap();
    scene
        .entities
        .iter_mut()
        .find(|e| e.id == bone)
        .unwrap()
        .position = Vec3::Y;
    let mut clip = Timeline {
        duration: 2.,
        playing: true,
        current_time: 0.25,
        ..Timeline::default()
    };
    let rot = Lane {
        node: bone,
        channel: Channel::Rotation,
    };
    let scale = Lane {
        node: bone,
        channel: Channel::Scale,
    };
    set(&mut clip, rot, 0., Vec3::ZERO);
    set(&mut clip, rot, 2., Vec3::new(0., 90., 0.));
    set(&mut clip, scale, 0., Vec3::ONE);
    set(&mut clip, scale, 2., Vec3::splat(3.));
    scene.play_timeline = Some(clip);
    let before = serde_json::to_string(&scene).unwrap();
    let mut panel = AnimationEditor::default();
    assert!(matches!(panel.preview_scene(&scene), Cow::Borrowed(_)));
    panel.seek(1., 2., false);
    let mut sampler = rig
        .bind_clip(scene.play_timeline.as_ref().unwrap())
        .unwrap();
    let matrix = sampler.sample_at(panel.preview_time().unwrap()).unwrap()[0];
    let expected = Mat4::from_scale_rotation_translation(
        Vec3::splat(2.),
        Quat::from_rotation_y(45_f32.to_radians()),
        Vec3::Y,
    );
    assert!(matrix.abs_diff_eq(expected, 1e-5));
    assert!(
        panel
            .preview_scene(&scene)
            .world_matrix(bone)
            .abs_diff_eq(matrix, 1e-5)
    );
    assert_eq!(serde_json::to_string(&scene).unwrap(), before);
}

#[test]
fn snap_scrub_and_play_leave_the_authored_clock_untouched() {
    let mut panel = AnimationEditor::default();
    let mut clip = Timeline {
        duration: 1.01,
        looping: false,
        ..Timeline::default()
    };
    panel.seek(-2., clip.duration, true);
    assert_eq!(panel.time, 0.);
    panel.seek(0.35, clip.duration, true);
    assert_eq!(panel.time, 11. / 30.);
    panel.seek(clip.duration, clip.duration, true);
    assert_eq!(panel.time, 1.01);
    panel.step(clip.duration, false);
    assert_eq!(panel.time, 1.);
    panel.playing = true;
    panel.advance(Some(&clip), 0.1);
    assert_eq!(panel.time, clip.duration);
    assert!(!panel.playing);
    clip.looping = true;
    panel.playing = true;
    panel.advance(Some(&clip), 0.45);
    assert!((panel.time - 0.45).abs() < 1e-6 && panel.playing);
    panel.seek(0.12345, clip.duration, false);
    assert!(!panel.playing);
    assert_eq!(panel.time, 0.12345);
    assert_eq!(clip.current_time, 0.);
    assert!(!clip.playing);
}

#[test]
fn rimgui_drags_scrub_without_edits_and_commit_a_key_once_on_release() {
    use rimgui::{Cond, Context, MouseButton, Vec2};
    let mut panel = AnimationEditor::default();
    let lane = Lane {
        node: 2,
        channel: Channel::Position,
    };
    let mut clip = Timeline {
        duration: 2.,
        ..Timeline::default()
    };
    set(&mut clip, lane, 0.5, Vec3::Y);
    set(&mut clip, lane, 2., Vec3::X);
    let mut ctx = Context::new();
    ctx.io.display_size = Vec2::new(900., 350.);
    rimgui::build_builtin_font_atlas(&mut ctx.fonts, 1);
    let mut frame = |panel: &mut AnimationEditor, mouse: Option<(Vec2, bool)>| {
        if let Some((p, down)) = mouse {
            ctx.add_mouse_pos_event(p.x, p.y);
            ctx.add_mouse_button_event(MouseButton::Left, down);
        }
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(Vec2::new(860., 270.), Cond::ALWAYS);
        assert!(ctx.begin("Test timeline"));
        let pos = ctx.get_cursor_screen_pos();
        let left = pos.x + ctx.calc_text_size("Rotation  000", false).x + 24.;
        let width = pos.x + ctx.get_content_region_avail().x - left - 16.;
        let row = ctx.fonts.font_size + 8.;
        let action = panel.sheet(&mut ctx, &clip, lane.node);
        ctx.end();
        let data = ctx.render();
        assert!(data.valid && !data.indices.is_empty());
        (action, left, width, pos.y, row)
    };
    let (_, left, width, top, row) = frame(&mut panel, None);
    let at = |time, y| Vec2::new(left + time * width / 2., top + y * row);
    let mut drag =
        |panel: &mut AnimationEditor, time, y, down| frame(panel, Some((at(time, y), down))).0;
    assert!(matches!(drag(&mut panel, 0.5, 0.5, true), Action::None));
    assert!(matches!(drag(&mut panel, 1.0, 0.5, true), Action::None));
    assert_eq!(panel.time, 1.);
    assert!(matches!(drag(&mut panel, 1.25, 0.5, false), Action::None));
    assert!(panel.gesture.is_none());
    assert!(matches!(drag(&mut panel, 0.5, 1.5, true), Action::None));
    assert!(matches!(panel.gesture, Some(Gesture::Move { .. })));
    assert!(matches!(drag(&mut panel, 1., 1.5, true), Action::None));
    assert!(matches!(drag(&mut panel, 1.2, 1.5, true), Action::None));
    let Action::Commit(next) = drag(&mut panel, 1.5, 1.5, false) else {
        panic!("Missing key edit")
    };
    assert_eq!(
        lane.track(&next).unwrap().times().collect::<Vec<_>>(),
        vec![1.5, 2.]
    );
    assert!(matches!(drag(&mut panel, 1.5, 1.5, false), Action::None));
    assert!(matches!(drag(&mut panel, 0.5, 1.5, true), Action::None));
    assert!(matches!(drag(&mut panel, 2., 1.5, false), Action::None));
    assert_eq!(panel.time, 0.5);
    assert!(panel.message.is_some());
    assert_eq!(
        lane.track(&clip).unwrap().times().collect::<Vec<_>>(),
        vec![0.5, 2.]
    );
}

#[test]
fn invalid_source_is_rejected_and_a_cancelled_drag_restores_time() {
    let mut clip = Timeline::default();
    let lane = Lane {
        node: 3,
        channel: Channel::Scale,
    };
    set(&mut clip, lane, 1., Vec3::ONE);
    clip.scale_tracks.push(clip.scale_tracks[0].clone());
    assert!(Edit::Delete(lane, 1.).prepare(&clip).is_err());
    let mut panel = AnimationEditor {
        gesture: Some(Gesture::Move {
            lane,
            from: 1.,
            anchor: 25.,
        }),
        time: 3.,
        ..Default::default()
    };
    panel.cancel_edit();
    assert!(panel.gesture.is_none());
    assert_eq!(panel.time, 1.);
}

#[test]
fn short_clip_and_narrow_tab_draw_a_rig_without_a_scene_mapping() {
    use rimgui::{Cond, Context, Vec2};
    let mut ctx = Context::new();
    rimgui::build_builtin_font_atlas(&mut ctx.fonts, 1);
    ctx.io.display_size = Vec2::new(360., 610.);
    let mut panel = AnimationEditor::default();
    let mut scene = Scene::default();
    scene.entities.clear();
    let rig = SkeletonAsset {
        mesh_node: 300,
        nodes: vec![
            RigNode {
                id: 300,
                parent: None,
                rest: Transform::IDENTITY,
            },
            RigNode {
                id: 400,
                parent: Some(300),
                rest: Transform::from_translation(Vec3::Y),
            },
        ],
        joints: vec![SkinJoint {
            node: 400,
            inverse_bind: Mat4::IDENTITY,
        }],
    };
    let mut clip = Timeline {
        duration: 0.013,
        ..Timeline::default()
    };
    let lane = Lane {
        node: 400,
        channel: Channel::Rotation,
    };
    set(&mut clip, lane, 0.002, Vec3::new(20., -30., 50.));
    let original = clip.rotation_tracks[0].keyframes[0].value;
    let visible = lane.track(&clip).unwrap().sample(0.002).unwrap();
    assert!(visible.abs_diff_eq(Vec3::new(20., -30., 50.), 1e-4));
    assert!(
        Edit::Set(lane, 0.002, visible)
            .prepare(&clip)
            .unwrap()
            .is_none()
    );
    scene.play_timeline = Some(clip);
    for _ in 0..2 {
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(Vec2::new(310., 580.), Cond::ALWAYS);
        assert!(ctx.begin("Narrow timeline"));
        let action = panel.show(&mut ctx, &scene, None, Some(&rig));
        ctx.end();
        let data = ctx.render();
        assert!(
            data.valid
                && data
                    .vertices
                    .iter()
                    .all(|v| v.pos.iter().all(|p| p.is_finite()))
        );
        assert!(matches!(action, Action::None));
        assert_eq!(panel.node, Some(400));
    }
    assert_eq!(
        scene.play_timeline.unwrap().rotation_tracks[0].keyframes[0].value,
        original
    );
}

#[test]
fn edited_loop_and_autoplay_reach_scene_play_without_preview_clock_leaking() {
    let mut scene = Scene::default();
    let id = scene.add_empty("slide", None);
    let lane = Lane {
        node: id,
        channel: Channel::Position,
    };
    let mut clip = Timeline::default();
    set(&mut clip, lane, 0., Vec3::ZERO);
    set(&mut clip, lane, 1., Vec3::X);
    let clip = Edit::Duration(1.).prepare(&clip).unwrap().unwrap();
    let clip = Edit::Loop(false).prepare(&clip).unwrap().unwrap();
    let clip = Edit::AutoPlay(true).prepare(&clip).unwrap().unwrap();
    scene.play_timeline = Some(clip);
    let mut editor = AnimationEditor::default();
    editor.seek(0.75, 1., false);
    assert_eq!(editor.preview_scene(&scene).world_matrix(id).w_axis.x, 0.75);
    let session = cairn_scene::PlaySession::begin(&scene);
    assert_eq!(session.timeline_time(), Some(0.));
    let saved = scene.play_timeline.as_ref().unwrap();
    assert!(saved.playing && !saved.looping);
}

#[test]
fn history_buttons_request_undo_then_redo_and_closing_restores_the_scene() {
    use rimgui::{Cond, Context, MouseButton, Vec2};
    let mut ctx = Context::new();
    ctx.io.display_size = Vec2::new(1024., 420.);
    rimgui::build_builtin_font_atlas(&mut ctx.fonts, 1);
    let mut panel = AnimationEditor::default();
    let mut scene = Scene::default();
    let node = scene.add_empty("Pivot", None);
    scene.play_timeline = Some(Timeline::default());
    panel.seek(1., 5., true);
    let mut frame = |panel: &mut AnimationEditor, mouse: Option<(Vec2, bool)>| {
        if let Some((pos, down)) = mouse {
            ctx.add_mouse_pos_event(pos.x, pos.y);
            ctx.add_mouse_button_event(MouseButton::Left, down);
        }
        ctx.new_frame();
        ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
        ctx.set_next_window_size(Vec2::new(980., 380.), Cond::ALWAYS);
        assert!(ctx.begin("Scene animation"));
        let pos = ctx.get_cursor_screen_pos();
        let mut x = pos.x;
        let width = |s| ctx.calc_text_size(s, true).x + 2. * ctx.style.frame_padding.x;
        for label in ["|<", "-1f", "Play", "+1f", ">|"] {
            x = (x + width(label) + ctx.style.item_spacing.x).floor();
        }
        let y = pos.y + 0.5 * ctx.fonts.font_size;
        let undo = Vec2::new(x + width("Undo") * 0.5, y);
        let redo = Vec2::new(
            x + width("Undo") + ctx.style.item_spacing.x + width("Redo") * 0.5,
            y,
        );
        let action = panel.show(&mut ctx, &scene, Some(node), None);
        ctx.end();
        assert!(ctx.render().valid);
        (action, undo, redo)
    };
    let (_, undo, redo) = frame(&mut panel, None);
    for (pos, undo_expected) in [(undo, true), (redo, false)] {
        assert!(matches!(
            frame(&mut panel, Some((pos, true))).0,
            Action::None
        ));
        let action = frame(&mut panel, Some((pos, false))).0;
        assert!(matches!(
            (undo_expected, action),
            (true, Action::Undo) | (false, Action::Redo)
        ));
    }
    assert_eq!(panel.preview_time(), Some(1.));
    panel.close();
    assert_eq!(panel.preview_time(), None);
    assert!(matches!(panel.preview_scene(&scene), Cow::Borrowed(_)));
}
