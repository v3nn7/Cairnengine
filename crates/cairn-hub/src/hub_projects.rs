//! The project library and creation form share the same template picker.
//! Rendering returns actions so editing the catalogue never invalidates a row.

use std::path::{Path, PathBuf};

use cairn_tools::{ProjectTemplate, ScriptLanguage};
use rimgui::{
    HoveredFlags, Rect, StyleVar, Vec2, checkbox, im_col32, input_text_hint, set_tooltip,
};

use crate::hub_icons::{self, Icon, draw_git_icon};
use crate::hub_preview::{block, preview};
use crate::hub_search::fuzzy_score;
use crate::hub_templates::{HubTemplateInfo, all_templates};
use crate::hub_ui::{Button, Face::*, HubUi, fit, rect};
use crate::{HubCatalog, HubNav, ProjectMetaStore, RecentProject, template_from_hub};

#[derive(Default)]
pub struct ProjectBrowser {
    query: String,
    pins_only: bool,
    by_name: bool,
    show_presets: bool,
}

pub enum ProjectAction {
    Go(HubNav),
    Open(PathBuf),
    Run(PathBuf),
    Show(PathBuf),
    Pin(PathBuf),
    Remove(usize),
    Quick(&'static HubTemplateInfo),
    Use(&'static HubTemplateInfo),
    BrowseParent,
    BrowseExisting,
    Create,
    Import,
}

pub struct ProjectForm {
    pub name: String,
    pub parent: String,
    pub remote: String,
    pub auto_git: bool,
    pub template: ProjectTemplate,
    pub language: ScriptLanguage,
    pub existing_path: String,
}

impl ProjectBrowser {
    /// Keep original indices so removing an item after filtering or sorting
    /// always acts on the project the user clicked.
    fn rows(&self, catalog: &HubCatalog, meta: &ProjectMetaStore) -> Vec<usize> {
        let query = self.query.trim();
        let mut rows: Vec<_> = catalog
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| !self.pins_only || meta.is_pinned(&p.path))
            .filter(|(_, p)| fuzzy_score(query, &p.name).is_some())
            .map(|(i, _)| i)
            .collect();
        rows.sort_by_cached_key(|&i| {
            let p = &catalog.projects[i];
            (
                !meta.is_pinned(&p.path),
                self.by_name.then(|| p.name.to_lowercase()),
            )
        });
        rows
    }

    pub fn clear_filters(&mut self) {
        self.pins_only = false;
        self.query.clear();
    }

    pub fn draw(
        &mut self,
        ui: &mut HubUi,
        catalog: &HubCatalog,
        meta: &ProjectMetaStore,
    ) -> Option<ProjectAction> {
        let pal = ui.pal;
        let p = ui.ctx.get_cursor_screen_pos().floor();
        let w = ui.ctx.get_content_region_avail().x.floor();
        let mut action = None;
        ui.label(Title, p + Vec2::new(0.0, 19.0), pal.col32_text, "Projects");

        let search = p + Vec2::new(0.0, 60.0);
        let field_w = w - 242.0;
        let field_h = ui.ctx.get_frame_height();
        ui.ctx.set_cursor_screen_pos(search);
        ui.ctx.set_next_item_width(field_w);
        ui.ctx.push_style_var_vec2(
            StyleVar::FramePadding,
            Vec2::new(36.0, ui.ctx.style.frame_padding.y),
        );
        input_text_hint(ui.ctx, "##search", "Search projects", &mut self.query, 64);
        ui.ctx.pop_style_var(1);
        Icon::Search.draw(
            ui.ctx.current_draw_list_mut(),
            search + Vec2::new(18.0, field_h / 2.0),
            pal.col32_text_muted,
        );
        if ui.button(
            "##pinned",
            rect(search + Vec2::new(w - 232.0, 0.0), 108.0, field_h),
            Icon::Pin,
            "Pinned",
            if self.pins_only {
                Button::Selected
            } else {
                Button::Secondary
            },
        ) {
            self.pins_only = !self.pins_only;
        }
        if ui.button(
            "##order",
            rect(search + Vec2::new(w - 114.0, 0.0), 114.0, field_h),
            Icon::Sort,
            if self.by_name { "Name" } else { "Recent" },
            Button::Secondary,
        ) {
            self.by_name = !self.by_name;
        }
        if ui.ctx.is_item_hovered(HoveredFlags::NONE) {
            set_tooltip(
                ui.ctx,
                if self.by_name {
                    "Sort by recency"
                } else {
                    "Sort by name"
                },
            );
        }
        if ui.button(
            "##open",
            rect(p + Vec2::new(w - 290.0, 0.0), 138.0, 38.0),
            Icon::Folder,
            "Open project",
            Button::Secondary,
        ) {
            action = Some(ProjectAction::Go(HubNav::Open));
        }
        if ui.button(
            "##new",
            rect(p + Vec2::new(w - 140.0, 0.0), 140.0, 38.0),
            Icon::Add,
            "New project",
            Button::Primary,
        ) {
            action = Some(ProjectAction::Go(HubNav::Create));
        }

        let rows = self.rows(catalog, meta);
        let head = p + Vec2::new(0.0, 126.0);
        ui.label(
            Small,
            head + Vec2::new(12.0, 0.0),
            pal.col32_text_muted,
            &format!("PROJECTS  ({})", rows.len()),
        );
        if !rows.is_empty() {
            ui.label(
                Small,
                head + Vec2::new(w - 304.0, 0.0),
                pal.col32_text_muted,
                "ENGINE",
            );
            ui.label(
                Small,
                head + Vec2::new(w - 214.0, 0.0),
                pal.col32_text_muted,
                "ACTIONS",
            );
        }
        let mut pos = head + Vec2::new(0.0, 18.0);
        ui.line(pos, w);
        if rows.is_empty() {
            let empty = catalog.projects.is_empty();
            ui.label(
                Heading,
                pos + Vec2::new(14.0, 54.0),
                pal.col32_text,
                if empty {
                    "Create your first project"
                } else {
                    "No matching projects"
                },
            );
            ui.label(
                Body,
                pos + Vec2::new(14.0, 82.0),
                pal.col32_text_muted,
                if empty {
                    "Start with a template below or open an existing project."
                } else {
                    "Try a different name or clear the filters."
                },
            );
            if !empty
                && ui.button(
                    "##clear",
                    rect(pos + Vec2::new(w - 135.0, 50.0), 130.0, 34.0),
                    Icon::Close,
                    "Clear filters",
                    Button::Secondary,
                )
            {
                self.clear_filters();
            }
            pos.y += 142.0;
            ui.line(pos, w);
        }
        for index in rows {
            let project = &catalog.projects[index];
            let area = rect(pos, w, 70.0);
            if area.max.y > 0.0 && area.min.y < ui.ctx.io.display_size.y {
                ui.ctx.push_id_int(index as i32);
                if let Some(request) =
                    project_row(ui, area, project, index, meta.is_pinned(&project.path))
                {
                    action = Some(request);
                }
                ui.ctx.pop_id();
            }
            pos.y += area.height();
        }

        pos.y += 36.0;
        ui.label(Heading, pos, pal.col32_text, "Starter templates");
        if ui.button(
            "##presets",
            rect(pos + Vec2::new(w - 155.0, -16.0), 155.0, 32.0),
            if self.show_presets {
                Icon::Back
            } else {
                Icon::Arrow
            },
            if self.show_presets {
                "Show fewer"
            } else {
                "Show all presets"
            },
            Button::Quiet,
        ) {
            self.show_presets = !self.show_presets;
        }
        pos.y += 26.0;
        ui.ctx.push_id_str("##starters");
        if let Some(request) = templates(ui, rect(pos, w, CARD_HEIGHT), None) {
            action = Some(request);
        }
        ui.ctx.pop_id();
        pos.y += CARD_HEIGHT;
        if self.show_presets {
            pos.y += 28.0;
            ui.label(
                Body,
                pos,
                pal.col32_text_muted,
                "Additional presets use the 3D Cairn Demo scene.",
            );
            pos.y += 20.0;
            for tpl in all_templates().iter().filter(|t| !is_scene(t)) {
                ui.ctx.push_id_str(tpl.id);
                ui.line(pos, w);
                ui.label(Body, pos + Vec2::new(12.0, 26.0), pal.col32_text, tpl.title);
                if ui.button(
                    "##use",
                    rect(pos + Vec2::new(w - 228.0, 9.0), 100.0, 34.0),
                    Icon::Add,
                    "Use",
                    Button::Secondary,
                ) {
                    action = Some(ProjectAction::Use(tpl));
                }
                if ui.button(
                    "##quick",
                    rect(pos + Vec2::new(w - 118.0, 9.0), 118.0, 34.0),
                    Icon::Play,
                    "Launch",
                    Button::Secondary,
                ) {
                    action = Some(ProjectAction::Quick(tpl));
                }
                ui.ctx.pop_id();
                pos.y += 52.0;
            }
        }
        ui.ctx.set_cursor_screen_pos(pos);
        ui.ctx.dummy(Vec2::new(w, 1.0));
        action
    }
}

fn project_row(
    ui: &mut HubUi,
    area: Rect,
    project: &RecentProject,
    index: usize,
    pinned: bool,
) -> Option<ProjectAction> {
    let p = area.min;
    let w = area.width();
    let pal = ui.pal;
    let missing = !project.path.is_dir();
    let git = !missing && project.path.join(".git").exists();
    let info = rect(p + Vec2::new(0.0, 1.0), w - 224.0, area.height() - 2.0);
    let (open, hovered) = ui.hit("##project", info);
    if hovered {
        ui.fill(info, pal.col32_bg_card, 6.0);
    }
    let color = if missing {
        pal.col32_warning
    } else {
        // Keep a project's swatch stable while filtering and reordering.
        let colors = [
            im_col32(233, 161, 211, 255),
            ui.accent(),
            im_col32(111, 212, 195, 255),
            im_col32(242, 172, 129, 255),
        ];
        let key = project
            .name
            .bytes()
            .fold(0usize, |sum, b| sum.wrapping_add(b as usize));
        colors[key % colors.len()]
    };
    ui.fill(
        rect(p + Vec2::new(12.0, 15.0), 40.0, 40.0),
        hub_icons::scale_alpha(color, 0.14),
        8.0,
    );
    block(
        ui.ctx.current_draw_list_mut(),
        p + Vec2::new(32.0, 30.0),
        11.0,
        11.0,
        [
            color,
            hub_icons::scale_alpha(color, 0.72),
            hub_icons::scale_alpha(color, 0.44),
        ],
    );

    let name_w = w - 385.0;
    let title = fit(
        &ui.ctx.fonts,
        &project.name,
        name_w
            - if missing {
                70.0
            } else if git {
                28.0
            } else {
                0.0
            },
    );
    let text_pos = p + Vec2::new(66.0, 24.0);
    ui.label(Body, text_pos, pal.col32_text, &title);
    let badge = text_pos + Vec2::new(ui.ctx.fonts.calc_text_size(&title).x + 12.0, 0.0);
    if missing {
        ui.label(Small, badge, pal.col32_warning, "Missing");
    } else if git {
        draw_git_icon(
            ui.ctx.current_draw_list_mut(),
            badge,
            16.0,
            pal.col32_text_muted,
        );
    }
    let path = project.path.to_string_lossy();
    ui.label(
        Small,
        p + Vec2::new(66.0, 46.0),
        pal.col32_text_muted,
        &fit(&ui.fonts.small, &path, name_w),
    );
    ui.label(
        Body,
        p + Vec2::new(w - 304.0, 35.0),
        pal.col32_text_muted,
        &fit(&ui.ctx.fonts, &project.engine_version, 76.0),
    );
    if hovered && (title != project.name || ui.fonts.small.calc_text_size(&path).x > name_w) {
        set_tooltip(ui.ctx, &format!("{}\n{}", project.name, path));
    }

    let row = p + Vec2::new(w - 222.0, 19.0);
    let mut result = None;
    if ui.button(
        "##edit",
        rect(row, 68.0, 32.0),
        Icon::None,
        "Open",
        if missing {
            Button::Disabled
        } else {
            Button::Secondary
        },
    ) || (open && !missing)
    {
        result = Some(ProjectAction::Open(project.path.clone()));
    }
    for (i, (icon, tip)) in [
        (Icon::Play, "Run project"),
        (Icon::Folder, "Show in folder"),
        (Icon::Pin, if pinned { "Unpin" } else { "Pin to top" }),
        (Icon::Close, "Remove from list"),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = if missing && i < 2 {
            Button::Disabled
        } else if icon == Icon::Pin && pinned {
            Button::Selected
        } else {
            Button::Quiet
        };
        if ui.button(
            tip,
            rect(row + Vec2::new(78.0 + i as f32 * 36.0, 0.0), 32.0, 32.0),
            icon,
            "",
            kind,
        ) {
            result = Some(match icon {
                Icon::Play => ProjectAction::Run(project.path.clone()),
                Icon::Folder => ProjectAction::Show(project.path.clone()),
                Icon::Pin => ProjectAction::Pin(project.path.clone()),
                _ => ProjectAction::Remove(index),
            });
        }
        if kind != Button::Disabled && ui.ctx.is_item_hovered(HoveredFlags::NONE) {
            set_tooltip(ui.ctx, tip);
        }
    }
    ui.line(p + Vec2::new(0.0, area.height()), w);
    result
}

const CARD_HEIGHT: f32 = 144.0;

fn is_scene(tpl: &HubTemplateInfo) -> bool {
    matches!(tpl.id, "cairn-3d-demo" | "empty-3d-world" | "playground")
}

fn templates(
    ui: &mut HubUi,
    area: Rect,
    current: Option<ProjectTemplate>,
) -> Option<ProjectAction> {
    let pal = ui.pal;
    let w = area.width();
    let h = area.height();
    let caption_y = h - 58.0;
    let gap = if w < 650.0 { 8.0 } else { 14.0 };
    let card_w = ((w - gap * 2.0) / 3.0).floor();
    let mut action = None;
    for (idx, tpl) in all_templates().iter().filter(|t| is_scene(t)).enumerate() {
        let scene = template_from_hub(tpl);
        let selected = current == Some(scene);
        let pos = area.min + Vec2::new(idx as f32 * (card_w + gap), 0.0);
        let card = rect(pos, card_w, h);
        let launch_w = if current.is_none() { 40.0 } else { 0.0 };
        let (clicked, hover) = ui.hit(tpl.id, rect(pos, card_w, caption_y));
        ui.ctx.push_id_str(tpl.id);
        let (label_click, label_hover) = ui.hit(
            "##select",
            rect(
                pos + Vec2::new(0.0, caption_y),
                card_w - launch_w,
                h - caption_y,
            ),
        );
        ui.ctx.pop_id();
        let hover = hover || label_hover;
        if clicked || label_click {
            action = Some(ProjectAction::Use(tpl));
        }
        ui.fill(
            card,
            if selected || hover {
                pal.col32_bg_card_hover
            } else {
                pal.col32_bg_card
            },
            8.0,
        );
        preview(
            ui.ctx.current_draw_list_mut(),
            rect(pos + Vec2::new(5.0, 5.0), card_w - 10.0, caption_y - 9.0),
            scene,
        );
        ui.outline(
            card,
            if selected || hover {
                ui.accent()
            } else {
                pal.col32_border
            },
            8.0,
        );
        let inset = if card_w < 200.0 { 9.0 } else { 14.0 };
        let label_w = card_w - inset * 2.0 - launch_w;
        ui.label(
            Body,
            pos + Vec2::new(inset, caption_y + 16.0),
            pal.col32_text,
            &fit(&ui.ctx.fonts, tpl.title, label_w),
        );
        let description = match scene {
            ProjectTemplate::Cairn3DDemo => "Monoliths and sky",
            ProjectTemplate::Empty3DWorld => "A blank scene",
            ProjectTemplate::Playground => "Cubes and triggers",
        };
        ui.label(
            Small,
            pos + Vec2::new(inset, caption_y + 38.0),
            pal.col32_text_muted,
            &fit(&ui.fonts.small, description, label_w),
        );
        if selected {
            let center = pos + Vec2::new(card_w - 24.0, 24.0);
            let accent = ui.accent();
            let dl = ui.ctx.current_draw_list_mut();
            dl.add_circle_filled_ex(center, 12.0, accent, 24);
            Icon::Check.draw(dl, center, pal.col32_bg_deep);
        } else if current.is_none() {
            ui.ctx.push_id_str(tpl.id);
            if ui.button(
                "##launch",
                rect(pos + Vec2::new(card_w - 40.0, caption_y + 10.0), 32.0, 32.0),
                Icon::Play,
                "",
                Button::Secondary,
            ) {
                action = Some(ProjectAction::Quick(tpl));
            }
            if ui.ctx.is_item_hovered(HoveredFlags::NONE) {
                set_tooltip(ui.ctx, "Create and launch immediately");
            }
            ui.ctx.pop_id();
        }
    }
    action
}

impl ProjectForm {
    pub fn destination(&self) -> Result<PathBuf, &'static str> {
        let name = self.name.trim();
        if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\\', ':']) {
            return Err("Enter a project name without a path.");
        }
        if self.parent.trim().is_empty() {
            return Err("Choose a parent folder.");
        }
        let target = Path::new(self.parent.trim()).join(name);
        if target.join("project.cairn").exists()
            || target.join("scenes/main.cairn_scene.json").exists()
        {
            return Err("This project already exists. Choose another name or open the project.");
        }
        Ok(target)
    }

    pub fn draw(
        &mut self,
        ui: &mut HubUi,
        page: HubNav,
        picking: bool,
        catalog: &HubCatalog,
        meta: &ProjectMetaStore,
    ) -> Option<ProjectAction> {
        let pal = ui.pal;
        let p = ui.ctx.get_cursor_screen_pos().floor();
        let w = ui.ctx.get_content_region_avail().x.floor().min(1000.0);
        let mut action = None;
        let creating = page == HubNav::Create;
        ui.label(
            Title,
            p + Vec2::new(0.0, 19.0),
            pal.col32_text,
            if creating {
                "New project"
            } else {
                "Open project"
            },
        );
        if ui.button(
            "##back",
            rect(p + Vec2::new(w - 116.0, 0.0), 116.0, 38.0),
            Icon::Back,
            "Projects",
            Button::Quiet,
        ) {
            action = Some(ProjectAction::Go(HubNav::Projects));
        }
        if creating
            && ui.button(
                "##script_language",
                rect(p + Vec2::new(w - 274.0, 0.0), 148.0, 38.0),
                Icon::None,
                &format!("Scripts: {}", self.language.label()),
                Button::Secondary,
            )
        {
            self.language = self.language.other();
        }
        let compact = ui.ctx.io.display_size.y < 660.0;
        let mut pos = p + Vec2::new(0.0, if compact { 54.0 } else { 76.0 });
        if creating {
            let height = if compact { 110.0 } else { CARD_HEIGHT };
            if !compact {
                ui.label(Heading, pos, pal.col32_text, "Choose a template");
                pos.y += 24.0;
            }
            if let Some(ProjectAction::Use(tpl)) =
                templates(ui, rect(pos, w, height), Some(self.template))
            {
                self.template = template_from_hub(tpl);
            }
            pos.y += height + if compact { 20.0 } else { 32.0 };
            ui.label(Body, pos, pal.col32_text, "Project name");
            ui.ctx.set_cursor_screen_pos(pos + Vec2::new(0.0, 16.0));
            ui.ctx.set_next_item_width(w);
            input_text_hint(ui.ctx, "##name", "MyCairnProject", &mut self.name, 64);
            pos.y += if compact { 68.0 } else { 78.0 };
        }

        let (text, path, hint) = if creating {
            ("Location", &mut self.parent, "Select a parent folder")
        } else {
            (
                "Project folder or project.cairn file",
                &mut self.existing_path,
                "Paste a path or browse for a project folder",
            )
        };
        ui.label(Body, pos, pal.col32_text, text);
        pos.y += 16.0;
        ui.ctx.set_cursor_screen_pos(pos);
        ui.ctx.set_next_item_width(w - 126.0);
        input_text_hint(ui.ctx, "##path", hint, path, 1024);
        let field_h = ui.ctx.get_frame_height();
        if ui.button(
            "##browse",
            rect(pos + Vec2::new(w - 114.0, 0.0), 114.0, field_h),
            Icon::Folder,
            if picking { "Opening..." } else { "Browse" },
            if picking {
                Button::Disabled
            } else {
                Button::Secondary
            },
        ) {
            action = Some(if creating {
                ProjectAction::BrowseParent
            } else {
                ProjectAction::BrowseExisting
            });
        }
        pos.y += field_h + 18.0;
        let destination = if creating {
            self.destination()
        } else if self.existing_path.trim().is_empty() {
            Err("Select a project to continue.")
        } else {
            Ok(PathBuf::from(self.existing_path.trim()))
        };
        let (ink, preview) = match &destination {
            Ok(path) => (pal.col32_text_muted, path.display().to_string()),
            Err(message) if !creating => (pal.col32_text_muted, message.to_string()),
            Err(message) => (pal.col32_warning, message.to_string()),
        };
        ui.label(Small, pos, ink, &fit(&ui.fonts.small, &preview, w));
        pos.y += 28.0;
        if creating {
            ui.ctx.set_cursor_screen_pos(pos + Vec2::new(0.0, 7.0));
            ui.ctx
                .push_style_var_vec2(StyleVar::FramePadding, Vec2::new(6.0, 3.0));
            checkbox(ui.ctx, "Configure Git remote", &mut self.auto_git);
            ui.ctx.pop_style_var(1);
            if self.auto_git {
                ui.ctx.set_cursor_screen_pos(pos + Vec2::new(218.0, 0.0));
                ui.ctx.set_next_item_width(w - 218.0);
                input_text_hint(
                    ui.ctx,
                    "##remote",
                    "Optional origin URL",
                    &mut self.remote,
                    240,
                );
            }
            pos.y += field_h + if compact { 12.0 } else { 22.0 };
        }
        ui.line(pos, w);
        pos.y += if compact { 12.0 } else { 20.0 };
        if ui.button(
            "##submit",
            rect(pos + Vec2::new(w - 186.0, 0.0), 186.0, 40.0),
            if creating { Icon::Add } else { Icon::Launch },
            if creating {
                "Create and open"
            } else {
                "Add and open"
            },
            if destination.is_err() || picking {
                Button::Disabled
            } else {
                Button::Primary
            },
        ) {
            action = Some(if creating {
                ProjectAction::Create
            } else {
                ProjectAction::Import
            });
        }
        if ui.button(
            "##switch",
            rect(pos, 174.0, 40.0),
            if creating { Icon::Folder } else { Icon::Add },
            if creating {
                "Open existing"
            } else {
                "New project"
            },
            Button::Quiet,
        ) {
            action = Some(ProjectAction::Go(if creating {
                HubNav::Open
            } else {
                HubNav::Create
            }));
        }
        if !creating && !catalog.projects.is_empty() {
            pos.y += 88.0;
            ui.label(Heading, pos, pal.col32_text, "Recent projects");
            pos.y += 24.0;
            ui.line(pos, w);
            for (index, project) in catalog.projects.iter().take(4).enumerate() {
                ui.ctx.push_id_int(index as i32);
                if let Some(request) = project_row(
                    ui,
                    rect(pos, w, 70.0),
                    project,
                    index,
                    meta.is_pinned(&project.path),
                ) {
                    action = Some(request);
                }
                ui.ctx.pop_id();
                pos.y += 70.0;
            }
            ui.ctx.set_cursor_screen_pos(pos);
            ui.ctx.dummy(Vec2::new(w, 1.0));
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub_theme::{HubThemePreset, apply_hub_theme, palette};
    use crate::hub_ui::HubFonts;
    use rimgui::{Cond, Context, FontAtlas, MouseButton, WindowFlags};

    #[test]
    fn pinning_search_and_name_sort_preserve_catalog_indices() {
        let projects = ["Zeta", "Orbit", "Alpha", "Nova"]
            .into_iter()
            .map(|name| RecentProject {
                name: name.into(),
                path: name.into(),
                engine_version: String::new(),
            })
            .collect();
        let catalog = HubCatalog { projects };
        let mut browser = ProjectBrowser::default();
        let mut meta = ProjectMetaStore::default();
        meta.toggle_pin("Nova");
        assert_eq!(browser.rows(&catalog, &meta), [3, 0, 1, 2]);
        browser.by_name = true;
        assert_eq!(browser.rows(&catalog, &meta), [3, 2, 1, 0]);
        browser.query = "a".into();
        assert_eq!(browser.rows(&catalog, &meta), [3, 2, 0]);
        browser.pins_only = true;
        assert_eq!(browser.rows(&catalog, &meta), [3]);
        browser.query = "nothing".into();
        assert!(browser.rows(&catalog, &meta).is_empty());
        browser.clear_filters();
        assert_eq!(browser.rows(&catalog, &meta), [3, 2, 1, 0]);
    }

    #[test]
    fn project_destination_is_a_single_folder_and_never_replaces_a_manifest() {
        let root = std::env::temp_dir().join(format!("cairn_form_{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut form = ProjectForm {
            parent: root.display().to_string(),
            name: "Demo".into(),
            remote: String::new(),
            auto_git: false,
            template: ProjectTemplate::Playground,
            language: ScriptLanguage::NEW_PROJECT,
            existing_path: String::new(),
        };
        assert_eq!(form.destination().unwrap(), root.join("Demo"));
        std::fs::create_dir(root.join("Demo")).unwrap();
        let manifest = root.join("Demo/project.cairn");
        std::fs::write(&manifest, "{}").unwrap();
        for name in ["Demo", "..", " ", "A/B", r"A\B", "D:relative"] {
            form.name = name.into();
            assert!(form.destination().is_err());
        }
        std::fs::remove_file(manifest).unwrap();
        std::fs::remove_dir(root.join("Demo")).unwrap();
        std::fs::remove_dir(root).unwrap();
    }

    #[test]
    fn compact_form_selects_a_template_on_the_first_click_after_typing() {
        let theme = HubThemePreset::Obsidian;
        let mut ctx = Context::new();
        apply_hub_theme(&mut ctx, theme);
        ctx.io.display_size = Vec2::new(760.0, 540.0);
        ctx.style.window_padding = Vec2::new(28.0, 24.0);
        let fonts = HubFonts {
            small: FontAtlas::new(),
            heading: FontAtlas::new(),
            title: FontAtlas::new(),
        };
        let mut form = ProjectForm {
            name: "Test".into(),
            parent: std::env::temp_dir().display().to_string(),
            remote: String::new(),
            auto_git: true,
            template: ProjectTemplate::Cairn3DDemo,
            language: ScriptLanguage::NEW_PROJECT,
            existing_path: String::new(),
        };
        let mut frame = |x, y, down| {
            ctx.add_mouse_pos_event(x, y);
            ctx.add_mouse_button_event(MouseButton::Left, down);
            ctx.new_frame();
            crate::hub_ui::prepare_input(&mut ctx);
            ctx.set_next_window_pos(Vec2::new(160.0, 0.0), Cond::ALWAYS);
            ctx.set_next_window_size(Vec2::new(600.0, 516.0), Cond::ALWAYS);
            ctx.begin_ex(
                "Create",
                None,
                WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE,
            );
            let mut ui = HubUi {
                ctx: &mut ctx,
                fonts: &fonts,
                pal: palette(theme),
            };
            form.draw(
                &mut ui,
                HubNav::Create,
                false,
                &HubCatalog::default(),
                &ProjectMetaStore::default(),
            );
            ctx.end();
            ctx.render();
            assert_eq!(ctx.windows[0].scroll_max.y, 0.0);
            (ctx.input_text_id.is_valid(), form.template)
        };
        frame(0.0, 0.0, false);
        frame(230.0, 237.0, true);
        assert!(frame(230.0, 237.0, false).0);
        frame(455.0, 110.0, true);
        assert_eq!(frame(455.0, 110.0, false).1, ProjectTemplate::Empty3DWorld);
    }

    #[test]
    fn browser_clicks_dispatch_to_the_correct_action_even_after_search_focus() {
        let mut ctx = Context::new();
        let theme = HubThemePreset::Obsidian;
        apply_hub_theme(&mut ctx, theme);
        ctx.io.display_size = Vec2::new(850.0, 650.0);
        let fonts = HubFonts {
            small: FontAtlas::new(),
            heading: FontAtlas::new(),
            title: FontAtlas::new(),
        };
        let mut browser = ProjectBrowser::default();
        let mut frame = |x, y, down| {
            ctx.add_mouse_pos_event(x, y);
            ctx.add_mouse_button_event(MouseButton::Left, down);
            ctx.new_frame();
            crate::hub_ui::prepare_input(&mut ctx);
            ctx.set_next_window_pos(Vec2::ZERO, Cond::ALWAYS);
            ctx.set_next_window_size(ctx.io.display_size, Cond::ALWAYS);
            ctx.begin_ex(
                "Library",
                None,
                WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE,
            );
            let mut ui = HubUi {
                ctx: &mut ctx,
                fonts: &fonts,
                pal: palette(theme),
            };
            let result = browser.draw(
                &mut ui,
                &HubCatalog::default(),
                &ProjectMetaStore::default(),
            );
            ctx.end();
            ctx.render();
            result
        };
        frame(0.0, 0.0, false);
        frame(60.0, 85.0, true);
        frame(60.0, 85.0, false);
        frame(790.0, 30.0, true);
        assert!(matches!(
            frame(790.0, 30.0, false),
            Some(ProjectAction::Go(HubNav::Create))
        ));
        frame(600.0, 30.0, true);
        assert!(matches!(
            frame(600.0, 30.0, false),
            Some(ProjectAction::Go(HubNav::Open))
        ));
        frame(85.0, 395.0, true);
        assert!(matches!(
            frame(85.0, 395.0, false),
            Some(ProjectAction::Use(_))
        ));
        frame(250.0, 468.0, true);
        assert!(matches!(
            frame(250.0, 468.0, false),
            Some(ProjectAction::Quick(_))
        ));
    }
}
