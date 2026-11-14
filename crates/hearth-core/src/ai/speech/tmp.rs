//! Engine scratch files (ADR-146). A recording is written to `<data_dir>/speech/tmp` (never the OS
//! temp dir) only while an engine reads it, and deleted when the job ends on every path: the guard
//! deletes on drop (an error, a timeout, a Stop or a panic), and the folder is swept at start-up.

use std::path::{Path, PathBuf};

use crate::{CoreError, CoreResult, ids};

/// Files one engine job uses, deleted when this guard drops.
#[derive(Debug)]
pub struct TempFiles {
    dir: PathBuf,
    id: String,
    files: Vec<PathBuf>,
}

impl TempFiles {
    /// A new job's files in `dir` (created if missing).
    pub fn new(dir: &Path) -> CoreResult<Self> {
        if dir.as_os_str().is_empty() {
            return Err(CoreError::Internal("No folder for speech files".into()));
        }
        std::fs::create_dir_all(dir).map_err(CoreError::internal)?;
        Ok(TempFiles { dir: dir.to_path_buf(), id: ids::new_id(), files: vec![] })
    }

    /// `<dir>/<id>.<ext>`, deleted with the guard.
    pub fn file(&mut self, ext: &str) -> PathBuf {
        let p = self.dir.join(format!("{}.{ext}", self.id));
        self.files.push(p.clone());
        p
    }

    /// `<dir>/<id>` without an extension (whisper's `-of`).
    pub fn base(&self) -> PathBuf {
        self.dir.join(&self.id)
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        for f in &self.files {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Delete everything left in `dir` (a crash mid-job). Returns how many files went.
pub fn sweep(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}
