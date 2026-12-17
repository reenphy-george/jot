//! Updates: checks this repo's GitHub releases for a newer Jot, and installs one in place.
//!
//! Installing downloads the release bundle, checks it against the SHA-256 that GitHub publishes for it,
//! unpacks it, makes sure the new `jot` runs, and only then swaps it in for `~/.local/bin/jot`.
//! If any step fails, the installed copy is left as it was.

use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::app::{Msg, UpdateEvent};
use crate::paths;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// Without the leading "v", e.g. "1.0.3".
    pub version: String,
    /// The release's web page.
    pub page: String,
    /// The Linux bundle's download URL and its SHA-256 (lowercase hex), if the release has one.
    pub bundle: Option<(String, String)>,
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// "owner/name" on GitHub, from Cargo.toml's `repository`.
fn repo() -> Option<&'static str> {
    env!("CARGO_PKG_REPOSITORY").strip_prefix("https://github.com/").map(|r| r.trim_end_matches('/'))
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(timeout))
            .http_status_as_error(false)
            .build(),
    )
}

/// GitHub's last answer and its ETag. Asking again with the ETag costs nothing against GitHub's
/// rate limit (60 requests an hour without signing in) when nothing changed: it answers 304.
static LAST_ANSWER: Mutex<Option<(String, Option<Release>)>> = Mutex::new(None);
/// Unix time before which GitHub said not to ask again, because its rate limit is used up.
static BLOCKED_UNTIL: AtomicU64 = AtomicU64::new(0);

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The latest release, if it's newer than this copy of Jot. Blocking: call from a worker thread.
pub fn check() -> Result<Option<Release>, String> {
    let repo = repo().ok_or("this copy of Jot doesn't know where its releases are")?;
    let wait = BLOCKED_UNTIL.load(Ordering::Relaxed).saturating_sub(now_secs());
    if wait > 0 {
        return Err(format!("GitHub limits how often Jot can check; try again in {} min", wait.div_ceil(60)));
    }
    let etag = LAST_ANSWER.lock().ok().and_then(|l| l.clone()).map(|(e, _)| e);
    let mut req = agent(Duration::from_secs(30))
        .get(&format!("https://api.github.com/repos/{repo}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", concat!("jot/", env!("CARGO_PKG_VERSION")));
    if let Some(e) = &etag {
        req = req.header("If-None-Match", e);
    }
    let mut resp = req.call().map_err(|e| format!("couldn't reach GitHub ({e})"))?;
    let status = resp.status().as_u16();
    let (new_etag, remaining, reset, retry_after) = {
        let h = resp.headers();
        let get = |name: &str| h.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
        (get("etag"), get("x-ratelimit-remaining"), get("x-ratelimit-reset"), get("retry-after"))
    };
    if let Some(until) = blocked_until(status, remaining.as_deref(), reset.as_deref(), retry_after.as_deref(), now_secs()) {
        BLOCKED_UNTIL.store(until, Ordering::Relaxed);
        return Err("GitHub limits how often Jot can check; try again later".into());
    }
    if status == 304 {
        if let Some((_, cached)) = LAST_ANSWER.lock().ok().and_then(|l| l.clone()) {
            return Ok(cached.filter(|r| newer(&r.version, current())));
        }
    }
    if status == 404 {
        return Ok(None); // no releases yet
    }
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if status != 200 {
        return Err(format!("GitHub answered HTTP {status}"));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let latest = parse_latest(&v);
    if let (Some(e), Ok(mut last)) = (new_etag, LAST_ANSWER.lock()) {
        *last = Some((e, latest.clone()));
    }
    Ok(latest.filter(|r| newer(&r.version, current())))
}

/// When GitHub refused because of its rate limit, the Unix time to wait until (at most an hour away).
fn blocked_until(status: u16, remaining: Option<&str>, reset: Option<&str>, retry_after: Option<&str>, now: u64) -> Option<u64> {
    if status != 403 && status != 429 {
        return None;
    }
    let hour = now + 60 * 60;
    if let Some(secs) = retry_after.and_then(|s| s.trim().parse::<u64>().ok()) {
        return Some((now + secs).min(hour));
    }
    if remaining.map(str::trim) == Some("0") {
        return Some(reset.and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(hour).clamp(now + 60, hour));
    }
    // GitHub's other limit gives no time; it asks to wait at least a minute.
    (status == 429).then_some(now + 60)
}

/// Reads GitHub's "latest release" answer.
pub fn parse_latest(v: &Value) -> Option<Release> {
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    parse_version(&version)?;
    let page = v["html_url"].as_str().unwrap_or_default().to_string();
    let want = format!("jot-linux-x86_64-{version}.tar.gz");
    let bundle = v["assets"]
        .as_array()
        .and_then(|assets| assets.iter().find(|a| a["name"].as_str() == Some(want.as_str())))
        .and_then(|a| {
            let url = a["browser_download_url"].as_str()?.to_string();
            let sha = a["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
            (sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some((url, sha))
        });
    Some(Release { version, page, bundle })
}

fn parse_version(v: &str) -> Option<Vec<u64>> {
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// Whether version `a` is newer than `b` ("1.0.10" is newer than "1.0.9").
pub fn newer(a: &str, b: &str) -> bool {
    matches!((parse_version(a), parse_version(b)), (Some(a), Some(b)) if a > b)
}

/// Where install.sh puts Jot.
fn installed_path() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join(".local/bin/jot"))
}

/// Whether this copy is the installed one, so it can replace itself. (Not when run from a build folder.)
pub fn can_install_in_place() -> bool {
    let here = std::env::current_exe().and_then(|p| p.canonicalize());
    let installed = installed_path().map(|p| p.canonicalize());
    matches!((here, installed), (Ok(a), Some(Ok(b))) if a == b)
}

/// Downloads, checks and installs `release`, reporting download progress (0-100).
/// Returns the path of the new `jot`. Blocking: call from a worker thread.
pub fn install(release: &Release, progress: impl Fn(u32)) -> Result<PathBuf, String> {
    let (url, sha) = release.bundle.as_ref().ok_or("This release has no download for Linux.")?;
    let target = installed_path().ok_or("Couldn't find your home folder.")?;
    let dir = paths::data_dir().join("update");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let result = install_from(release, url, sha, &dir, &target, progress);
    let _ = std::fs::remove_dir_all(&dir);
    result.map(|_| target)
}

fn install_from(release: &Release, url: &str, sha: &str, dir: &Path, target: &Path, progress: impl Fn(u32)) -> Result<(), String> {
    let bundle = dir.join("jot.tar.gz");
    download(url, &bundle, progress)?;

    // The same file GitHub published?
    let out = Command::new("sha256sum").arg(&bundle).output().map_err(|e| format!("Couldn't check the download: {e}"))?;
    let got = String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    if got != sha {
        return Err("The download didn't match GitHub's checksum, so it wasn't installed.".into());
    }

    let unpacked = Command::new("tar")
        .arg("-xzf")
        .arg(&bundle)
        .arg("-C")
        .arg(dir)
        .status()
        .map_err(|e| format!("Couldn't unpack the update: {e}"))?;
    if !unpacked.success() {
        return Err("Couldn't unpack the update.".into());
    }
    let new_jot = dir.join("jot-linux/jot");

    // Make sure it runs here (right CPU and system libraries) before replacing anything.
    let version = Command::new(&new_jot)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("The new version won't start on this computer: {e}"))?;
    if String::from_utf8_lossy(&version.stdout).trim() != format!("jot {}", release.version) {
        return Err("The new version won't start on this computer, so it wasn't installed.".into());
    }

    // Copy it next to the old one, then rename over it: one atomic step. This running copy keeps its file.
    let staged = target.with_extension("new");
    std::fs::copy(&new_jot, &staged).map_err(|e| format!("Couldn't install the update: {e}"))?;
    let swapped = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
        .and_then(|_| std::fs::rename(&staged, target));
    if let Err(e) = swapped {
        let _ = std::fs::remove_file(&staged);
        return Err(format!("Couldn't install the update: {e}"));
    }
    if let Some(icon) = paths::icon_path() {
        let _ = std::fs::copy(dir.join("jot-linux/resources/jot.png"), icon);
    }
    Ok(())
}

fn download(url: &str, to: &Path, progress: impl Fn(u32)) -> Result<(), String> {
    let mut resp = agent(Duration::from_secs(600))
        .get(url)
        .header("User-Agent", concat!("jot/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Couldn't download the update: {e}"))?;
    if resp.status().as_u16() != 200 {
        return Err(format!("Couldn't download the update (HTTP {}).", resp.status().as_u16()));
    }
    let total = resp.body().content_length().unwrap_or(0);
    let mut reader = resp.body_mut().with_config().limit(200 << 20).reader();
    let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1 << 16];
    let (mut got, mut last) = (0u64, u32::MAX);
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        if total > 0 {
            let pct = (got * 100 / total).min(100) as u32;
            if pct != last {
                last = pct;
                progress(pct);
            }
        }
    }
    Ok(())
}

/// Opens the new Jot (at Settings, which shows its version) once this one has quit,
/// since only one copy of Jot runs at a time.
pub fn relaunch_after_exit(jot: &Path) -> Result<(), String> {
    Command::new("sh")
        .arg("-c")
        .arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec "$2" --settings"#)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(jot)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// A desktop notification that a new version is out. Clicking it opens Jot; "Update" installs it.
pub fn notify(version: &str, tx: async_channel::Sender<Msg>) {
    let summary = format!("Jot {version} is available");
    std::thread::spawn(move || {
        let icon = paths::icon_path().map(|p| p.display().to_string()).unwrap_or_else(|| "software-update-available".into());
        let shown = notify_rust::Notification::new()
            .appname("Jot")
            .summary(&summary)
            .body("Update now: it takes a few seconds, and your tasks stay as they are.")
            .icon(&icon)
            .action("default", "Open Jot")
            .action("update", "Update")
            .show();
        match shown {
            Ok(handle) => handle.wait_for_action(|action| {
                let _ = match action {
                    "update" => tx.try_send(Msg::Update(UpdateEvent::Install)),
                    "default" => tx.try_send(Msg::OpenFromNotification),
                    _ => Ok(()),
                };
            }),
            Err(e) => eprintln!("jot: couldn't show the update notice: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn backs_off_only_when_rate_limited() {
        let now = 1_000_000;
        assert_eq!(blocked_until(200, Some("0"), Some("1000500"), None, now), None);
        assert_eq!(blocked_until(304, Some("0"), Some("1000500"), None, now), None);
        assert_eq!(blocked_until(403, Some("12"), None, None, now), None); // forbidden for another reason
        assert_eq!(blocked_until(403, Some("0"), Some("1000500"), None, now), Some(1_000_500));
        assert_eq!(blocked_until(403, Some("0"), Some("9999999"), None, now), Some(now + 3600));
        assert_eq!(blocked_until(403, Some("0"), None, None, now), Some(now + 3600));
        assert_eq!(blocked_until(429, None, None, Some("30"), now), Some(now + 30));
        assert_eq!(blocked_until(429, None, None, None, now), Some(now + 60));
    }

    #[test]
    fn compares_versions() {
        assert!(newer("1.0.3", "1.0.2"));
        assert!(newer("1.0.10", "1.0.9"));
        assert!(newer("2.0.0", "1.9.9"));
        assert!(!newer("1.0.2", "1.0.2"));
        assert!(!newer("1.0.1", "1.0.2"));
        assert!(!newer("1.1.0-beta", "1.0.0"));
    }

    #[test]
    fn reads_the_latest_release() {
        let sha = "cb6782a7716caee57c4c575ca96c12b372ebd95b8970aaa9ef0e8a4f704e8cef";
        let v = json!({
            "tag_name": "v1.0.3",
            "html_url": "https://github.com/o/r/releases/tag/v1.0.3",
            "draft": false,
            "prerelease": false,
            "assets": [
                {"name": "notes.txt", "browser_download_url": "x", "digest": "sha256:00"},
                {"name": "jot-linux-x86_64-1.0.3.tar.gz", "browser_download_url": "https://dl/jot.tar.gz", "digest": format!("sha256:{sha}")}
            ]
        });
        let r = parse_latest(&v).unwrap();
        assert_eq!(r.version, "1.0.3");
        assert_eq!(r.bundle, Some(("https://dl/jot.tar.gz".into(), sha.into())));
    }

    #[test]
    fn no_bundle_without_a_checksum() {
        let v = json!({"tag_name": "v1.0.3", "assets": [{"name": "jot-linux-x86_64-1.0.3.tar.gz", "browser_download_url": "u"}]});
        assert_eq!(parse_latest(&v).unwrap().bundle, None);
        assert!(parse_latest(&json!({"tag_name": "v1.0.3", "prerelease": true})).is_none());
    }
}
