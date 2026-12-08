//! Putting the app on the computer and taking it off again, per user (no admin rights):
//! download the release zip with curl, unpack it with Windows' tar, copy it into the install
//! folder, make shortcuts (PowerShell's WScript.Shell) and an entry in Apps & features (reg.exe).
//! Every file the setup puts down is listed in `installed.txt`; uninstall deletes only those.
use crate::release::{Release, curl, hide};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub const APP_EXE: &str = "khaos-motion.exe";
pub const SETUP_EXE: &str = "khaos-motion-setup.exe";
const ICON: &str = "khaos-motion.ico";
const VERSION_FILE: &str = "version.txt";
const SKIP_FILE: &str = "skip.txt";
const MANIFEST: &str = "installed.txt";
const UNINSTALL_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\KhaosMotion";

pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("Programs").join("Khaos Motion")
}

/// The folder this setup was installed into, if it runs from one (the launcher shortcut).
pub fn own_install_dir() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    dir.join(VERSION_FILE).is_file().then_some(dir)
}

pub fn installed_version(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join(VERSION_FILE)).ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// "Keep version": don't offer this release again (a newer one is offered).
pub fn skipped(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join(SKIP_FILE)).ok().map(|s| s.trim().to_owned())
}

pub fn skip(dir: &Path, tag: &str) {
    let _ = fs::write(dir.join(SKIP_FILE), tag);
}

/// Khaos Motion from this folder is open (its files can't be replaced).
pub fn app_running(dir: &Path) -> bool {
    let exe = dir.join(APP_EXE);
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes().values().any(|p| p.exe().is_some_and(|e| same_file(e, &exe)))
}

fn same_file(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

pub fn launch_app(dir: &Path) -> Result<(), String> {
    Command::new(dir.join(APP_EXE)).current_dir(dir).spawn().map(|_| ()).map_err(|e| format!("couldn't start Khaos Motion ({e})"))
}

/// Download the release zip into `to`; `got` counts bytes for the progress bar.
pub fn download(rel: &Release, to: &Path, got: &Arc<AtomicU64>) -> Result<(), String> {
    let _ = fs::remove_file(to);
    let mut child = curl().args(["--retry", "2", "-o"]).arg(to).arg(&rel.zip_url).spawn().map_err(|e| format!("couldn't run curl ({e})"))?;
    loop {
        if let Ok(m) = fs::metadata(to) {
            got.store(m.len(), Ordering::Relaxed);
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err("the download failed. Check the internet connection and try again".into());
            }
            let len = fs::metadata(to).map(|m| m.len()).unwrap_or(0);
            got.store(len, Ordering::Relaxed);
            if rel.zip_size > 0 && len != rel.zip_size {
                return Err(format!("the download is incomplete ({len} of {} bytes)", rel.zip_size));
            }
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub struct Options {
    pub desktop: bool,
    pub start_menu: bool,
}

/// Unpack `zip` into `dir` (replacing an older version), copy this setup in as the launcher,
/// then shortcuts and the Apps & features entry. `step` reports what it is doing.
pub fn install(dir: &Path, zip: &Path, tag: &str, opts: &Options, step: &dyn Fn(&str)) -> Result<(), String> {
    if app_running(dir) {
        return Err("Khaos Motion is open. Save your work, close it, then try again".into());
    }
    step("Unpacking");
    fs::create_dir_all(dir).map_err(|e| format!("couldn't create {} ({e})", dir.display()))?;
    let staging = dir.join(".staging");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let tar = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("tar.exe")).filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("tar"));
    let mut cmd = Command::new(tar);
    hide(&mut cmd);
    let ok = cmd.arg("-xf").arg(zip).arg("-C").arg(&staging).status().map_err(|e| format!("couldn't run tar ({e})"))?.success();
    if !ok || !staging.join(APP_EXE).is_file() {
        let _ = fs::remove_dir_all(&staging);
        return Err("the download is damaged (no Khaos Motion inside). Try again".into());
    }
    step("Copying files");
    let mut files = Vec::new();
    copy_tree(&staging, &staging, dir, &mut files)?;
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(zip);
    // the setup itself goes in as the launcher and updater (when it isn't already running from there)
    if let Ok(me) = std::env::current_exe()
        && !same_file(&me, &dir.join(SETUP_EXE))
    {
        replace(&me, &dir.join(SETUP_EXE))?;
    }
    files.extend([SETUP_EXE, VERSION_FILE, SKIP_FILE, MANIFEST].map(String::from));
    fs::write(dir.join(VERSION_FILE), tag).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(dir.join(SKIP_FILE));
    files.sort();
    files.dedup();
    fs::write(dir.join(MANIFEST), files.join("\n")).map_err(|e| e.to_string())?;
    step("Creating shortcuts");
    shortcuts(dir, opts)?;
    // a test install (KHAOS_INSTALL_DIR) stays out of Windows' app list
    if std::env::var_os("KHAOS_INSTALL_DIR").is_none() {
        register(dir, tag);
    }
    Ok(())
}

fn copy_tree(root: &Path, from: &Path, to: &Path, files: &mut Vec<String>) -> Result<(), String> {
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let src = entry.path();
        let rel = src.strip_prefix(root).map_err(|e| e.to_string())?;
        let dst = to.join(rel.file_name().map(PathBuf::from).unwrap_or_default());
        if src.is_dir() {
            fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
            copy_tree(root, &src, &dst, files)?;
        } else {
            replace(&src, &dst)?;
            files.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Copy over a file; a running exe (this setup) can't be overwritten but can be renamed aside.
fn replace(src: &Path, dst: &Path) -> Result<(), String> {
    if fs::copy(src, dst).is_ok() {
        return Ok(());
    }
    let old = dst.with_extension("old");
    let _ = fs::remove_file(&old);
    fs::rename(dst, &old).map_err(|e| format!("couldn't replace {} ({e})", dst.display()))?;
    fs::copy(src, dst).map(|_| ()).map_err(|e| format!("couldn't write {} ({e})", dst.display()))
}

/// Single quotes for PowerShell.
fn ps(s: &Path) -> String {
    format!("'{}'", s.to_string_lossy().replace('\'', "''"))
}

fn powershell(script: &str) -> Result<(), String> {
    let mut c = Command::new("powershell");
    hide(&mut c);
    let ok = c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]).status().map_err(|e| e.to_string())?.success();
    if ok { Ok(()) } else { Err("couldn't create the shortcuts".into()) }
}

/// Shortcuts open the launcher, which checks for an update and then starts the app.
fn shortcuts(dir: &Path, opts: &Options) -> Result<(), String> {
    let make = |folder: &str| {
        format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path {folder} 'Khaos Motion.lnk')); $s.TargetPath={}; $s.Arguments='--launch'; $s.WorkingDirectory={}; $s.IconLocation={}; $s.Description='Khaos Motion'; $s.Save();",
            ps(&dir.join(SETUP_EXE)),
            ps(dir),
            ps(&dir.join(ICON))
        )
    };
    let mut script = String::new();
    if opts.desktop {
        script += &make("([Environment]::GetFolderPath('Desktop'))");
    }
    if opts.start_menu {
        script += &make("([Environment]::GetFolderPath('Programs'))");
    }
    if script.is_empty() { Ok(()) } else { powershell(&script) }
}

/// Apps & features entry, so Windows can uninstall it like any other app.
fn register(dir: &Path, tag: &str) {
    let setup = dir.join(SETUP_EXE);
    let size_kb = dir_size(dir) / 1024;
    let values: [(&str, &str, String); 8] = [
        ("DisplayName", "REG_SZ", "Khaos Motion".into()),
        ("DisplayVersion", "REG_SZ", tag.trim_start_matches('v').into()),
        ("Publisher", "REG_SZ", "KHAOS CLIP".into()),
        ("InstallLocation", "REG_SZ", dir.to_string_lossy().into()),
        ("DisplayIcon", "REG_SZ", dir.join(ICON).to_string_lossy().into()),
        ("UninstallString", "REG_SZ", format!("\"{}\" --uninstall", setup.display())),
        ("NoModify", "REG_DWORD", "1".into()),
        ("EstimatedSize", "REG_DWORD", size_kb.to_string()),
    ];
    for (name, kind, data) in values {
        let mut c = Command::new("reg");
        hide(&mut c);
        let _ = c.args(["add", UNINSTALL_KEY, "/v", name, "/t", kind, "/d", &data, "/f"]).status();
    }
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir).map(|rd| rd.flatten().map(|e| if e.path().is_dir() { dir_size(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum()).unwrap_or(0)
}

/// Remove what the setup put down: shortcuts, the Apps & features entry and the files listed in
/// `installed.txt` (projects, settings and autosaves are not touched). The running setup and the
/// folder are removed a moment after it exits.
pub fn uninstall(dir: &Path) -> Result<(), String> {
    if app_running(dir) {
        return Err("Khaos Motion is open. Close it, then try again".into());
    }
    let manifest = fs::read_to_string(dir.join(MANIFEST)).map_err(|_| "this folder has no install list, so nothing was removed".to_owned())?;
    let _ = powershell(
        "foreach($f in @([Environment]::GetFolderPath('Desktop'),[Environment]::GetFolderPath('Programs'))){ Remove-Item -LiteralPath (Join-Path $f 'Khaos Motion.lnk') -ErrorAction SilentlyContinue }",
    );
    let mut c = Command::new("reg");
    hide(&mut c);
    let _ = c.args(["delete", UNINSTALL_KEY, "/f"]).status();
    remove_listed(dir, &manifest);
    let _ = fs::remove_file(dir.join(SETUP_EXE).with_extension("old"));
    // once this window is closed: delete the setup itself, then the folder if nothing else is in it
    let script = format!(
        "Wait-Process -Id {} -ErrorAction SilentlyContinue; Remove-Item -LiteralPath {} -Force -ErrorAction SilentlyContinue; try {{ [IO.Directory]::Delete({}) }} catch {{}}",
        std::process::id(),
        ps(&dir.join(SETUP_EXE)),
        ps(dir)
    );
    let mut c = Command::new("powershell");
    hide(&mut c);
    let _ = c.args(["-NoProfile", "-NonInteractive", "-Command", &script]).spawn();
    Ok(())
}

/// Delete the listed files (never outside `dir`, never this running setup) and the folders they leave empty.
fn remove_listed(dir: &Path, manifest: &str) {
    let me = std::env::current_exe().ok();
    let mut dirs = std::collections::BTreeSet::new();
    for rel in manifest.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("..") && Path::new(l).is_relative() && !l.starts_with(['/', '\\'])) {
        let p = dir.join(rel);
        if me.as_ref().is_some_and(|m| same_file(m, &p)) {
            continue;
        }
        let _ = fs::remove_file(&p);
        let mut parent = p.parent();
        while let Some(d) = parent.filter(|d| d.starts_with(dir) && *d != dir) {
            dirs.insert(d.to_path_buf());
            parent = d.parent();
        }
    }
    for d in dirs.iter().rev() {
        let _ = fs::remove_dir(d); // only if empty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_only_touches_listed_files() {
        let root = std::env::temp_dir().join(format!("km_setup_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("ffmpeg")).unwrap();
        for f in ["khaos-motion.exe", "ffmpeg/ffmpeg.exe", "my project.kmo"] {
            fs::write(root.join(f), b"x").unwrap();
        }
        // the real uninstall also removes shortcuts and the registry entry: only the file part runs here
        let outside = root.with_extension("outside");
        fs::write(&outside, b"keep").unwrap();
        let abs = outside.to_string_lossy().into_owned();
        remove_listed(&root, &format!("khaos-motion.exe\nffmpeg/ffmpeg.exe\n../x\n{abs}"));
        assert!(outside.exists(), "nothing outside the folder");
        let _ = fs::remove_file(&outside);
        assert!(!root.join("khaos-motion.exe").exists());
        assert!(!root.join("ffmpeg").exists(), "emptied folder goes");
        assert!(root.join("my project.kmo").exists(), "the user's file stays");
        let _ = fs::remove_dir_all(&root);
    }
}
