use super::{ImportId, Progress};
use anyhow::{Context, Result};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
};

const CHUNK: usize = 64 * 1024;

// This guard only owns a name obtained through create_new. It also runs on
// cancellation, write failure and unwinding. The file handle drops first.
struct Staged<'a> {
    path: &'a Path,
    warnings: &'a mut Vec<String>,
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(self.path) {
            // Once linked, the complete model is visible even if cleanup fails.
            self.warnings
                .push(format!("cannot remove {}: {error}", self.path.display()));
        }
    }
}

pub(super) fn save(
    target: &Path,
    id: ImportId,
    bytes: &[u8],
    mut advance: impl FnMut(Progress) -> Result<()>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let path = target.with_file_name(format!(".cairn-import-{}.tmp", id.0));
    let file = File::create_new(&path).context("cannot stage GLB")?;
    let _staged = Staged {
        path: &path,
        warnings,
    };
    let mut file = file;
    let mut written = 0;
    for chunk in bytes.chunks(CHUNK) {
        file.write_all(chunk)?;
        written += chunk.len();
        advance(Progress::Writing {
            written,
            total: bytes.len(),
        })?;
    }
    advance(Progress::Syncing)?;
    file.sync_all()?;
    drop(file);

    // atomic_write/rename could overwrite another importer between the
    // preflight and this point. A same-directory hard link cannot replace it.
    advance(Progress::Publishing)?;
    fs::hard_link(&path, target)
        .context("expected a new destination on a filesystem supporting hard links")
}
