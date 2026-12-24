//! Agent camera preview is opt-in and does not author scene entities.
use super::{CenterTab, EditorState, draw_camera_billboard_icon};
use cairn_scene::FlyCamera;
use cairn_tools::agent_presence::{Pose, Receiver, scene_key};
use rimgui::{
    Cond, Context, Vec2, WindowFlags, button, im_col32, input_text_hint, text, text_colored,
    text_disabled,
};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_tools::agent_presence::Publisher;
    use std::time::{Duration, Instant};

    #[test]
    fn editor_preview_receives_pose_and_leaves_user_camera_unchanged() {
        let path = PathBuf::from("fixture.cairn");
        let key = "a".repeat(64);
        let receiver = Receiver::start(key.clone()).unwrap();
        let publisher = Publisher::new(receiver.port(), receiver.token(), "MCP smoke").unwrap();
        let mut presence = Presence {
            receiver: Some(receiver),
            path: Some(path.clone()),
            ..Default::default()
        };
        let user = FlyCamera::default();
        let agent = FlyCamera {
            position: glam::Vec3::new(1.0, 2.0, 3.0),
            ..user.clone()
        };
        let expected = Pose::from_camera(&agent, 16.0 / 9.0).unwrap();
        let send = std::thread::spawn(move || publisher.send(key, Some(expected)));
        let start = Instant::now();
        while !send.is_finished() && start.elapsed() < Duration::from_secs(2) {
            presence.poll(Some(&path), true);
            std::thread::sleep(Duration::from_millis(2));
        }
        send.join().unwrap().unwrap();
        assert_eq!(presence.camera(&user).position, user.position);
        presence.follow = presence
            .receiver
            .as_ref()
            .unwrap()
            .peers()
            .keys()
            .next()
            .cloned();
        presence.poll(Some(&path), true);
        assert!(presence.previewing);
        assert_eq!(presence.camera(&user).position, agent.position);
        assert_ne!(user.position, agent.position);
        presence.poll(Some(&path), false);
        assert!(!presence.previewing);
        assert_eq!(presence.camera(&user).position, user.position);
        presence.poll(Some(Path::new("other.cairn")), true);
        assert!(presence.receiver.is_none());
    }
}

#[derive(Default)]
pub(super) struct Presence {
    pub open: bool,
    receiver: Option<Receiver>,
    path: Option<PathBuf>,
    follow: Option<String>,
    /// Which camera rendered the current image. Remains true until next frame to
    /// avoid picking/dragging against the wrong camera when the toggle changes.
    pub previewing: bool,
    error: String,
}
impl Presence {
    pub fn poll(&mut self, current: Option<&Path>, may_follow: bool) {
        if self.receiver.is_some() && self.path.as_deref() != current {
            self.stop();
            self.error = "Scene changed; pair again for this saved scene.".into();
        }
        if let Some(r) = &mut self.receiver {
            r.poll();
        }
        if !may_follow || self.pose().is_none() {
            self.follow = None;
        }
        self.previewing = self.follow.is_some();
    }
    fn pose(&self) -> Option<&Pose> {
        let r = self.receiver.as_ref()?;
        Some(&r.peers().get(self.follow.as_deref()?)?.pose)
    }
    pub fn camera(&self, user: &FlyCamera) -> FlyCamera {
        self.pose()
            .filter(|_| self.previewing)
            .map_or_else(|| user.clone(), |p| p.camera(user))
    }
    fn stop(&mut self) {
        self.receiver = None;
        self.path = None;
        self.follow = None;
    }
    pub fn stop_follow(&mut self) {
        self.follow = None;
    }

    /// Development-only hidden screenshot proof. Starts our sibling MCP executable
    /// solely for a neutral fixture. It never uses an existing MCP process or the
    /// user's editor camera. Pairing token travels through the child's private stdin.
    #[cfg(debug_assertions)]
    pub(super) fn proof(
        &mut self,
        path: &Path,
        user: &FlyCamera,
        follow: bool,
    ) -> anyhow::Result<()> {
        use anyhow::{Context as _, ensure};
        use serde_json::json;
        use std::{
            io::{Read, Write},
            process::{Command, Stdio},
            time::{Duration, Instant},
        };
        let child_path = std::env::current_exe()?.with_file_name(if cfg!(windows) {
            "cairn-mcp.exe"
        } else {
            "cairn-mcp"
        });
        ensure!(
            child_path.is_file(),
            "Build the sibling cairn-mcp binary before the hidden Presence proof."
        );
        let receiver = Receiver::start(scene_key(path)?)?;
        let pos = user.position + user.forward() * 5.0 + user.right() * 1.25;
        let target = pos + user.forward() * 3.0 - user.right() * 0.8;
        let out = path
            .to_str()
            .context("fixture path must be UTF-8")?
            .to_owned();
        let calls = [
            ("load_scene", json!({"path":out})),
            (
                "agent_presence_connect",
                json!({"port":receiver.port(),"token":receiver.token(),"label":"MCP camera proof"}),
            ),
            (
                "agent_camera_set",
                json!({"position":pos.to_array(),"target":target.to_array(),"fov_deg":55.0}),
            ),
            ("agent_presence_status", json!({})),
        ];
        self.path = Some(path.to_owned());
        self.receiver = Some(receiver);
        let work = std::thread::spawn(move || -> anyhow::Result<()> {
            let mut command = Command::new(child_path);
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                command.creation_flags(0x0800_0000);
            }
            let mut child = command.spawn()?;
            let result = (|| -> anyhow::Result<()> {
                let mut stdin = child.stdin.take().context("MCP stdin")?;
                for (id, (name, args)) in calls.into_iter().enumerate() {
                    writeln!(
                        stdin,
                        "{}",
                        json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})
                    )?;
                }
                drop(stdin);
                let deadline = Instant::now() + Duration::from_secs(8);
                let status = loop {
                    if let Some(status) = child.try_wait()? {
                        break status;
                    }
                    ensure!(Instant::now() < deadline, "MCP proof handshake timed out");
                    std::thread::sleep(Duration::from_millis(5));
                };
                ensure!(status.success(), "MCP proof process failed");
                let mut output = String::new();
                child
                    .stdout
                    .take()
                    .context("MCP stdout")?
                    .take(64 * 1024)
                    .read_to_string(&mut output)?;
                let mut ids = std::collections::BTreeSet::new();
                for line in output.lines() {
                    let reply: serde_json::Value = serde_json::from_str(line)?;
                    ensure!(
                        reply["result"]["isError"] == false,
                        "MCP proof tool call failed"
                    );
                    ids.insert(reply["id"].as_u64().context("MCP reply id")?);
                    if reply["id"] == 3 {
                        let data: serde_json::Value = serde_json::from_str(
                            reply["result"]["content"][0]["text"]
                                .as_str()
                                .context("MCP status output")?,
                        )?;
                        ensure!(data["paired"] == true, "MCP pairing not retained");
                    }
                }
                ensure!(
                    ids == std::collections::BTreeSet::from([0, 1, 2, 3]),
                    "Missing MCP proof replies"
                );
                Ok(())
            })();
            if result.is_err() {
                let _ = child.kill();
                let _ = child.wait();
            }
            result
        });
        // The MCP socket waits for ACK, so process the normal receiver while the
        // hidden editor waits for the dedicated proof child to finish.
        while !work.is_finished() {
            self.poll(Some(path), true);
            std::thread::sleep(Duration::from_millis(2));
        }
        let result = work
            .join()
            .map_err(|_| anyhow::anyhow!("MCP proof worker panicked"))
            .and_then(|r| r);
        if result.is_err() {
            self.stop();
        }
        result?;
        self.poll(Some(path), true);
        let receiver = self.receiver.as_ref().context("Missing proof receiver")?;
        ensure!(receiver.peers().len() == 1, "No live paired MCP camera");
        let (id, peer) = receiver
            .peers()
            .first_key_value()
            .context("Missing proof marker")?;
        ensure!(
            glam::Vec3::from_array(peer.pose.position).distance(pos) < 0.001,
            "MCP camera update was not received"
        );
        if follow {
            self.follow = Some(id.clone());
            self.poll(Some(path), true);
        }
        Ok(())
    }
    pub fn draw(&self, ctx: &mut Context, project: &impl Fn(glam::Vec3) -> Option<Vec2>) {
        let Some(r) = &self.receiver else {
            return;
        };
        let col = im_col32(107, 211, 255, 255);
        for peer in r.peers().values() {
            let origin: glam::Vec3 = peer.pose.position.into();
            let corners = peer.pose.frustum();
            let points = corners.map(project);
            let projected = project(origin);
            let dl = ctx.current_draw_list_mut();
            for i in 0..4 {
                if let (Some(a), Some(b)) = (points[i], points[(i + 1) % 4]) {
                    dl.add_line(a, b, col, 1.3);
                }
                if let (Some(a), Some(b)) = (projected, points[i]) {
                    dl.add_line(a, b, col, 1.3);
                }
            }
            if let Some(p) = projected {
                draw_camera_billboard_icon(dl, p, col, false);
                let name = format!("MCP: {}", peer.label);
                let fonts = ctx.fonts.clone();
                ctx.current_draw_list_mut().add_text_with_atlas(
                    &fonts,
                    Vec2::new(p.x + 12., p.y - 26.),
                    col,
                    &name,
                );
            }
        }
    }
}

pub(super) fn show(state: &mut EditorState) {
    if !state.agent_presence.open {
        return;
    }
    let p = &mut state.agent_presence;
    let ctx = &mut state.im_ctx;
    let mut open = p.open;
    ctx.set_next_window_size(Vec2::new(495., 400.), Cond::APPEARING);
    if ctx.begin_ex("Agent Presence", Some(&mut open), WindowFlags::NO_COLLAPSE) {
        text(ctx, "Local MCP agent cameras");
        rimgui::text_wrapped(
            ctx,
            "Pair a local MCP agent to mark its inspection camera. Start is opt-in; no scene edits, file access or internet listener. Follow previews a camera without changing your own view.",
        );
        if let Some(r) = p.receiver.as_ref() {
            if button(ctx, "Stop sharing / revoke pairing") {
                p.stop();
            } else {
                text_colored(
                    ctx,
                    im_col32(108, 210, 150, 255),
                    "Listening on loopback only",
                );
                text(ctx, &format!("Port: {}", r.port()));
                let mut code = r.token().to_owned();
                input_text_hint(ctx, "##presence_token", "Pairing secret", &mut code, 64);
                text_disabled(
                    ctx,
                    "Share the displayed token only with your trusted local MCP caller.",
                );
                text_disabled(ctx, "agent_presence_connect(port, token, label)");
                let mut request = None;
                if r.peers().is_empty() {
                    text_disabled(ctx, "No paired agent reporting this scene.");
                }
                for (id, peer) in r.peers() {
                    let is_followed = p.follow.as_deref() == Some(id.as_str());
                    text(
                        ctx,
                        &format!(
                            "{}  ({:.1}, {:.1}, {:.1})",
                            peer.label,
                            peer.pose.position[0],
                            peer.pose.position[1],
                            peer.pose.position[2]
                        ),
                    );
                    if !state.is_playing && state.center_tab == CenterTab::Scene {
                        ctx.same_line();
                        let label = if is_followed {
                            "Return to my camera"
                        } else {
                            "Follow"
                        };
                        if button(ctx, &format!("{label}##follow-{id}")) {
                            request = Some(if is_followed { None } else { Some(id.clone()) });
                        }
                    }
                }
                if let Some(f) = request {
                    p.follow = f;
                }
                text_disabled(ctx, "Inactive markers expire after 2 minutes.");
            }
        } else if let Some(path) = state.document.active.as_deref() {
            if button(ctx, "Enable local pairing") {
                match scene_key(path).and_then(Receiver::start) {
                    Ok(r) => {
                        p.receiver = Some(r);
                        p.path = Some(path.to_owned());
                        p.error.clear();
                    }
                    Err(e) => p.error = e.to_string(),
                }
            }
        } else {
            text_disabled(ctx, "Open a saved scene first.");
        }
        if !p.error.is_empty() {
            rimgui::text_wrapped(ctx, &p.error);
        }
    }
    ctx.end();
    p.open = open;
}
