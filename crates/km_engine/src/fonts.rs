//! Fonts installed on this computer, for text layers. Scanned once on a worker thread the first
//! time the list is asked for; names come from each file's name table.
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct FontEntry {
    /// full name, like "Arial Bold"
    pub name: String,
    pub path: PathBuf,
}

static LIST: OnceLock<Vec<FontEntry>> = OnceLock::new();
static STARTED: Mutex<bool> = Mutex::new(false);

fn dirs() -> Vec<PathBuf> {
    let mut d = Vec::new();
    if let Some(win) = std::env::var_os("WINDIR") {
        d.push(PathBuf::from(win).join("Fonts"));
    }
    // fonts installed "for this user only"
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        d.push(
            PathBuf::from(local)
                .join("Microsoft")
                .join("Windows")
                .join("Fonts"),
        );
    }
    d.push(PathBuf::from("/usr/share/fonts"));
    // Android's own fonts (Roboto, Noto for every script)
    d.push(PathBuf::from("/system/fonts"));
    d.push(PathBuf::from("/Library/Fonts"));
    d
}

fn is_font(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
}

/// The font's full name from its name table (first face of a collection).
pub fn name_of(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    let face = ttf_parser::Face::parse(&data, 0).ok()?;
    let pick = |id: u16| {
        face.names()
            .into_iter()
            .filter(|n| n.name_id == id && n.is_unicode())
            .find_map(|n| n.to_string())
    };
    pick(ttf_parser::name_id::FULL_NAME).or_else(|| pick(ttf_parser::name_id::FAMILY))
}

fn scan() -> Vec<FontEntry> {
    let mut files = Vec::new();
    for d in dirs() {
        let mut stack = vec![d];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if is_font(&p) {
                    files.push(p);
                }
            }
        }
    }
    // reading every file is most of the time: split it over the cores
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .max(1);
    let chunk = files.len().div_ceil(threads).max(1);
    let mut out: Vec<FontEntry> = std::thread::scope(|sc| {
        let hs: Vec<_> = files
            .chunks(chunk)
            .map(|c| {
                sc.spawn(move || {
                    c.iter()
                        .filter_map(|p| {
                            name_of(p).map(|name| FontEntry {
                                name,
                                path: p.clone(),
                            })
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

/// The installed fonts once scanned; `None` while scanning (the first call starts it).
pub fn list(ctx: Option<&egui::Context>) -> Option<&'static [FontEntry]> {
    if let Some(l) = LIST.get() {
        return Some(l);
    }
    let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if !*started {
        *started = true;
        let ctx = ctx.cloned();
        std::thread::spawn(move || {
            let _ = LIST.set(scan());
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }
    None
}

/// Wait for the list (for the MCP tools, which answer once).
pub fn list_blocking() -> &'static [FontEntry] {
    LIST.get_or_init(scan)
}

/// Display name for a font file: the scanned name, else the file's own name table.
pub fn display_name(path: &Path) -> String {
    LIST.get()
        .and_then(|l| l.iter().find(|f| f.path == path).map(|f| f.name.clone()))
        .or_else(|| name_of(path))
        .unwrap_or_else(|| {
            path.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

/// Load a font file for drawing; `None` if it can't be read.
pub fn load(path: &Path) -> Option<ab_glyph::FontArc> {
    // shortcut: a .ttc collection uses its first face; add a face picker if people need the others
    let data = std::fs::read(path).ok()?;
    ab_glyph::FontVec::try_from_vec_and_index(data, 0)
        .ok()
        .map(ab_glyph::FontArc::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_bundled_font() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts/BricolageGrotesque-Regular.ttf");
        assert!(name_of(&p).is_some_and(|n| n.contains("Bricolage")));
        assert!(load(&p).is_some());
        assert!(load(Path::new("nope.ttf")).is_none());
    }
}
