//! Headless project asset checks and lossless resource embedding.
use anyhow::{Context, Result, bail, ensure};
use cairn_tools::glb::{self, Report};
use serde::Serialize;
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "cairn-assets check <file.glb|folder> [--json] [--strict]
cairn-assets pack <file.gltf|file.glb> <new.glb> [--json] [--strict]
cairn-assets maps <file.glb> <new-folder> [--json] [--strict]
cairn-assets sync <source-folder> <cache-folder> [--json] [--strict] [--force]

check scans GLBs recursively without reading external resources.
pack embeds a single buffer and local or base64 PNG/JPEG images.
maps extracts original images without decoding or overwriting files.
sync incrementally packs glTF/GLB with local dependencies and validates PBR materials.
Use a separate, dedicated cache; errors preserve the last successful index.
--force reimports every model even when its cache inputs match.
--strict treats warnings as failures; sync retains the last valid index.
Exit codes: 0 passed, 1 asset failed, 2 usage or I/O failure.";

#[derive(Serialize)]
struct Entry {
    path: String,
    #[serde(flatten)]
    report: Report,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    exported: Vec<String>,
}

impl Entry {
    fn new(path: &Path, report: Report) -> Self {
        Self {
            path: path
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/"),
            report,
            exported: Vec::new(),
        }
    }

    fn print(&self, out: &mut impl Write) -> io::Result<()> {
        let r = &self.report;
        writeln!(out, "{}  {} bytes  sha256 {}", self.path, r.bytes, r.sha256)?;
        writeln!(
            out,
            "  {} meshes, {} primitives, {} triangles, {} materials, {} textures, {} images, {} bytes RGBA8",
            r.meshes,
            r.primitives,
            r.triangles,
            r.materials.len(),
            r.textures,
            r.images.len(),
            r.rgba8_bytes
        )?;
        for (i, m) in r.materials.iter().enumerate() {
            writeln!(
                out,
                "  material[{i}] {:?}  color {:?}  metallic {}  roughness {}  normal scale {}",
                m.name, m.base_color_factor, m.metallic_factor, m.roughness_factor, m.normal_scale
            )?;
            for map in &m.maps {
                writeln!(
                    out,
                    "    {} ({}) -> texture[{}] -> image[{}]",
                    map.slot, map.color_space, map.texture, map.image
                )?;
            }
        }
        for (i, img) in r.images.iter().enumerate() {
            writeln!(
                out,
                "  image[{i}] {:?}  {}  {}x{}  {} bytes",
                img.name, img.mime, img.width, img.height, img.bytes
            )?;
            if let Some(name) = self.exported.get(i) {
                writeln!(out, "    -> {name}")?;
            }
        }
        for message in &r.errors {
            writeln!(out, "  ERROR {message}")?;
        }
        for message in &r.warnings {
            writeln!(out, "  WARN  {message}")?;
        }
        Ok(())
    }
}

fn is_glb(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("glb"))
}

fn scan(source: &Path) -> Result<Vec<Entry>> {
    let mut paths = Vec::new();
    let root = if source.is_dir() {
        let mut dirs = vec![source.to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in
                fs::read_dir(&dir).with_context(|| format!("cannot scan {}", dir.display()))?
            {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    dirs.push(entry.path());
                } else if kind.is_file() && is_glb(&entry.path()) {
                    paths.push(entry.path());
                }
            }
        }
        source
    } else {
        ensure!(
            source.is_file() && is_glb(source),
            "expected an existing GLB or directory"
        );
        paths.push(source.to_owned());
        source.parent().unwrap_or(Path::new(""))
    };
    ensure!(!paths.is_empty(), "no .glb files found");
    let mut assets = Vec::with_capacity(paths.len());
    for file in paths {
        let report = match fs::read(&file) {
            Ok(bytes) => glb::check(&bytes),
            Err(e) => Report {
                errors: vec![format!("cannot read GLB: {e}")],
                ..Report::default()
            },
        };
        assets.push(Entry::new(file.strip_prefix(root)?, report));
    }
    assets.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(assets)
}

// Publish the complete file in one step. A hard link cannot replace an
// existing name, even when a concurrent export wins the race.
fn save_new(dest: &Path, bytes: &[u8]) -> Result<()> {
    let mut name = dest
        .file_name()
        .context("missing output filename")?
        .to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = dest.with_file_name(name);
    let mut file = fs::File::create_new(&temp).context("cannot stage output beside destination")?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::hard_link(&temp, dest));
    let cleanup = fs::remove_file(&temp);
    result.with_context(|| {
        format!(
            "cannot create {} (requires a new path on a filesystem supporting hard links)",
            dest.display()
        )
    })?;
    cleanup.with_context(|| format!("saved output but could not remove {}", temp.display()))?;
    Ok(())
}

fn export_maps(dir: &Path, data: &[u8], entry: &mut Entry) -> Result<()> {
    ensure!(
        !entry.report.images.is_empty(),
        "the model contains no images"
    );
    fs::create_dir(dir)
        .with_context(|| format!("expected a new directory at {}", dir.display()))?;
    for (i, img) in entry.report.images.iter().enumerate() {
        // Never use a name from the model as a path. Indices keep duplicates distinct.
        let label: String = img
            .name
            .chars()
            .take(48)
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let label = if label.is_empty() { "image" } else { &label };
        let ext = if img.mime == "image/png" {
            "png"
        } else {
            "jpg"
        };
        let name = format!("{i:03}-{label}.{ext}");
        let start = img.byte_offset.context("missing image offset")?;
        let bytes = data
            .get(start..)
            .and_then(|b| b.get(..img.bytes))
            .context("image outside file")?;
        save_new(&dir.join(&name), bytes)?;
        entry.exported.push(name);
    }
    Ok(())
}

enum Output<'a> {
    Model(&'a Path, Vec<u8>),
    Maps(&'a Path, Vec<u8>),
}

fn run() -> Result<ExitCode> {
    let mut json = false;
    let mut strict = false;
    let mut force = false;
    let mut args = Vec::<PathBuf>::new();
    for arg in env::args_os().skip(1) {
        if arg == "--json" {
            json = true;
        } else if arg == "--force" {
            force = true;
        } else if arg == "--strict" {
            strict = true;
        } else if arg == "-h" || arg == "--help" {
            println!("{USAGE}");
            return Ok(ExitCode::SUCCESS);
        } else {
            args.push(arg.into());
        }
    }
    if let [cmd, source, cache] = args.as_slice()
        && cmd == Path::new("sync")
    {
        let report = glb::incremental::sync(source, cache, strict, force)?;
        let mut stdout = io::stdout().lock();
        if json {
            serde_json::to_writer_pretty(&mut stdout, &report)?;
            writeln!(stdout)?;
        } else {
            for (file, error) in &report.errors {
                writeln!(stdout, "ERROR {file}: {error}")?;
            }
            for (file, warnings) in &report.warnings {
                for warning in warnings {
                    writeln!(stdout, "WARN {file}: {warning}")?;
                }
            }
            writeln!(
                stdout,
                "{}: {} cooked, {} reused, {} removed; index {}",
                if report.committed { "PASS" } else { "FAIL" },
                report.imported.len(),
                report.unchanged.len(),
                report.removed.len(),
                if report.committed {
                    "current"
                } else {
                    "unchanged"
                }
            )?;
        }
        return Ok(if report.committed {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    ensure!(!force, "--force is for sync only");
    let mut output = None;
    let mut assets = match args.as_slice() {
        [cmd, input] if cmd == Path::new("check") => scan(input)?,
        [cmd, input, dest] if cmd == Path::new("pack") => {
            ensure!(is_glb(dest), "output must end in .glb");
            let (report, bytes) = glb::pack(input).context("cannot prepare portable GLB")?;
            output = bytes.map(|data| Output::Model(dest, data));
            vec![Entry::new(
                dest.file_name().context("missing filename")?.as_ref(),
                report,
            )]
        }
        [cmd, input, dir] if cmd == Path::new("maps") => {
            ensure!(is_glb(input) && input.is_file(), "expected a GLB file");
            let bytes = fs::read(input)?;
            let report = glb::check(&bytes);
            output = Some(Output::Maps(dir, bytes));
            vec![Entry::new(
                input.file_name().context("missing filename")?.as_ref(),
                report,
            )]
        }
        _ => bail!("{USAGE}"),
    };
    let errors: usize = assets.iter().map(|a| a.report.errors.len()).sum();
    let warnings: usize = assets.iter().map(|a| a.report.warnings.len()).sum();
    let passed = errors == 0 && (!strict || warnings == 0);
    if passed {
        match &output {
            Some(Output::Model(dest, data)) => save_new(dest, data)?,
            Some(Output::Maps(dir, data)) => export_maps(dir, data, &mut assets[0])?,
            None => {}
        }
    }
    let mut stdout = io::stdout().lock();
    if json {
        #[derive(Serialize)]
        struct Summary<'a> {
            passed: bool,
            errors: usize,
            warnings: usize,
            assets: &'a [Entry],
        }
        serde_json::to_writer_pretty(
            &mut stdout,
            &Summary {
                passed,
                errors,
                warnings,
                assets: &assets,
            },
        )?;
        writeln!(stdout)?;
    } else {
        for entry in &assets {
            entry.print(&mut stdout)?;
        }
        writeln!(
            stdout,
            "{}: {} assets, {errors} errors, {warnings} warnings",
            if passed { "PASS" } else { "FAIL" },
            assets.len()
        )?;
        if passed && let Some(Output::Model(dest, _) | Output::Maps(dest, _)) = output {
            writeln!(stdout, "Saved {}", dest.display())?;
        }
    }
    Ok(if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn main() -> ExitCode {
    run().unwrap_or_else(|e| {
        eprintln!("cairn-assets: {e:#}");
        ExitCode::from(2)
    })
}
