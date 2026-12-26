use super::{EditorState, JobSystem, LogLevel};
use anyhow::{Context as _, Result};
use cairn_tools::next_48_async_asset_import::{ImportId, ImportOutcome, ImportQueue, Progress};
use cairn_tools::next_50_project_export::{ExportOptions, export_project};
use rimgui::{Context, small_button, text_disabled};
use std::path::Path;
pub(super) struct Pipeline {
    queue: Option<ImportQueue>,
    error: Option<String>,
    pending: Vec<(ImportId, String)>,
}
impl Pipeline {
    pub(super) fn new(root: Option<&Path>) -> Self {
        let mut p = Self {
            queue: None,
            error: None,
            pending: Vec::new(),
        };
        if let Some(root) = root {
            match ImportQueue::new(root, |bytes| {
                let mesh = cairn_render::gltf_import::import_gltf_bytes(bytes, None)?;
                let mut warnings = mesh.warnings;
                if warnings
                    .iter()
                    .any(|w| w == "Static import ignores animations")
                {
                    match cairn_render::inspect_embedded_skin_clip(bytes, mesh.parts.len()) {
                        Ok(info) => {
                            warnings.retain(|w| w != "Static import ignores skins" && w != "Static import ignores animations");
                            if info.clip_count > 1 {
                                warnings.push(format!("Scene playback uses first skeletal clip ({} total); other clips not selected by this importer.", info.clip_count));
                            }
                        }
                        Err(err) => warnings.push(format!("No compatible embedded skeletal clip; scene placement will use static geometry ({err:#}).")),
                    }
                }
                Ok(warnings)
            }) {
                Ok(q) => p.queue = Some(q),
                Err(e) => p.error = Some(format!("{e:#}")),
            }
        }
        p
    }
    pub(super) fn enqueue(&mut self, jobs: &JobSystem, source: &Path) -> Result<()> {
        let queue = self.queue.as_ref().with_context(|| {
            self.error
                .as_deref()
                .unwrap_or("Open a project before importing models.")
                .to_owned()
        })?;
        let id = queue.enqueue(jobs, source)?;
        self.pending.push((
            id,
            source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
        ));
        Ok(())
    }
    pub(super) fn poll(&mut self) -> Vec<(LogLevel, String, Option<String>)> {
        let mut out = Vec::new();
        if let Some(q) = &self.queue {
            while let Some(done) = q.try_recv() {
                self.pending.retain(|(id, _)| *id != done.id);
                match done.outcome {
                    ImportOutcome::Imported {
                        relative_path,
                        report,
                    } => {
                        for w in &report.warnings {
                            out.push((LogLevel::Warn, w.clone(), None));
                        }
                        out.push((
                            LogLevel::Ok,
                            format!(
                                "Imported {relative_path}: {} meshes, {} triangles.",
                                report.meshes, report.triangles
                            ),
                            Some(relative_path),
                        ))
                    }
                    ImportOutcome::Cancelled => out.push((
                        LogLevel::Info,
                        format!("Import cancelled: {}", done.source.display()),
                        None,
                    )),
                    ImportOutcome::Failed(e) => {
                        out.push((LogLevel::Warn, format!("Import failed: {e:#}"), None))
                    }
                }
            }
        }
        out
    }
    pub(super) fn show(&self, ctx: &mut Context) {
        if let Some(e) = &self.error {
            text_disabled(ctx, &format!("Importer unavailable: {e}"));
        }
        let Some(q) = &self.queue else { return };
        for (id, name) in &self.pending {
            if let Some(progress) = q.progress(*id) {
                let label = match progress {
                    Progress::Writing { written, total } => format!("Writing {written}/{total} B"),
                    other => format!("{other:?}"),
                };
                text_disabled(ctx, &format!("Import: {name} | {label}"));
                ctx.same_line();
                if small_button(ctx, &format!("Cancel##{id:?}")) {
                    q.cancel(*id);
                }
            }
        }
    }
}
pub(super) fn export_saved(state: &mut EditorState) {
    if state.is_exporting_game {
        return;
    }
    if state.is_playing || state.dirty || state.document.active.is_none() {
        state.log(
            LogLevel::Warn,
            "Save the scene and stop Play before exporting.",
        );
        return;
    }
    let Some(project) = state.project.as_ref() else {
        state.log(LogLevel::Warn, "Open a project before exporting.");
        return;
    };
    let root = project.root_dir.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    state.export_rx = Some(rx);
    state.is_exporting_game = true;
    state.log(
        LogLevel::Info,
        "Packaging the saved entry scene and its referenced assets...",
    );
    state.job_system.submit(move || {
        let result = (|| -> Result<String> {
            let root = root.canonicalize()?;
            let dir = root.join("export");
            std::fs::create_dir_all(&dir)?;
            let dir = dir.canonicalize()?;
            anyhow::ensure!(
                dir.starts_with(&root),
                "Export directory is outside this project."
            );
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let output = dir.join(format!("project-{id}"));
            let pkg = export_project(&root, &output, ExportOptions::default())?;
            Ok(format!(
                "Project package: {} ({} assets, entry: {}).",
                output.display(),
                pkg.manifest().assets.len(),
                pkg.manifest().entry_scene
            ))
        })();
        let msg = match result {
            Ok(m) => (LogLevel::Ok, m),
            Err(e) => (LogLevel::Warn, format!("Project packaging failed: {e:#}")),
        };
        let _ = tx.send(msg);
    });
}
