//! Where releases come from: the latest GitHub Release of the project. Its tag is the version,
//! its text is the change log shown before updating, and its `…-windows-x64.zip` asset is the app.
use std::path::PathBuf;
use std::process::Command;

pub const FEED: &str = "https://api.github.com/repos/Vyrexier/khaos-motion/releases/latest";
pub const ASSET_SUFFIX: &str = "-windows-x64.zip";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub tag: String,
    pub notes: String,
    pub zip_url: String,
    pub zip_size: u64,
}

/// "v1.2.3" or "1.2" as comparable numbers.
pub fn version(tag: &str) -> Vec<u32> {
    tag.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

/// True when `latest` is a higher version than `installed`.
pub fn newer(latest: &str, installed: &str) -> bool {
    let (a, b) = (version(latest), version(installed));
    let n = a.len().max(b.len());
    let pad = |v: &Vec<u32>| (0..n).map(|i| v.get(i).copied().unwrap_or(0)).collect::<Vec<_>>();
    pad(&a) > pad(&b)
}

/// The release in GitHub's JSON, with the Windows zip among its assets.
pub fn parse(json: &str) -> Result<Release, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("unreadable release info ({e})"))?;
    if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
        return Err(format!("GitHub says: {msg}"));
    }
    let tag = v["tag_name"].as_str().ok_or("the release has no version tag")?.to_owned();
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().is_some_and(|n| n.ends_with(ASSET_SUFFIX))))
        .ok_or("the release has no Windows download yet")?;
    Ok(Release {
        tag,
        notes: v["body"].as_str().unwrap_or("").replace("\r\n", "\n"),
        zip_url: asset["browser_download_url"].as_str().ok_or("download link missing")?.to_owned(),
        zip_size: asset["size"].as_u64().unwrap_or(0),
    })
}

/// curl.exe ships with Windows 10 and later: no HTTP or TLS code in the setup (same as webhooks).
pub fn curl() -> Command {
    let p = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("curl.exe")).filter(|p| p.is_file()).unwrap_or_else(|| PathBuf::from("curl"));
    let mut c = Command::new(p);
    hide(&mut c);
    // a generic client name, nothing about the user
    c.args(["-sSfL", "--connect-timeout", "6", "-A", "KhaosMotion-Setup"]);
    c
}

/// No console window flashing up for helper tools.
pub fn hide(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

/// Ask for the latest release. `KHAOS_UPDATE_FEED` points elsewhere (a file:// URL in tests).
pub fn fetch() -> Result<Release, String> {
    let url = std::env::var("KHAOS_UPDATE_FEED").unwrap_or_else(|_| FEED.to_owned());
    let out = curl().args(["--max-time", "10", "-H", "Accept: application/vnd.github+json"]).arg(&url).output().map_err(|e| format!("couldn't run curl ({e})"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(if err.contains("404") { "no release has been published yet".into() } else { format!("couldn't reach the update server ({})", err.trim()) });
    }
    parse(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("v0.2.0", "0.1.9"));
        assert!(newer("v0.10.0", "v0.9.3")); // not text order
        assert!(newer("1.0", "0.9.9"));
        assert!(!newer("v0.1.0", "0.1.0"));
        assert!(!newer("v0.1", "0.1.0"));
        assert!(!newer("v0.1.0", "0.2.0"));
    }

    #[test]
    fn reads_github_release_json() {
        let json = r#"{"tag_name":"v0.2.0","body":"- New effects\r\n- Fixes","assets":[
            {"name":"notes.txt","browser_download_url":"x","size":1},
            {"name":"khaos-motion-windows-x64.zip","browser_download_url":"https://example.com/k.zip","size":123}]}"#;
        let r = parse(json).unwrap();
        assert_eq!((r.tag.as_str(), r.zip_url.as_str(), r.zip_size), ("v0.2.0", "https://example.com/k.zip", 123));
        assert_eq!(r.notes, "- New effects\n- Fixes");
        assert!(parse(r#"{"message":"Not Found"}"#).unwrap_err().contains("Not Found"));
        assert!(parse(r#"{"tag_name":"v1","assets":[]}"#).unwrap_err().contains("no Windows download"));
    }
}
