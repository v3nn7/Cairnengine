//! Expanded starter template catalog for Cairn Hub.
//!
//! Provides static metadata and search/filtering helpers for the starter
//! templates displayed in the Cairn Hub launcher.

/// Metadata describing a starter project template in Cairn Hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HubTemplateInfo {
    /// Stable kebab-case identifier for the template.
    pub id: &'static str,
    /// Display title shown on the template card.
    pub title: &'static str,
    /// Short one-line summary describing what the template includes.
    pub subtitle: &'static str,
    /// Default project/preset name used when creating a project from this template.
    pub preset_name: &'static str,
    /// Accent color `[r, g, b]` for the template card badge.
    pub accent_rgb: [u8; 3],
    /// Searchable keywords and capability tags associated with the template.
    pub tags: &'static [&'static str],
    /// Whether this template initializes a minimal empty 3D world rather than a populated demo.
    pub is_empty_world: bool,
}

const TEMPLATES: [HubTemplateInfo; 7] = [
    HubTemplateInfo {
        id: "cairn-3d-demo",
        title: "3D Cairn Demo",
        subtitle: "Monoliths, studio grid & PBR sky.",
        preset_name: "Cairn3DDemo",
        accent_rgb: [47, 116, 192],
        tags: &["3d", "demo", "pbr", "sky", "monoliths", "starter"],
        is_empty_world: false,
    },
    HubTemplateInfo {
        id: "empty-3d-world",
        title: "Empty 3D World",
        subtitle: "Minimal clean 3D scene manifest.",
        preset_name: "Empty3DWorld",
        accent_rgb: [56, 118, 92],
        tags: &["3d", "empty", "blank", "minimal", "starter"],
        is_empty_world: true,
    },
    HubTemplateInfo {
        id: "mirror-pbr-showcase",
        title: "Mirror PBR Showcase",
        subtitle: "Reflective chrome, studio lighting & IBL testbed.",
        preset_name: "MirrorPbrShowcase",
        accent_rgb: [152, 108, 214],
        tags: &["pbr", "mirror", "ssr", "lighting", "materials", "showcase"],
        is_empty_world: false,
    },
    HubTemplateInfo {
        id: "fps-arena-starter",
        title: "FPS Arena Starter",
        subtitle: "First-person controller, physics colliders & target arena.",
        preset_name: "FpsArenaStarter",
        accent_rgb: [214, 96, 68],
        tags: &["fps", "action", "shooter", "physics", "arena", "controller"],
        is_empty_world: false,
    },
    HubTemplateInfo {
        id: "rust-scripting-sandbox",
        title: "Rust Scripting Sandbox",
        subtitle: "Hot-reloadable ECS behaviors, timers & debug gizmos.",
        preset_name: "RustScriptingSandbox",
        accent_rgb: [212, 146, 54],
        tags: &["rust", "scripting", "ecs", "sandbox", "gameplay"],
        is_empty_world: false,
    },
    HubTemplateInfo {
        id: "multiplayer-collab-base",
        title: "Multiplayer Collab Base",
        subtitle: "Replicated scene state, peer roles & session sync.",
        preset_name: "MultiplayerCollabBase",
        accent_rgb: [54, 174, 184],
        tags: &["multiplayer", "collab", "networking", "sync", "coop"],
        is_empty_world: false,
    },
    HubTemplateInfo {
        id: "playground",
        title: "Playground",
        subtitle: "100 HP camera, hazard, checkpoint, cube spawner.",
        preset_name: "Playground",
        accent_rgb: [72, 168, 112],
        tags: &[
            "playground",
            "gameplay",
            "health",
            "trigger",
            "checkpoint",
            "spawner",
            "prefab",
        ],
        is_empty_world: false,
    },
];

/// Returns all built-in starter templates in canonical display order.
pub fn all_templates() -> &'static [HubTemplateInfo] {
    &TEMPLATES
}

/// Filters starter templates by a case-insensitive search query.
///
/// Whitespace-separated terms are matched with AND semantics across `id`,
/// `title`, `subtitle`, `preset_name`, and `tags`. An empty or whitespace-only
/// query returns every template in canonical order.
pub fn filter_templates(query: &str) -> Vec<&'static HubTemplateInfo> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();

    if tokens.is_empty() {
        return TEMPLATES.iter().collect();
    }

    TEMPLATES
        .iter()
        .filter(|tpl| {
            tokens
                .iter()
                .all(|token| template_matches_token(tpl, token))
        })
        .collect()
}

fn template_matches_token(tpl: &HubTemplateInfo, token: &str) -> bool {
    contains_ascii_ignore_case(tpl.id, token)
        || contains_ascii_ignore_case(tpl.title, token)
        || contains_ascii_ignore_case(tpl.subtitle, token)
        || contains_ascii_ignore_case(tpl.preset_name, token)
        || tpl
            .tags
            .iter()
            .any(|tag| contains_ascii_ignore_case(tag, token))
}

fn contains_ascii_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    haystack.to_ascii_lowercase().contains(needle_lower)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_contains_seven_valid_unique_templates() {
        let templates = all_templates();
        assert_eq!(templates.len(), 7);

        let expected_titles = [
            "3D Cairn Demo",
            "Empty 3D World",
            "Mirror PBR Showcase",
            "FPS Arena Starter",
            "Rust Scripting Sandbox",
            "Multiplayer Collab Base",
            "Playground",
        ];
        let actual_titles: Vec<&str> = templates.iter().map(|t| t.title).collect();
        assert_eq!(actual_titles, expected_titles);

        let mut ids = HashSet::new();
        let mut presets = HashSet::new();
        for tpl in templates {
            assert!(!tpl.id.is_empty());
            assert!(!tpl.title.is_empty());
            assert!(!tpl.subtitle.is_empty());
            assert!(!tpl.preset_name.is_empty());
            assert!(!tpl.tags.is_empty());
            assert!(ids.insert(tpl.id), "duplicate template id: {}", tpl.id);
            assert!(
                presets.insert(tpl.preset_name),
                "duplicate preset_name: {}",
                tpl.preset_name
            );
        }

        let empty_world_count = templates.iter().filter(|t| t.is_empty_world).count();
        assert_eq!(empty_world_count, 1);
        assert!(
            templates
                .iter()
                .find(|t| t.title == "Empty 3D World")
                .expect("Empty 3D World present")
                .is_empty_world
        );
    }

    #[test]
    fn filter_empty_or_whitespace_returns_all() {
        assert_eq!(filter_templates("").len(), 7);
        assert_eq!(filter_templates("   \t\n  ").len(), 7);
    }

    #[test]
    fn filter_matches_title_subtitle_id_preset_and_tags_case_insensitively() {
        let by_title = filter_templates("mirror pbr");
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].title, "Mirror PBR Showcase");

        let by_subtitle = filter_templates("MONOLITHS");
        assert_eq!(by_subtitle.len(), 1);
        assert_eq!(by_subtitle[0].title, "3D Cairn Demo");

        let by_id = filter_templates("rust-scripting-sandbox");
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].title, "Rust Scripting Sandbox");

        let by_preset = filter_templates("FpsArenaStarter");
        assert_eq!(by_preset.len(), 1);
        assert_eq!(by_preset[0].title, "FPS Arena Starter");

        let by_tag = filter_templates("networking");
        assert_eq!(by_tag.len(), 1);
        assert_eq!(by_tag[0].title, "Multiplayer Collab Base");

        let playground = filter_templates("checkpoint spawner");
        assert_eq!(playground.len(), 1);
        assert_eq!(playground[0].id, "playground");
        assert_eq!(playground[0].preset_name, "Playground");
    }

    #[test]
    fn filter_handles_multi_token_and_no_matches() {
        let starter_matches = filter_templates("3d starter");
        let titles: Vec<&str> = starter_matches.iter().map(|t| t.title).collect();
        assert_eq!(titles, vec!["3D Cairn Demo", "Empty 3D World"]);

        let blank_match = filter_templates("empty manifest");
        assert_eq!(blank_match.len(), 1);
        assert_eq!(blank_match[0].title, "Empty 3D World");

        assert!(filter_templates("nonexistent-template-xyz").is_empty());
    }
}
