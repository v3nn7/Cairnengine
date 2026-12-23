//! Services and a tag popup for the existing rimgui Project cards.
//! See INTEGRATION.md for the frame lifecycle and runtime call sites.

mod catalog;
mod gpu;
mod previews;
mod query;
mod tags;

#[cfg(test)]
mod tests;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Result, ensure};
use rimgui::{Context, MouseButton, input_text_hint, small_button, text_disabled};

pub use catalog::Asset;
use catalog::{Catalog, ProjectApi, valid_path};

#[derive(Default)]
struct TagEdit {
    path: String,
    draft: String,
    error: Option<String>,
}

/// Create once per loaded project. Drop on project or renderer replacement.
pub struct AssetBrowserPlus {
    root: PathBuf,
    api: ProjectApi,
    catalog: Catalog,
    tags: Result<tags::Store>,
    edit: TagEdit,
    images: previews::Cache,
    compositor: gpu::Compositor,
}

impl AssetBrowserPlus {
    /// Pass the editor's existing list_asset_entries and documents::scene_asset.
    pub fn open(
        root: &Path,
        list: fn(&Path, &str) -> Vec<(u8, String)>,
        scene: fn(&str) -> bool,
    ) -> Result<Self> {
        let root = root.canonicalize()?;
        ensure!(root.is_dir(), "Invalid project root.");
        Ok(Self {
            tags: tags::Store::open(&root),
            root,
            api: ProjectApi { list, scene },
            catalog: Catalog::default(),
            edit: TagEdit::default(),
            images: previews::Cache::default(),
            compositor: gpu::Compositor::default(),
        })
    }

    /// Call once before drawing any cards, including when Project is collapsed.
    pub fn begin_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        renderer: &mut rimgui_wgpu::Renderer,
    ) {
        self.images.begin_frame(|id, pixels| {
            self.compositor
                .upload(device, queue, surface_format, renderer, id, pixels);
        });
    }

    /// Reuses the same immutable result slice until the query, scope, tags or files change.
    pub fn entries(&mut self, folder: &str, query: &str) -> Result<Arc<[Asset]>> {
        self.catalog
            .rows(&self.root, self.api, self.tags.as_ref().ok(), folder, query)
    }

    /// Wait for a snapshot before clearing a selection or showing an empty state.
    pub fn loading(&self) -> bool {
        self.catalog.loading()
    }

    /// Called after import or file notifications. The next entries() starts a fresh scan.
    pub fn refresh(&mut self) {
        self.catalog.refresh();
    }

    /// Explicit reload also retries failed textures and recovers from a repaired tag file.
    pub fn reload(&mut self) {
        self.refresh();
        self.tags = tags::Store::open(&self.root);
        self.edit = TagEdit::default();
        self.images = previews::Cache::default();
    }

    /// Request only visible image cards. Existing model_previews still handles GLB.
    pub fn thumbnail(&mut self, asset: &Asset) -> Option<u64> {
        self.images.request(&self.root, asset)
    }

    pub fn tags(&self, asset: &Asset) -> &[String] {
        self.tags
            .as_ref()
            .map_or(&[], |store| store.get(&asset.path))
    }

    /// Report damaged or unsupported tag files without disabling navigation.
    pub fn tag_error(&self) -> Option<&anyhow::Error> {
        self.tags.as_ref().err()
    }

    pub fn replace_tags(&mut self, asset: &Asset, draft: &str) -> Result<()> {
        ensure!(valid_path(&asset.path), "Invalid asset path.");
        let real = self.root.join(&asset.path).canonicalize()?;
        ensure!(
            real.starts_with(&self.root),
            "Asset is outside the project."
        );
        let store = self
            .tags
            .as_mut()
            .map_err(|err| anyhow::anyhow!("{err:#}"))?;
        store.replace(&asset.path, draft)?;
        self.catalog.refilter();
        Ok(())
    }

    /// Call immediately after the card's invisible button and its hover/click checks.
    /// Uses the last item's ID, so two files sharing a basename keep distinct drafts.
    pub fn tag_popup(&mut self, ctx: &mut Context, asset: &Asset) {
        let opening = ctx.is_item_clicked(MouseButton::Right);
        if !ctx.begin_popup_context_item(None) {
            return;
        }
        if opening || self.edit.path != asset.path {
            self.edit = TagEdit {
                path: asset.path.clone(),
                draft: self.tags(asset).join(", "),
                error: None,
            };
        }
        text_disabled(ctx, &asset.path);
        if let Err(err) = &self.tags {
            text_disabled(ctx, &format!("Cannot read asset tags: {err:#}"));
            if small_button(ctx, "Reload tags") {
                self.tags = tags::Store::open(&self.root);
                self.catalog.refilter();
                ctx.close_current_popup();
            }
        } else {
            ctx.set_next_item_width(260.0);
            input_text_hint(
                ctx,
                "##asset_tags",
                "Tags, separated by commas",
                &mut self.edit.draft,
                tags::EDIT_BYTES,
            );
            if small_button(ctx, "Save tags") {
                match self.replace_tags(asset, &self.edit.draft.clone()) {
                    Ok(()) => ctx.close_current_popup(),
                    Err(err) => self.edit.error = Some(format!("{err:#}")),
                }
            }
            ctx.same_line();
            if small_button(ctx, "Cancel") {
                ctx.close_current_popup();
            }
            if let Some(err) = &self.edit.error {
                text_disabled(ctx, err);
            }
        }
        ctx.end_popup();
    }
}
