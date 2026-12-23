use super::prefs_store::PreferencesIndex;
use cairn_base::{
    gamepad::GamepadState,
    input_actions::{InputChord, InputCode, InputSnapshot},
};
use cairn_scene::{
    PlayInput,
    next_60_input_actions::{Context as Scope, Profile, Router, Settings},
};
use rimgui::{Context, small_button, text_disabled};
use std::{collections::HashSet, path::PathBuf};
use winit::keyboard::KeyCode;
pub(super) struct Controls {
    settings: Settings,
    router: Router,
    path: PathBuf,
    issue: Option<String>,
    protected: bool,
    capture: Option<&'static str>,
    pub(super) left: bool,
}
impl Default for Controls {
    fn default() -> Self {
        let path = PreferencesIndex::default_path().with_file_name("input-actions.json");
        let (settings, issue, protected) = match Settings::load_or_default(&path) {
            Ok(mut s) => {
                s.select(Profile::KeyboardMouse);
                (s, None, false)
            }
            Err(e) => (
                Settings::default(),
                Some(format!("Input file unreadable; original preserved: {e:#}")),
                true,
            ),
        };
        Self {
            settings,
            router: Router::default(),
            path,
            issue,
            protected,
            capture: None,
            left: false,
        }
    }
}
impl Controls {
    pub(super) fn clear(&mut self) {
        self.router = Router::default();
        self.left = false;
        self.capture = None;
    }
    pub(super) fn bind_key(&mut self, key: KeyCode) -> bool {
        let Some(action) = self.capture.take() else {
            return false;
        };
        if key == KeyCode::Escape {
            self.issue = Some("Capture cancelled.".into());
            return true;
        }
        let code = stable_key(key);
        let mut next = self.settings.clone();
        let res = (|| -> anyhow::Result<()> {
            next.edit(Profile::KeyboardMouse, Scope::Gameplay, |map| {
                map.rebind_action(action, InputChord::single(InputCode::key(&code)))
            })?;
            anyhow::ensure!(
                !self.protected,
                "Existing input settings could not be read; refusing to overwrite the file."
            );
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            next.save(&self.path)?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.settings = next;
                self.issue = Some(format!("{action}: {code} | saved"));
            }
            Err(e) => self.issue = Some(format!("Not changed: {e:#}")),
        };
        true
    }
    pub(super) fn show(&mut self, ctx: &mut Context) {
        text_disabled(ctx, "PLAY CONTROLS  /  Keyboard & mouse");
        for name in ["jump", "look", "pause"] {
            let map = self.settings.map(Profile::KeyboardMouse, Scope::Gameplay);
            let parts = map
                .action_bindings(name)
                .iter()
                .map(|b| {
                    b.chord
                        .codes()
                        .iter()
                        .map(|c| match c {
                            InputCode::MouseButton(n) => format!("Mouse {n}"),
                            InputCode::Key(n) => n.clone(),
                            other => format!("{other:?}"),
                        })
                        .collect::<Vec<_>>()
                        .join("+")
                })
                .collect::<Vec<_>>()
                .join(" / ");
            text_disabled(ctx, &format!("{name}: {parts}"));
            ctx.same_line();
            if self.capture == Some(name) {
                text_disabled(ctx, "Press a key (Esc cancels)");
            } else if !self.protected && small_button(ctx, &format!("Rebind##play_{name}")) {
                self.capture = Some(name);
            }
        }
        if let Some(e) = &self.issue {
            rimgui::text_wrapped(ctx, e);
        }
        text_disabled(
            ctx,
            "Per-user bindings. A gamepad input backend is not connected.",
        );
    }
    pub(super) fn sample(
        &mut self,
        keys: &HashSet<KeyCode>,
        right: bool,
        delta: glam::Vec2,
        owns_input: bool,
        dt: f32,
    ) -> (Option<PlayInput>, bool) {
        let mut snap = InputSnapshot::new();
        for &k in keys {
            snap.press(InputCode::key(stable_key(k)));
        }
        if self.left {
            snap.press(InputCode::mouse_button("Left"));
        }
        if right {
            snap.press(InputCode::mouse_button("Right"));
        }
        snap.set_axis(InputCode::mouse_axis("DeltaX"), delta.x);
        snap.set_axis(InputCode::mouse_axis("DeltaY"), delta.y);
        let frame = self.router.sample(
            &self.settings,
            if owns_input {
                Scope::Gameplay
            } else {
                Scope::Ui
            },
            &snap,
            &GamepadState::default(),
        );
        (frame.play_input(dt), frame.just_pressed("pause"))
    }
}
fn stable_key(key: KeyCode) -> String {
    let s = format!("{key:?}");
    s.strip_prefix("Key")
        .or_else(|| s.strip_prefix("Digit"))
        .unwrap_or(&s)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Controls {
        Controls {
            settings: Settings::default(),
            router: Router::default(),
            path: PathBuf::new(),
            issue: None,
            protected: true,
            capture: None,
            left: false,
        }
    }
    #[test]
    fn keyboard_router_controls_session_without_simulating_menu() {
        let mut c = fixture();
        let mut keys = HashSet::new();
        let dt = 1.0 / 60.0;
        c.sample(&keys, false, glam::Vec2::ZERO, true, dt);
        keys.insert(KeyCode::KeyW);
        keys.insert(KeyCode::Space);
        let first = c
            .sample(&keys, true, glam::Vec2::new(4.0, -2.0), true, dt)
            .0
            .unwrap();
        assert!(first.forward && first.jump);
        assert_eq!(first.look_dx, 4.0);
        assert_eq!(first.look_dy, -2.0);
        assert!(
            !c.sample(&keys, true, glam::Vec2::ZERO, true, dt)
                .0
                .unwrap()
                .jump
        );
        assert!(
            c.sample(&keys, true, glam::Vec2::ZERO, false, dt)
                .0
                .is_none()
        );
    }
    #[test]
    fn a_damaged_settings_file_is_never_overwritten_by_a_key_capture() {
        let mut c = fixture();
        c.capture = Some("jump");
        assert!(c.bind_key(KeyCode::KeyH));
        assert!(c.issue.unwrap().contains("refusing to overwrite"));
        assert_eq!(stable_key(KeyCode::Digit7), "7");
    }
}
