//! Is there a newer phone app? Asked of GitHub when the app starts (Settings can turn it off) and
//! from Settings. The phone's builds share one release tag, so the version is read from the
//! release's name ("Khaos Motion 0.5.0 for Android (beta)"). Android installs the file itself:
//! "Get" opens the download in the browser, as the first install did.
use std::path::Path;
use std::sync::mpsc::{Receiver, channel};

const FEED: &str = "https://api.github.com/repos/Vyrexier/khaos-motion/releases/tags/android-beta";
pub const APK: &str = "https://github.com/Vyrexier/khaos-motion/releases/download/android-beta/khaos-motion.apk";

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    /// what's new, a few words
    pub news: String,
}

#[derive(Default)]
pub enum State {
    #[default]
    NotAsked,
    Asking(Receiver<Result<Option<Update>, String>>),
    Latest,
    New(Update),
    Failed,
}

impl State {
    pub fn ask(&mut self, ctx: &egui::Context, dir: &Path) {
        let (tx, rx) = channel();
        let (file, ctx) = (dir.join("update.json"), ctx.clone());
        std::thread::spawn(move || {
            let found = get(&file).and_then(|()| std::fs::read_to_string(&file).map_err(|e| e.to_string())).and_then(|s| read(&s, crate::VERSION));
            let _ = std::fs::remove_file(&file);
            let _ = tx.send(found);
            ctx.request_repaint();
        });
        *self = State::Asking(rx);
    }

    /// Take the answer when it's there.
    pub fn poll(&mut self) {
        if let State::Asking(rx) = self
            && let Ok(r) = rx.try_recv()
        {
            *self = match r {
                Ok(Some(u)) => State::New(u),
                Ok(None) => State::Latest,
                Err(e) => {
                    log::warn!("update check: {e}");
                    State::Failed
                }
            };
        }
    }
}

#[cfg(target_os = "android")]
fn get(to: &Path) -> Result<(), String> {
    crate::gallery::fetch(FEED, to, &|_| {})
}

/// The PC preview; `KHAOS_UPDATE_FEED` points elsewhere (a file:// URL in tests).
#[cfg(not(target_os = "android"))]
fn get(to: &Path) -> Result<(), String> {
    let url = std::env::var("KHAOS_UPDATE_FEED").unwrap_or_else(|_| FEED.to_owned());
    let out = std::process::Command::new("curl").args(["-sSfL", "--max-time", "10", "-A", "KhaosMotion", "-o"]).arg(to).arg(&url).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

/// The first "1.2" or "1.2.3" in a text.
fn version(s: &str) -> Option<[u32; 3]> {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(|t| {
        let n: Vec<u32> = t.trim_matches('.').split('.').map(|x| x.parse().ok()).collect::<Option<_>>()?;
        (n.len() > 1).then(|| [0, 1, 2].map(|i| n.get(i).copied().unwrap_or(0)))
    })
}

/// The update in GitHub's release JSON, if it's newer than `installed`.
fn read(json: &str, installed: &str) -> Result<Option<Update>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let name = v["name"].as_str().ok_or("the release has no name")?;
    let Some(new) = version(name).filter(|n| Some(*n) > version(installed)) else { return Ok(None) };
    // the bold start of each point under "Latest update"
    let body = v["body"].as_str().unwrap_or_default();
    let latest = body.split("## Latest update").nth(1).unwrap_or(body);
    let news: Vec<&str> = latest.lines().filter_map(|l| l.trim().strip_prefix("- **")?.split("**").next()).take(3).collect();
    Ok(Some(Update { version: new.map(|n| n.to_string()).join("."), news: news.join(" · ") }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_release_is_found_by_its_name() {
        let json = |name: &str| format!(r###"{{"name":"{name}","tag_name":"android-beta","body":"Intro\r\n\r\n## Latest update\r\n- **Undo works again**: it said so\r\n- **Find lost files**\r\n- plain"}}"###);
        let u = read(&json("Khaos Motion 0.10.0 for Android (beta)"), "0.9.3").unwrap().unwrap();
        assert_eq!((u.version.as_str(), u.news.as_str()), ("0.10.0", "Undo works again · Find lost files"));
        assert_eq!(read(&json("Khaos Motion 0.4 for Android"), "0.4.0"), Ok(None));
        assert_eq!(read(&json("Khaos Motion 0.3.9 for Android"), "0.4.0"), Ok(None));
        assert_eq!(read(&json("Khaos Motion for Android (beta)"), "0.4.0"), Ok(None)); // before versions were in the name
        assert!(read("<html>", "0.4.0").is_err());
    }
}
