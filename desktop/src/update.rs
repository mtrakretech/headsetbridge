//! Updates from GitHub releases: check the latest release, download this app's binary,
//! verify it against the release's SHA256SUMS and swap it in.

use std::io::Read;

/// Where releases are published.
pub const REPO: &str = "mtrakretech/headsetbridge";
/// This app's asset in each release.
#[cfg(not(windows))]
pub const ASSET: &str = "hb-desktop-linux-x86_64";
#[cfg(windows)]
pub const ASSET: &str = "hb-desktop-windows-x86_64.exe";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const MAX_BINARY: u64 = 200 * 1024 * 1024;

/// Public key (Ed25519) that releases' `SHA256SUMS` are signed with. The private half lives
/// only in the GitHub secret `HB_UPDATE_KEY`. Without a valid signature nothing is installed.
const UPDATE_PUBLIC_KEY: [u8; 32] = [
    0x26, 0x11, 0x5f, 0xed, 0x9a, 0x18, 0x01, 0xed, 0xd4, 0x54, 0x2f, 0x67, 0xe7, 0x64, 0x78, 0xbb, 0x99, 0xc7, 0x00, 0xeb, 0x50, 0x7e, 0xb4, 0x0b, 0x3f, 0x02,
    0x67, 0x16, 0x7a, 0xc0, 0x81, 0x29,
];

/// Whether `sig` is a valid signature of `data` by the release key.
pub fn signature_ok(data: &[u8], sig: &[u8]) -> bool {
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, UPDATE_PUBLIC_KEY).verify(data, sig).is_ok()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub binary_url: String,
    pub sums_url: String,
    pub sig_url: Option<String>,
}

/// "v1.2.3" or "1.2.3" → (1, 2, 3).
pub fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|x| x.parse::<u32>().ok());
    let r = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(r)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse_version(latest), parse_version(current)), (Some(l), Some(c)) if l > c)
}

/// HTTPS on GitHub's own hosts only.
pub fn trusted_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    host == "github.com" || host == "api.github.com" || host.ends_with(".githubusercontent.com")
}

/// The fields we need from GitHub's "latest release" JSON.
pub fn parse_release(json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = v["tag_name"].as_str()?;
    let assets = v["assets"].as_array()?;
    let url = |name: &str| assets.iter().find(|a| a["name"] == name).and_then(|a| a["browser_download_url"].as_str()).map(str::to_string);
    Some(Release {
        version: tag.trim_start_matches('v').to_string(),
        notes: v["body"].as_str().unwrap_or("").to_string(),
        binary_url: url(ASSET)?,
        sums_url: url("SHA256SUMS")?,
        sig_url: url("SHA256SUMS.sig"),
    })
}

/// The SHA-256 a `sha256sum`-style file lists for `name`, lowercase.
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut p = l.split_whitespace();
        let (hash, file) = (p.next()?, p.next()?);
        (file.trim_start_matches('*') == name).then(|| hash.to_ascii_lowercase())
    })
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    if !trusted_url(url) {
        return Err(format!("refusing to download from {url}"));
    }
    // Timeouts so an offline PC (LAN or hotspot only) reports "couldn't check" quickly
    // instead of leaving the update check hanging.
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(8)))
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut resp =
        agent.get(url).header("User-Agent", "HeadsetBridge-updater").header("Accept", "application/vnd.github+json").call().map_err(|e| match e {
            ureq::Error::StatusCode(404) => "no release published yet".to_string(),
            e => e.to_string(),
        })?;
    let mut out = Vec::new();
    resp.body_mut().as_reader().take(limit).read_to_end(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The latest release, if it is newer than this build.
pub fn check() -> Result<Option<Release>, String> {
    let body = get(&format!("https://api.github.com/repos/{REPO}/releases?per_page=15"), 4 * 1024 * 1024)?;
    Ok(pick_release(&String::from_utf8_lossy(&body)).filter(|r| is_newer(&r.version, CURRENT)))
}

/// The newest published release in a GitHub release list that has a build for this PC.
/// A release may ship without one, so "latest" alone is not enough.
pub fn pick_release(list_json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(list_json).ok()?;
    let mut best: Option<Release> = None;
    for o in v.as_array()? {
        if o["draft"].as_bool() == Some(true) || o["prerelease"].as_bool() == Some(true) {
            continue;
        }
        if let Some(r) = parse_release(&o.to_string())
            && best.as_ref().is_none_or(|b| is_newer(&r.version, &b.version))
        {
            best = Some(r);
        }
    }
    best
}

/// How often a running app looks for a new release.
pub const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

/// Whether it is time to ask GitHub again: checking is on, nothing is in progress or
/// already downloaded, and the last check is at least `CHECK_EVERY` ago (or never happened).
pub fn should_check(enabled: bool, idle: bool, last: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    enabled && idle && last.is_none_or(|t| now.saturating_duration_since(t) >= CHECK_EVERY)
}

/// This app's binary on disk. Once the update has been renamed over it, Linux reports the
/// running (old, now unlinked) file as "<path> (deleted)"; the path itself is still right.
pub fn exe_path() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(strip_deleted(exe))
}

fn strip_deleted(p: std::path::PathBuf) -> std::path::PathBuf {
    match p.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => std::path::PathBuf::from(s),
        None => p,
    }
}

/// Where a downloaded, verified update waits until the user restarts.
fn staged_path() -> Result<std::path::PathBuf, String> {
    Ok(exe_path()?.with_extension("new"))
}

/// Downloads the release's binary and verifies it against SHA256SUMS. Nothing is replaced
/// yet: the verified file waits next to the app until `apply_and_restart`.
pub fn download(r: &Release) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let sums_raw = get(&r.sums_url, 64 * 1024)?;
    // The checksums themselves must be signed by us: a bare checksum from the same place as
    // the binary proves nothing if that place was tampered with.
    let sig_url = r.sig_url.as_deref().ok_or("this release is not signed; nothing was installed")?;
    if !signature_ok(&sums_raw, &get(sig_url, 1024)?) {
        return Err("the release signature is not valid; nothing was installed".into());
    }
    let sums = String::from_utf8_lossy(&sums_raw).to_string();
    let want = sum_for(&sums, ASSET).ok_or("release has no checksum for this PC's build")?;
    let bin = get(&r.binary_url, MAX_BINARY)?;
    let got = format!("{:x}", Sha256::digest(&bin));
    if got != want {
        return Err("download is damaged (checksum mismatch); nothing changed".into());
    }
    let tmp = staged_path()?;
    std::fs::write(&tmp, &bin).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Swaps the verified download in and restarts into it. Only called on the user's click.
pub fn apply_and_restart() -> Result<(), String> {
    let exe = exe_path()?;
    let staged = staged_path()?;
    if !staged.exists() {
        return Err("the downloaded update is missing; check for updates again".into());
    }
    // Windows can't replace a running exe, but it can rename it: move it aside first.
    #[cfg(windows)]
    {
        let old = exe.with_extension("old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&exe, &old).map_err(|e| format!("couldn't install the update: {e}"))?;
    }
    // Renaming over a running binary is fine on Linux: this process keeps the old file.
    std::fs::rename(&staged, &exe).map_err(|e| format!("couldn't install the update: {e}"))?;
    restart_into(&exe)
}

/// Removes the previous exe that `apply_and_restart` moved aside on Windows.
pub fn cleanup_after_update() {
    if let Ok(exe) = exe_path() {
        let _ = std::fs::remove_file(exe.with_extension("old"));
    }
}

/// Starts a fresh copy of this app and exits (after restoring a backup).
pub fn restart() -> Result<(), String> {
    restart_into(&exe_path()?)
}

/// Starts `exe` (the new binary) and exits this one. If it can't be started, this copy
/// keeps running and reports why, instead of quitting with nothing to take its place.
fn restart_into(exe: &std::path::Path) -> Result<(), String> {
    // The new copy waits for this one to let go of the UDP port and the instance lock.
    std::process::Command::new(exe).arg("--after-update").spawn().map_err(|e| format!("installed, but couldn't restart ({e}); quit and open the app again"))?;
    crate::pc_capture::recover_stale_mute(&crate::settings::config_dir());
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_signature_is_accepted_and_tampering_rejected() {
        // "hello" signed with the release key using `openssl pkeyutl -sign -rawin`.
        let sig: [u8; 64] = [
            0x33, 0xe2, 0xf8, 0x55, 0x1c, 0x4d, 0x52, 0xa0, 0x95, 0x09, 0x93, 0x10, 0xe5, 0x6f, 0xe6, 0xc7, 0x3a, 0x42, 0x18, 0xd5, 0x7e, 0x3a, 0x8e, 0xdc,
            0xe3, 0x88, 0x2a, 0x70, 0xd1, 0x60, 0xb8, 0x6b, 0xe3, 0xab, 0x40, 0x2e, 0x43, 0xa2, 0x9b, 0x23, 0xf0, 0x5a, 0x47, 0x3b, 0xc9, 0x8e, 0x1d, 0x0f,
            0x16, 0x6b, 0x51, 0x24, 0xce, 0xe8, 0xdb, 0xfb, 0x04, 0xee, 0xf2, 0xd6, 0x19, 0x69, 0x6c, 0x07,
        ];
        assert!(signature_ok(b"hello", &sig));
        assert!(!signature_ok(b"hellp", &sig));
    }

    #[test]
    fn deleted_suffix_is_dropped() {
        assert_eq!(strip_deleted("/opt/hb/hb-desktop (deleted)".into()), std::path::PathBuf::from("/opt/hb/hb-desktop"));
        assert_eq!(strip_deleted("/opt/hb/hb-desktop".into()), std::path::PathBuf::from("/opt/hb/hb-desktop"));
    }

    #[test]
    fn garbage_signature_is_rejected() {
        assert!(!signature_ok(b"abc", &[0u8; 64]));
        assert!(!signature_ok(b"abc", b"short"));
    }

    const RELEASE: &str = r#"{"tag_name":"v0.3.1","body":"Faster pairing","assets":[
        {"name":"HeadsetBridge-0.3.1.apk","browser_download_url":"https://github.com/o/r/releases/download/v0.3.1/HeadsetBridge-0.3.1.apk"},
        {"name":"hb-desktop-linux-x86_64","browser_download_url":"https://github.com/o/r/releases/download/v0.3.1/hb-desktop-linux-x86_64"},
        {"name":"hb-desktop-windows-x86_64.exe","browser_download_url":"https://github.com/o/r/releases/download/v0.3.1/hb-desktop-windows-x86_64.exe"},
        {"name":"SHA256SUMS","browser_download_url":"https://github.com/o/r/releases/download/v0.3.1/SHA256SUMS"}]}"#;

    #[test]
    fn versions_compare_numerically() {
        assert_eq!(parse_version("v0.10.2"), Some((0, 10, 2)));
        assert_eq!(parse_version("1.2"), None);
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn release_gives_binary_and_checksum_urls() {
        let r = parse_release(RELEASE).unwrap();
        assert_eq!(r.version, "0.3.1");
        assert_eq!(r.notes, "Faster pairing");
        assert!(r.binary_url.ends_with(&format!("/{ASSET}")));
        assert!(r.sums_url.ends_with("/SHA256SUMS"));
    }

    #[test]
    fn checksum_is_found_by_file_name() {
        let sums = "abc123  HeadsetBridge-0.3.1.apk\nDEF456 *hb-desktop-linux-x86_64\n";
        assert_eq!(sum_for(sums, "hb-desktop-linux-x86_64"), Some("def456".into()));
        assert_eq!(sum_for(sums, "missing"), None);
    }

    #[test]
    fn checks_at_start_then_every_six_hours() {
        let now = std::time::Instant::now();
        assert!(should_check(true, true, None, now));
        assert!(!should_check(false, true, None, now));
        assert!(!should_check(true, false, None, now));
        assert!(!should_check(true, true, Some(now), now));
        assert!(should_check(true, true, Some(now), now + CHECK_EVERY));
    }

    #[test]
    fn only_github_downloads_are_trusted() {
        assert!(trusted_url("https://github.com/o/r/releases/download/v1/x"));
        assert!(trusted_url("https://objects.githubusercontent.com/abc"));
        assert!(!trusted_url("http://github.com/o/r/x"));
        assert!(!trusted_url("https://github.com.evil.io/x"));
    }
}

#[cfg(test)]
mod pick_tests {
    use super::*;

    fn rel(tag: &str, with_build: bool) -> String {
        let a = if with_build { format!(r#"{{"name":"{ASSET}","browser_download_url":"https://github.com/x/{ASSET}"}},"#) } else { String::new() };
        format!(
            r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"body":"","assets":[{a}{{"name":"SHA256SUMS","browser_download_url":"https://github.com/x/SHA256SUMS"}}]}}"#
        )
    }

    #[test]
    fn skips_releases_without_a_build() {
        let list = format!("[{},{}]", rel("v0.4.1", false), rel("v0.4.0", true));
        assert_eq!(pick_release(&list).unwrap().version, "0.4.0");
    }

    #[test]
    fn none_when_no_build_anywhere() {
        assert!(pick_release(&format!("[{}]", rel("v0.4.1", false))).is_none());
    }
}
