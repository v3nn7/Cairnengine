use super::edit::{Channel, Edit, Lane, degrees};
use super::{Action, AnimationEditor};
use cairn_rimgui::{begin_combo, drag as drag_float, drag3 as drag_float3};
use cairn_rimgui::{selectable, toggle as checkbox};
use cairn_scene::{InterpolationMode, Scene, SkeletonAsset, Timeline};
use glam::Vec3;
use rimgui::{Context, end_combo, im_col32, small_button, text_colored, text_disabled};
use std::collections::HashSet;

fn beside(ctx: &mut Context, width: f32) {
    let win = ctx.current_window();
    if win.dc.cursor_pos_prev_line.x + ctx.style.item_spacing.x + width <= win.work_rect.max.x {
        ctx.same_line();
    }
}

fn targets<'a>(
    scene: &'a Scene,
    rig: Option<&'a SkeletonAsset>,
    clip: &'a Timeline,
) -> impl Iterator<Item = u64> + 'a {
    rig.into_iter()
        .flat_map(|r| r.joints.iter().map(|j| j.node))
        .chain(rig.into_iter().flat_map(|r| r.nodes.iter().map(|n| n.id)))
        .chain(clip.position_tracks.iter().map(|t| t.entity_id))
        .chain(clip.rotation_tracks.iter().map(|t| t.entity_id))
        .chain(clip.scale_tracks.iter().map(|t| t.entity_id))
        .chain(scene.entities.iter().map(|e| e.id))
}

fn node_label(scene: &Scene, rig: Option<&SkeletonAsset>, id: u64) -> String {
    let joint = rig.and_then(|r| r.joints.iter().position(|j| j.node == id));
    let name = scene
        .entities
        .iter()
        .find(|e| e.id == id)
        .map(|e| e.name.as_str())
        .unwrap_or("Node");
    let short: String = name.chars().take(26).collect();
    match joint {
        Some(i) => format!("Joint {i}   {short}   #{id}"),
        None => format!("{short}   #{id}"),
    }
}

fn rest(scene: &Scene, rig: Option<&SkeletonAsset>, lane: Lane) -> Option<Vec3> {
    if let Some(node) = rig.and_then(|r| r.nodes.iter().find(|n| n.id == lane.node)) {
        return Some(match lane.channel {
            Channel::Position => node.rest.translation,
            Channel::Rotation => degrees(node.rest.rotation),
            Channel::Scale => node.rest.scale,
        });
    }
    let entity = scene.entities.iter().find(|e| e.id == lane.node)?;
    Some(match lane.channel {
        Channel::Position => entity.position,
        Channel::Rotation => entity.rotation_deg,
        Channel::Scale => entity.scale,
    })
}

impl AnimationEditor {
    /// Give the optional source asset in the same ID space as the scene/clip.
    /// With a mapped glTF Skeleton, scene entities and imported channels suffice.
    pub(crate) fn show(
        &mut self,
        ctx: &mut Context,
        scene: &Scene,
        selected: Option<u64>,
        rig: Option<&SkeletonAsset>,
    ) -> Action {
        ctx.push_id_str("animation_editor");
        let action = self.contents(ctx, scene, selected, rig);
        ctx.pop_id();
        action
    }

    fn contents(
        &mut self,
        ctx: &mut Context,
        scene: &Scene,
        selected: Option<u64>,
        rig: Option<&SkeletonAsset>,
    ) -> Action {
        // An empty tab remains transient until its first actual edit.
        let empty = Timeline {
            playing: true,
            ..Timeline::default()
        };
        let clip = scene.play_timeline.as_ref().unwrap_or(&empty);
        if !clip.duration.is_finite() || clip.duration <= 0. {
            text_disabled(ctx, "Invalid animation duration.");
            return Action::None;
        }
        self.time = self.time.min(clip.duration);
        if self.last_selection != selected {
            self.cancel_edit();
            self.last_selection = selected;
            self.node = selected;
        }
        if !self
            .node
            .is_some_and(|id| targets(scene, rig, clip).any(|n| n == id))
        {
            self.cancel_edit();
            self.node = targets(scene, rig, clip).next();
        }
        let Some(mut node) = self.node else {
            text_disabled(ctx, "Add an entity or load a rig to start animating.");
            if small_button(ctx, "Undo") {
                return Action::Undo;
            }
            ctx.same_line();
            if small_button(ctx, "Redo") {
                return Action::Redo;
            }
            return Action::None;
        };
        if let Some(action) = self.toolbar(ctx, clip) {
            return action;
        }
        ctx.set_next_item_width(ctx.get_content_region_avail().x.min(265.));
        if begin_combo(ctx, "##animation_target", &node_label(scene, rig, node)) {
            let mut seen = HashSet::new();
            for id in targets(scene, rig, clip).filter(|id| seen.insert(*id)) {
                ctx.push_id_bytes(&id.to_le_bytes());
                if selectable(ctx, &node_label(scene, rig, id), node == id) {
                    self.cancel_edit();
                    node = id;
                    self.node = Some(id);
                }
                ctx.pop_id();
            }
            end_combo(ctx);
        }
        beside(ctx, 136.);
        ctx.set_next_item_width(84.);
        let mut duration = self.duration_draft.unwrap_or(clip.duration);
        if drag_float(ctx, "Length", &mut duration, 1. / self.fps() as f32, 0., 0.) {
            self.duration_draft = Some(duration);
        }
        if ctx.is_item_deactivated()
            && let Some(d) = self.duration_draft.take()
        {
            return self.prepare(clip, Edit::Duration(d));
        }
        beside(ctx, 74.);
        let mut looping = clip.looping;
        if checkbox(ctx, "Loop", &mut looping) {
            return self.prepare(clip, Edit::Loop(looping));
        }
        beside(ctx, 111.);
        let mut autoplay = clip.playing;
        if checkbox(ctx, "Autoplay", &mut autoplay) {
            return self.prepare(clip, Edit::AutoPlay(autoplay));
        }
        beside(ctx, 169.);
        rimgui::align_text_to_frame_padding(ctx);
        text_colored(
            ctx,
            im_col32(76, 146, 214, 255),
            &format!(
                "{:.3} s   /   F{:.0}",
                self.time,
                f64::from(self.time) * f64::from(self.fps())
            ),
        );
        let action = self.sheet(ctx, clip, node);
        if !matches!(action, Action::None) {
            return action;
        }
        let lane = Lane {
            node,
            channel: self.channel,
        };
        let result = self.inspector(ctx, clip, lane, rest(scene, rig, lane));
        if let Some(message) = self.message.as_deref() {
            text_colored(ctx, im_col32(238, 190, 92, 255), message);
        } else if ctx.get_content_region_avail().y >= ctx.fonts.font_size {
            text_disabled(
                ctx,
                "Drag the ruler to scrub. Drag a key to move it. Edit XYZ then set the key.",
            );
        }
        result
    }

    fn toolbar(&mut self, ctx: &mut Context, clip: &Timeline) -> Option<Action> {
        if small_button(ctx, "|<") {
            self.seek(0., clip.duration, false);
        }
        ctx.same_line();
        if small_button(ctx, "-1f") {
            self.step(clip.duration, false);
        }
        ctx.same_line();
        if small_button(ctx, if self.playing { "Pause" } else { "Play" }) {
            if !self.playing && self.time >= clip.duration {
                self.time = 0.;
            }
            self.preview = true;
            self.draft = None;
            self.playing = !self.playing;
        }
        ctx.same_line();
        if small_button(ctx, "+1f") {
            self.step(clip.duration, true);
        }
        ctx.same_line();
        if small_button(ctx, ">|") {
            self.seek(clip.duration, clip.duration, false);
        }
        beside(ctx, 104.);
        if small_button(ctx, "Undo") {
            self.cancel_edit();
            return Some(Action::Undo);
        }
        ctx.same_line();
        if small_button(ctx, "Redo") {
            self.cancel_edit();
            return Some(Action::Redo);
        }
        beside(ctx, 87.);
        if small_button(ctx, &format!("{} fps", self.fps())) {
            self.fps_index = (self.fps_index + 1) % Self::RATES.len();
        }
        beside(ctx, 79.);
        let mut snap = !self.free_time;
        if checkbox(ctx, "Snap", &mut snap) {
            self.free_time = !snap;
        }
        beside(ctx, 110.);
        if checkbox(ctx, "Preview", &mut self.preview) && !self.preview {
            self.cancel_edit();
        }
        None
    }

    fn inspector(
        &mut self,
        ctx: &mut Context,
        clip: &Timeline,
        lane: Lane,
        rest: Option<Vec3>,
    ) -> Action {
        let track = lane.track(clip);
        let value = track.and_then(|t| t.sample(self.time)).or(rest);
        let Some(value) = value else {
            text_disabled(ctx, "No mapped entity or rest pose for this channel.");
            return Action::None;
        };
        let keyed = track.is_some_and(|t| t.contains(self.time));
        let mut xyz = self.draft.unwrap_or(value.to_array());
        let rotation = lane.channel == Channel::Rotation;
        ctx.set_next_item_width((ctx.get_content_region_avail().x - 70.).clamp(122., 246.));
        if drag_float3(
            ctx,
            if rotation { "XYZ deg" } else { "XYZ" },
            &mut xyz,
            if rotation { 0.5 } else { 0.01 },
            0.,
            0.,
        ) {
            self.playing = false;
            self.draft = Some(xyz);
        }
        beside(ctx, 110.);
        if small_button(ctx, if keyed { "Update key" } else { "Set key" }) {
            return self.prepare(clip, Edit::Set(lane, self.time, Vec3::from_array(xyz)));
        }
        if self.draft.is_some() {
            beside(ctx, 80.);
            if small_button(ctx, "Revert") {
                self.draft = None;
            }
        }
        if keyed {
            beside(ctx, 70.);
            if small_button(ctx, "Delete") {
                return self.prepare(clip, Edit::Delete(lane, self.time));
            }
        }
        if let Some(t) = track {
            beside(ctx, 117.);
            use InterpolationMode::{Linear, SmoothStep, Step};
            let (label, next) = match t.mode() {
                Step => ("Step", Linear),
                Linear => ("Linear", SmoothStep),
                SmoothStep => ("SmoothStep", Step),
            };
            if small_button(ctx, label) {
                return self.prepare(clip, Edit::Interpolate(lane, next));
            }
            beside(ctx, 134.);
            if small_button(ctx, "< Key")
                && let Some(time) = t.times().rev().find(|&t| t < self.time)
            {
                self.seek(time, clip.duration, false);
            }
            ctx.same_line();
            if small_button(ctx, "Key >")
                && let Some(time) = t.times().find(|&t| t > self.time && t <= clip.duration)
            {
                self.seek(time, clip.duration, false);
            }
        }
        Action::None
    }
}
