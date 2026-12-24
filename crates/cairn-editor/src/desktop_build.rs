//! Desktop export is deliberately separate from the encrypted bundle and data-only PAK commands.
use super::{EditorState, LogLevel};
use cairn_tools::next_50_project_export::build_profiles::{BuildProfiles, build_selected};
use rimgui::{Context, begin_menu, end_menu, menu_item, text_disabled};
use std::path::Path;

pub(super) struct ProfileMenu {
    profiles: Option<BuildProfiles>,
    error: Option<String>,
    root: Option<std::path::PathBuf>,
    new_profile: String,
}
impl ProfileMenu {
    pub(super) fn new() -> Self {
        Self {
            profiles: None,
            error: None,
            root: None,
            new_profile: String::new(),
        }
    }
    fn reload(&mut self, root: &Path) {
        self.root = Some(root.into());
        match BuildProfiles::load(root) {
            Ok(p) => {
                self.profiles = Some(p);
                self.error = None;
            }
            Err(e) => {
                self.profiles = None;
                self.error = Some(format!("{e:#}"));
            }
        }
    }
    pub(super) fn show(&mut self, ctx: &mut Context, root: Option<&Path>) -> bool {
        if !begin_menu(ctx, "Build Profiles") {
            return false;
        }
        let mut build = false;
        if let Some(root) = root {
            if self.root.as_deref() != Some(root)
                || menu_item(ctx, "Reload profiles from disk", false)
            {
                self.reload(root);
            }
            if let Some(ref mut p) = self.profiles {
                let mut selected = None;
                for profile in &p.profiles {
                    if menu_item(ctx, &profile.name, p.selected == profile.name) {
                        selected = Some(profile.name.clone());
                    }
                }
                if let Some(name) = selected {
                    let mut cfg = p.clone();
                    cfg.selected = name;
                    match cfg.save(root) {
                        Ok(()) => {
                            *p = cfg;
                            self.error = None;
                        }
                        Err(e) => self.error = Some(format!("{e:#}")),
                    }
                }
                if let Ok(current) = p.selected_profile().cloned() {
                    let mut cfg = p.clone();
                    let mut changed = false;
                    if menu_item(
                        ctx,
                        "Retain asset PAK alongside loose files",
                        current.keep_pak,
                    ) {
                        if let Some(v) = cfg.profiles.iter_mut().find(|x| x.name == current.name) {
                            v.keep_pak = !v.keep_pak;
                            changed = true;
                        }
                    }
                    if begin_menu(ctx, "Duplicate selected profile") {
                        rimgui::input_text_hint(
                            ctx,
                            "##new_build_profile",
                            "New profile name",
                            &mut self.new_profile,
                            64,
                        );
                        if menu_item(ctx, "Create and select", false) {
                            let mut v = current.clone();
                            v.name = self.new_profile.trim().to_owned();
                            cfg.selected = v.name.clone();
                            cfg.profiles.push(v);
                            changed = true;
                        }
                        end_menu(ctx);
                    }
                    if changed {
                        match cfg.save(root) {
                            Ok(()) => {
                                *p = cfg;
                                self.new_profile.clear();
                                self.error = None;
                            }
                            Err(e) => self.error = Some(format!("{e:#}")),
                        }
                    }
                }
                if menu_item(ctx, "Save profile definitions to project", false) {
                    self.error = p.save(root).err().map(|e| format!("{e:#}"));
                }
                build = menu_item(ctx, "Build selected profile", false);
            }
            if let Some(e) = &self.error {
                text_disabled(ctx, e);
            }
        } else {
            text_disabled(ctx, "Open a saved project to build.");
        }
        end_menu(ctx);
        build
    }
}
pub(super) fn run(state: &mut EditorState) {
    if state.is_exporting_game {
        return;
    }
    if state.is_playing || state.dirty || state.document.active.is_none() {
        state.log(
            LogLevel::Warn,
            "Save the scene and stop Play before building.",
        );
        return;
    }
    let Some(project) = state.project.as_ref() else {
        state.log(LogLevel::Warn, "Open a project before building.");
        return;
    };
    let root = project.root_dir.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    state.export_rx = Some(rx);
    state.is_exporting_game = true;
    state.log(LogLevel::Info, "Building the selected project profile...");
    state.job_system.submit(move || {
        let result = BuildProfiles::load(&root).and_then(|cfg| build_selected(&root, &cfg));
        let msg = match result {
            Ok(b) => (
                LogLevel::Ok,
                format!(
                    "Project build: {} ({} assets).",
                    b.directory.display(),
                    b.asset_count
                ),
            ),
            Err(e) => (LogLevel::Warn, format!("Project build failed: {e:#}")),
        };
        let _ = tx.send(msg);
    });
}
