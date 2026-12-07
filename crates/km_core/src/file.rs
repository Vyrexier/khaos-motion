//! `.kmo` project files: a zip holding `project.json` + `meta.json`, and `thumb.png` (the cover
//! the Home screen shows) when the app could render one.
//! Saves are atomic (tmp -> fsync -> .bak -> rename) so a crash or power cut never corrupts a file.
use crate::project::Project;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const EXT: &str = "kmo";
pub const FORMAT_VERSION: u32 = 1;
const AUTOSAVE_KEEP: usize = 10;

#[derive(Debug, Serialize, Deserialize)]
pub struct Meta {
    pub format_version: u32,
    pub app_version: String,
    pub saved_at: u64,
}

#[derive(Debug)]
pub enum FileError {
    Io(io::Error),
    Corrupt(String),
    /// Written by a newer app: opening is allowed later with a migration, saving over it never.
    TooNew(u32),
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::Io(e) => write!(f, "{e}"),
            FileError::Corrupt(e) => write!(f, "The file is damaged: {e}"),
            FileError::TooNew(v) => write!(f, "Saved by a newer Khaos Motion (format {v}). Update the app to open it"),
        }
    }
}

impl From<io::Error> for FileError {
    fn from(e: io::Error) -> Self {
        FileError::Io(e)
    }
}

impl From<zip::result::ZipError> for FileError {
    fn from(e: zip::result::ZipError) -> Self {
        FileError::Corrupt(e.to_string())
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn encode(project: &Project, thumb: Option<&[u8]>) -> Result<Vec<u8>, FileError> {
    let mut buf = io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let meta = Meta { format_version: FORMAT_VERSION, app_version: crate::APP_VERSION.into(), saved_at: now_secs() };
        zip.start_file("meta.json", opts)?;
        zip.write_all(&serde_json::to_vec_pretty(&meta).map_err(|e| FileError::Corrupt(e.to_string()))?)?;
        zip.start_file("project.json", opts)?;
        zip.write_all(&serde_json::to_vec_pretty(project).map_err(|e| FileError::Corrupt(e.to_string()))?)?;
        if let Some(png) = thumb {
            zip.start_file(THUMB, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored))?;
            zip.write_all(png)?;
        }
        zip.finish()?;
    }
    Ok(buf.into_inner())
}

/// Write bytes so `path` is either the old file or the complete new one, never half of each.
pub fn write_atomic(path: &Path, bytes: &[u8], keep_backup: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = with_suffix(path, ".tmp");
    {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if keep_backup && path.exists() {
        fs::copy(path, with_suffix(path, ".bak"))?;
    }
    fs::rename(&tmp, path)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

const THUMB: &str = "thumb.png";

/// Save a project; `thumb` is a PNG cover for the Home screen (optional).
pub fn save(project: &Project, path: &Path, thumb: Option<&[u8]>) -> Result<(), FileError> {
    write_atomic(path, &encode(project, thumb)?, true)?;
    Ok(())
}

/// The cover PNG stored in a project file, if it has one.
pub fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut f = zip.by_name(THUMB).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

pub fn load(path: &Path) -> Result<Project, FileError> {
    let mut zip = zip::ZipArchive::new(File::open(path)?)?;
    let mut text = String::new();
    zip.by_name("meta.json")?.read_to_string(&mut text)?;
    let meta: Meta = serde_json::from_str(&text).map_err(|e| FileError::Corrupt(e.to_string()))?;
    if meta.format_version > FORMAT_VERSION {
        return Err(FileError::TooNew(meta.format_version));
    }
    text.clear();
    zip.by_name("project.json")?.read_to_string(&mut text)?;
    // shortcut: format v1 has no migrations yet; add `migrate(vN -> vN+1)` steps here when the format changes
    let mut project: Project = serde_json::from_str(&text).map_err(|e| FileError::Corrupt(e.to_string()))?;
    project.validate();
    Ok(project)
}

/// `<project>.kmo.lock` holds the PID of the app that has the file open.
pub struct Lock(PathBuf);

impl Lock {
    /// Returns the lock and, if one was already there, the PID written in it.
    pub fn acquire(project_path: &Path) -> io::Result<(Lock, Option<u32>)> {
        let path = with_suffix(project_path, ".lock");
        let previous = fs::read_to_string(&path).ok().and_then(|s| s.trim().parse().ok());
        fs::write(&path, std::process::id().to_string())?;
        Ok((Lock(path), previous))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn data_dir() -> PathBuf {
    crate::home_override().map(|h| h.join("data")).unwrap_or_else(|| dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(crate::APP_DIR))
}

pub fn autosave_dir() -> PathBuf {
    data_dir().join("Autosave")
}

/// Write an autosave copy and keep only the newest few per project.
pub fn autosave(project: &Project) -> Result<PathBuf, FileError> {
    let dir = autosave_dir().join(project.id.to_string());
    let path = dir.join(format!("{}.{EXT}", now_secs()));
    write_atomic(&path, &encode(project, None)?, false)?;
    let mut all = autosaves_in(&dir);
    while all.len() > AUTOSAVE_KEEP {
        let _ = fs::remove_file(all.remove(0));
    }
    Ok(path)
}

/// Autosaves in a folder, oldest first (names are unix seconds).
fn autosaves_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXT))
        .collect();
    v.sort();
    v
}

/// The newest autosave across all projects, for crash recovery.
pub fn newest_autosave() -> Option<PathBuf> {
    fs::read_dir(autosave_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| autosaves_in(&e.path()).pop())
        .max_by_key(|p| p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0))
}

/// `running-<pid>.lock` exists while an app instance runs. A marker whose process is gone means
/// that session crashed. One file per instance, so a second window never looks like a crash.
pub struct SessionMarker(PathBuf);

impl SessionMarker {
    pub fn start(is_alive: impl Fn(u32) -> bool) -> (SessionMarker, bool) {
        Self::start_in(&data_dir(), std::process::id(), is_alive)
    }

    fn start_in(dir: &Path, me: u32, is_alive: impl Fn(u32) -> bool) -> (SessionMarker, bool) {
        let _ = fs::create_dir_all(dir);
        let _ = fs::remove_file(dir.join("running.lock")); // pre-0.1 single marker
        let mut crashed = false;
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(pid) = name.strip_prefix("running-").and_then(|r| r.strip_suffix(".lock")).and_then(|p| p.parse::<u32>().ok()) else { continue };
            if pid != me && !is_alive(pid) {
                crashed = true;
                let _ = fs::remove_file(entry.path());
            }
        }
        let path = dir.join(format!("running-{me}.lock"));
        let _ = fs::write(&path, me.to_string());
        (SessionMarker(path), crashed)
    }
}

impl Drop for SessionMarker {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::{Comp, LayerKind};

    #[test]
    fn save_load_roundtrip_with_backup() {
        let dir = std::env::temp_dir().join(format!("km_test_{}", uuid::Uuid::new_v4()));
        let path = dir.join("a.kmo");
        let mut p = Project::new("Test", Comp::new("Main", 1080, 1920, 30.0, 5.0));
        p.comp_mut().add_layer(LayerKind::Text { text: "ลุงก๋วยเตี๋ยว".into(), size: 80.0, color: [255; 3] }, "Title");
        save(&p, &path, None).unwrap();
        save(&p, &path, Some(b"png bytes")).unwrap();
        assert_eq!(thumbnail(&path).as_deref(), Some(&b"png bytes"[..]));
        assert!(with_suffix(&path, ".bak").exists());
        assert!(!with_suffix(&path, ".tmp").exists());
        assert_eq!(load(&path).unwrap(), p);
        fs::write(&path, b"not a zip").unwrap();
        assert!(matches!(load(&path), Err(FileError::Corrupt(_))));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crash_marker_ignores_live_instances() {
        let dir = std::env::temp_dir().join(format!("km_sess_{}", uuid::Uuid::new_v4()));
        let (_a, crashed) = SessionMarker::start_in(&dir, 100, |_| true);
        assert!(!crashed);
        let (b, crashed) = SessionMarker::start_in(&dir, 200, |pid| pid == 100); // 100 still running
        assert!(!crashed);
        drop(b);
        let (_c, crashed) = SessionMarker::start_in(&dir, 300, |_| false); // 100 died without cleanup
        assert!(crashed);
        assert!(!dir.join("running-100.lock").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lock_reports_previous_owner() {
        let dir = std::env::temp_dir().join(format!("km_lock_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.kmo");
        let (a, prev) = Lock::acquire(&path).unwrap();
        assert_eq!(prev, None);
        let (_b, prev) = Lock::acquire(&path).unwrap();
        assert_eq!(prev, Some(std::process::id()));
        drop(a);
        fs::remove_dir_all(dir).unwrap();
    }
}
