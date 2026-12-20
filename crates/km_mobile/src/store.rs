//! Projects on the phone's storage (Vault: 75 - Mobile): one `.kmo` per project (the desktop's
//! format) in `<data>/projects`. Every few seconds a project whose content changed is written,
//! and the file of one that is gone is removed, so new, copied, renamed, edited and deleted
//! projects all keep without each place having to ask. Writing happens on one thread, in order.
use km_core::file;
use km_core::project::Project;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use uuid::Uuid;

/// how often changes are looked for while the app is open
const EVERY: f64 = 3.0;

enum Job {
    Save(PathBuf, Box<Project>),
    Remove(PathBuf),
    /// answered once everything before it is written
    Flush(Sender<()>),
}

pub struct Store {
    dir: PathBuf,
    jobs: Sender<Job>,
    /// what each project looked like when last written
    saved: HashMap<Uuid, u64>,
    last: f64,
}

/// A saved project and when its file was made and last written (unix seconds).
pub struct Loaded {
    pub project: Project,
    pub created: u64,
    pub edited: u64,
}

fn fingerprint(p: &Project) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_vec(p).unwrap_or_default().hash(&mut h);
    h.finish()
}

fn secs(t: std::io::Result<std::time::SystemTime>) -> Option<u64> {
    t.ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

impl Store {
    /// Read every saved project (newest first) and start the writer.
    pub fn open(data: &Path) -> (Store, Vec<Loaded>) {
        let dir = data.join("projects");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != file::EXT) {
                continue;
            }
            match file::load(&path) {
                Ok(project) => {
                    let meta = entry.metadata().ok();
                    let edited = meta.as_ref().and_then(|m| secs(m.modified())).unwrap_or(0);
                    let created = meta.as_ref().and_then(|m| secs(m.created())).unwrap_or(edited);
                    found.push(Loaded { project, created, edited });
                }
                // a damaged or newer file stays where it is, untouched
                Err(e) => log::warn!("project {}: {e}", path.display()),
            }
        }
        found.sort_by_key(|l| std::cmp::Reverse(l.edited));
        let (jobs, rx) = channel::<Job>();
        let _ = std::thread::Builder::new().name("km-store".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                match job {
                    Job::Save(path, p) => {
                        if let Err(e) = file::save(&p, &path, None) {
                            log::warn!("saving {}: {e}", path.display());
                        }
                    }
                    Job::Remove(path) => {
                        let _ = std::fs::remove_file(&path);
                        let mut bak = path.into_os_string();
                        bak.push(".bak");
                        let _ = std::fs::remove_file(bak);
                    }
                    Job::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });
        let saved = found.iter().map(|l| (l.project.id, fingerprint(&l.project))).collect();
        (Store { dir, jobs, saved, last: 0.0 }, found)
    }

    fn path(&self, id: Uuid) -> PathBuf {
        self.dir.join(format!("{id}.{}", file::EXT))
    }

    /// Look for changes every few seconds (or now, with `force`); returns the projects written.
    pub fn tick(&mut self, now: f64, projects: &[Project], force: bool) -> Vec<Uuid> {
        if !force && now - self.last < EVERY {
            return Vec::new();
        }
        self.last = now;
        let mut written = Vec::new();
        for p in projects {
            let f = fingerprint(p);
            if self.saved.get(&p.id) != Some(&f) {
                self.saved.insert(p.id, f);
                let _ = self.jobs.send(Job::Save(self.path(p.id), Box::new(p.clone())));
                written.push(p.id);
            }
        }
        let gone: Vec<Uuid> = self.saved.keys().filter(|id| !projects.iter().any(|p| p.id == **id)).copied().collect();
        for id in gone {
            self.saved.remove(&id);
            let _ = self.jobs.send(Job::Remove(self.path(id)));
        }
        written
    }

    /// Write every change now and wait (briefly) until it is on storage: the app is going to the
    /// background, where Android may end it without warning.
    pub fn flush(&mut self, now: f64, projects: &[Project]) -> Vec<Uuid> {
        let written = self.tick(now, projects, true);
        let (tx, rx) = channel();
        if self.jobs.send(Job::Flush(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(3));
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_changes_reloads_and_removes() {
        let data = std::env::temp_dir().join(format!("km_store_{}", Uuid::new_v4()));
        let (mut store, found) = Store::open(&data);
        assert!(found.is_empty());
        let mut p = crate::demo_project();
        assert_eq!(store.flush(0.0, std::slice::from_ref(&p)), vec![p.id]);
        // nothing changed: nothing written
        assert!(store.tick(10.0, std::slice::from_ref(&p), false).is_empty());
        p.name = "Renamed".into();
        assert_eq!(store.flush(20.0, std::slice::from_ref(&p)), vec![p.id]);
        let (mut again, found) = Store::open(&data);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].project.name, "Renamed");
        // reopened projects are not written again for nothing
        assert!(again.tick(30.0, std::slice::from_ref(&p), true).is_empty());
        again.flush(40.0, &[]);
        assert!(!again.path(p.id).exists());
        let _ = std::fs::remove_dir_all(&data);
    }
}
