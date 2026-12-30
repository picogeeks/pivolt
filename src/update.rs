use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::model::{APP_VERSION, GITHUB_LATEST_RELEASE_API, GITHUB_RELEASES_PAGE_URL};
use crate::parsers::is_newer_version;

const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(4);
const CACHE_TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub release_url: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedUpdateCheck {
    checked_at_unix: u64,
    latest_version: String,
    release_url: String,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
}

pub fn update_check_disabled_by_env() -> bool {
    std::env::var("PIVOLT_NO_UPDATE_CHECK")
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

fn cache_file_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("pivolt").join("update-check.json"));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".cache")
                .join("pivolt")
                .join("update-check.json")
        })
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load_cached_update(path: &PathBuf, now_unix: u64) -> Option<CachedUpdateCheck> {
    let raw = fs::read_to_string(path).ok()?;
    let cached: CachedUpdateCheck = serde_json::from_str(&raw).ok()?;
    if now_unix.saturating_sub(cached.checked_at_unix) <= CACHE_TTL_SECS {
        Some(cached)
    } else {
        None
    }
}

fn save_cached_update(path: &PathBuf, entry: &CachedUpdateCheck) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(entry) {
        let _ = fs::write(path, json);
    }
}

/// Spawns a non-blocking background update check (respecting the 24h local cache).
pub fn spawn_update_check(disabled: bool) -> Option<Receiver<Option<UpdateInfo>>> {
    if disabled || update_check_disabled_by_env() {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let result = check_for_update(GITHUB_LATEST_RELEASE_API, APP_VERSION, cache_file_path());
        let _ = tx.send(result);
    });
    Some(rx)
}

pub fn check_for_update(
    endpoint: &str,
    current_version: &str,
    cache_path: Option<PathBuf>,
) -> Option<UpdateInfo> {
    let now = now_unix_secs();
    if let Some(ref path) = cache_path
        && let Some(cached) = load_cached_update(path, now)
    {
        return is_newer_version(&cached.latest_version, current_version).then_some(UpdateInfo {
            latest_version: cached.latest_version,
            release_url: cached.release_url,
        });
    }

    let config = ureq::Agent::config_builder()
        .timeout_global(Some(UPDATE_CHECK_TIMEOUT))
        .build();
    let agent: ureq::Agent = config.into();
    let mut resp = agent
        .get(endpoint)
        .header("User-Agent", &format!("pivolt/{current_version}"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()?;

    let release: GitHubRelease = resp.body_mut().read_json().ok()?;
    let tag = release.tag_name.trim().to_string();
    let url = if release.html_url.trim().is_empty() {
        GITHUB_RELEASES_PAGE_URL.to_string()
    } else {
        release.html_url.trim().to_string()
    };

    if let Some(ref path) = cache_path {
        save_cached_update(
            path,
            &CachedUpdateCheck {
                checked_at_unix: now,
                latest_version: tag.clone(),
                release_url: url.clone(),
            },
        );
    }

    is_newer_version(&tag, current_version).then_some(UpdateInfo {
        latest_version: tag,
        release_url: url,
    })
}

/// Returns the OSC 52 escape sequence for SSH/terminal clipboard copy, AND tries native OS tools.
/// Writing the returned OSC 52 string on the TUI render thread avoids stdout race conditions.
pub fn copy_to_clipboard(text: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let osc52 = format!("\x1b]52;c;{encoded}\x07");

    #[cfg(target_os = "macos")]
    let tools: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "linux")]
    let tools: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let tools: &[(&str, &[&str])] = &[];

    for (bin, args) in tools {
        if let Ok(mut child) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait()
                && status.success()
            {
                break;
            }
        }
    }

    osc52
}

pub fn open_in_browser(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    #[cfg(target_os = "macos")]
    let bin = "open";
    #[cfg(target_os = "linux")]
    let bin = "xdg-open";
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return;

    let _ = Command::new(bin)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_cache_roundtrip() {
        let path = std::env::temp_dir().join(format!("pivolt-cache-{}.json", std::process::id()));
        let entry = CachedUpdateCheck {
            checked_at_unix: now_unix_secs(),
            latest_version: "v0.8.0".to_string(),
            release_url: "https://github.com/picogeeks/pivolt/releases/tag/v0.8.0".to_string(),
        };
        save_cached_update(&path, &entry);
        let found = check_for_update("http://127.0.0.1:1/unused", "v0.7.0", Some(path.clone()));
        assert_eq!(
            found,
            Some(UpdateInfo {
                latest_version: "v0.8.0".to_string(),
                release_url: "https://github.com/picogeeks/pivolt/releases/tag/v0.8.0".to_string(),
            })
        );
        // Same version returns None from cache without hitting network.
        let same = check_for_update("http://127.0.0.1:1/unused", "v0.8.0", Some(path.clone()));
        assert_eq!(same, None);
        let _ = fs::remove_file(&path);
    }
}
