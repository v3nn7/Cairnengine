use super::*;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cairn_abp_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        fs::create_dir(project.0.join("models")).unwrap();
        for name in [
            "models/City Gate.glb",
            "models/Gate.glb",
            "models/Gate Wide.glb",
            "Main.cairn",
            "project.cairn",
            "Gate.wav",
            "Water.wgsl",
            "broken.png",
        ] {
            fs::write(project.0.join(name), b"fixture").unwrap();
        }
        project.png(2, 1, [16, 32, 64, 128]);
        project
    }

    fn png(&self, width: u32, height: u32, pixel: [u8; 4]) {
        let file = fs::File::create(self.0.join("Gate.png")).unwrap();
        PngEncoder::new(file)
            .write_image(
                &pixel.repeat((width * height) as usize),
                width,
                height,
                ExtendedColorType::Rgba8,
            )
            .unwrap();
    }

    fn open(&self) -> AssetBrowserPlus {
        // Same callback contracts as main.rs, independent of the full editor.
        AssetBrowserPlus::open(
            &self.0,
            |root, folder| {
                let names: &[(u8, &str)] = match folder {
                    "" => &[
                        (0, "models/"),
                        (1, "Main.cairn"),
                        (1, "project.cairn"),
                        (6, "Gate.wav"),
                        (3, "Gate.png"),
                        (3, "broken.png"),
                        (3, "Water.wgsl"),
                    ],
                    "models" => &[
                        (5, "models/City Gate.glb"),
                        (5, "models/Gate.glb"),
                        (5, "models/Gate Wide.glb"),
                    ],
                    _ => &[],
                };
                names
                    .iter()
                    .filter(|(_, path)| root.join(path).exists())
                    .map(|(kind, path)| (*kind, path.to_string()))
                    .collect()
            },
            |name| name == "Main.cairn",
        )
        .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rows(browser: &mut AssetBrowserPlus, folder: &str, query: &str) -> Arc<[Asset]> {
    let start = Instant::now();
    loop {
        let rows = browser.entries(folder, query).unwrap();
        if !browser.loading() {
            return rows;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "scan timed out");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn scopes_queries_ranking_and_project_actions_preserve_original_paths() {
    let project = Project::new();
    let mut browser = project.open();
    let initial = rows(&mut browser, "", "");
    assert_eq!(initial[0].path, "models/");
    assert_eq!(initial[0].kind, 0);
    assert!(Arc::ptr_eq(&initial, &rows(&mut browser, "", "")));
    assert!(rows(&mut browser, "", "type:model").is_empty());
    assert_eq!(rows(&mut browser, "", "type:scene")[0].path, "Main.cairn");
    assert_eq!(rows(&mut browser, "", "type:shader")[0].path, "Water.wgsl");
    let found = rows(&mut browser, "", r#"in:tree ext:.GLB "gate" -wide"#);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].path, "models/Gate.glb");
    assert_eq!(found[1].path, "models/City Gate.glb");
    assert_eq!(found[1].kind, 5);
    assert!(browser.thumbnail(&found[1]).is_none());
    assert_eq!(
        rows(&mut browser, "models", r#"path:models\ "city gate""#).len(),
        1
    );
    assert_eq!(
        rows(&mut browser, "models", "in:project type:audio")[0].path,
        "Gate.wav"
    );
    assert!(rows(&mut browser, "models", "in:tree type:audio").is_empty());
    assert!(browser.entries("../outside", "").is_err());
}

#[test]
fn tags_persist_refilter_and_stay_with_the_correct_project() {
    let project = Project::new();
    let mut browser = project.open();
    let gate = rows(&mut browser, "models", "name:gate.glb")[0].clone();
    assert!(rows(&mut browser, "models", "#żółć").is_empty());
    browser
        .replace_tags(&gate, "ŻÓŁĆ,  #żółć, North Gate")
        .unwrap();
    assert_eq!(rows(&mut browser, "models", "#żółć").len(), 1);
    assert_eq!(browser.tags(&gate), ["north gate", "żółć"]);
    let mut reopened = project.open();
    let result = rows(
        &mut reopened,
        "",
        r#"in:project #ŻÓŁĆ tag:"north gate" -tag:wip"#,
    );
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].path, gate.path);
    assert!(rows(&mut reopened, "models", "tag:north").is_empty());
    assert!(rows(&mut Project::new().open(), "", "in:project #żółć").is_empty());
    reopened.replace_tags(&gate, "").unwrap();
    assert!(project.open().tags(&gate).is_empty());
}

#[test]
fn invalid_or_concurrently_modified_metadata_is_not_overwritten() {
    let project = Project::new();
    let mut a = project.open();
    let mut b = project.open();
    let files = rows(&mut a, "", "ext:png");
    a.replace_tags(&files[0], "new").unwrap();
    b.replace_tags(&files[1], "unrelated").unwrap();
    assert_eq!(b.tags(&files[0]), ["new"]);
    a.replace_tags(&files[0], "edited").unwrap();
    assert!(b.replace_tags(&files[0], "outdated").is_err());
    assert_eq!(project.open().tags(&files[0]), ["edited"]);
    assert_eq!(project.open().tags(&files[1]), ["unrelated"]);
    let path = project.0.join(".cairn-asset-tags.json");
    for bad in [
        "{",
        r#"{"version":2,"assets":{}}"#,
        r#"{"version":1,"assets":{"../x":["a"]}}"#,
    ] {
        fs::write(&path, bad).unwrap();
        b.reload();
        assert!(b.tag_error().is_some());
        assert!(b.replace_tags(&files[0], "new").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    }
}

fn preview(browser: &mut AssetBrowserPlus, asset: &Asset) -> (u64, image::RgbaImage) {
    let start = Instant::now();
    loop {
        assert!(browser.thumbnail(asset).is_none());
        let mut uploaded = None;
        browser
            .images
            .begin_frame(|id, pixels| uploaded = Some((id, pixels.clone())));
        if let Some(result) = uploaded {
            assert_eq!(browser.thumbnail(asset), Some(result.0));
            return result;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "image decode timed out"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn worker_decodes_real_png_and_replaces_stale_pixels_without_reuploading_hits() {
    let project = Project::new();
    let mut browser = project.open();
    let old = rows(&mut browser, "", "type:texture -broken")[0].clone();
    let (id, image) = preview(&mut browser, &old);
    assert_eq!(image.dimensions(), (160, 80));
    assert_eq!(image.get_pixel(0, 0).0, [16, 32, 64, 128]);
    browser
        .images
        .begin_frame(|_, _| panic!("cached image uploaded twice"));
    assert_eq!(browser.thumbnail(&old), Some(id));
    project.png(1, 33, [1, 2, 3, 255]);
    browser.refresh();
    let changed = rows(&mut browser, "", "type:texture -broken")[0].clone();
    assert_ne!(old.image, changed.image);
    let (_, image) = preview(&mut browser, &changed);
    assert_eq!(image.height(), 90);
    assert!(image.width() < image.height());
    assert_eq!(image.get_pixel(0, 0).0, [1, 2, 3, 255]);
}

#[test]
fn unsafe_keys_and_unsearchable_tags_are_rejected() {
    for bad in [
        "",
        "/",
        "//a",
        "C:/escape",
        "x\\y",
        ".",
        "a/../b",
        "a//b",
        "x\0y",
    ] {
        assert!(!valid_path(bad), "{bad:?}");
    }
    let project = Project::new();
    let mut browser = project.open();
    let asset = rows(&mut browser, "", "type:folder")[0].clone();
    browser.replace_tags(&asset, "scenery").unwrap();
    for bad in ["bad\"quote", "bad\\slash", "x\ny", &"x".repeat(65)] {
        assert!(browser.replace_tags(&asset, bad).is_err());
    }
    assert_eq!(browser.tags(&asset), ["scenery"]);
}
