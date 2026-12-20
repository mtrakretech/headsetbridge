//! The system's "open files" dialog, run off the UI thread.

use std::path::PathBuf;

/// Asks the user for files to send; `None` if cancelled or no dialog is available.
pub fn files(title: &str) -> Option<Vec<PathBuf>> {
    #[cfg(target_os = "linux")]
    {
        if let Some(v) = portal(title) {
            return Some(v).filter(|v| !v.is_empty());
        }
        zenity(title)
    }
    #[cfg(windows)]
    {
        windows_dialog(title)
    }
}

/// The desktop portal's file chooser (GNOME, KDE and others). `None` if there is no portal;
/// `Some(empty)` if the user cancelled.
#[cfg(target_os = "linux")]
fn portal(title: &str) -> Option<Vec<PathBuf>> {
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedValue, Value};
    let conn = zbus::blocking::Connection::session().ok()?;
    let token = format!("hb{}", std::process::id());
    let sender = conn.unique_name()?.trim_start_matches(':').replace('.', "_");
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    // Listen before asking, so the answer can't be missed.
    let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.portal.Desktop", path.as_str(), "org.freedesktop.portal.Request").ok()?;
    let mut answers = proxy.receive_signal("Response").ok()?;
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("handle_token", Value::from(token.as_str()));
    opts.insert("multiple", Value::from(true));
    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.FileChooser"),
        "OpenFile",
        &("", title, opts),
    )
    .ok()?;
    let msg = answers.next()?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().ok()?;
    if code != 0 {
        return Some(Vec::new());
    }
    let uris: Vec<String> = results.get("uris").and_then(|v| Vec::<String>::try_from(v.clone()).ok()).unwrap_or_default();
    Some(uris.iter().filter_map(|u| file_uri_to_path(u)).collect())
}

/// `file:///a%20b` → `/a b`
#[cfg_attr(windows, allow(dead_code))]
pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
    }
    #[cfg(not(unix))]
    Some(PathBuf::from(String::from_utf8_lossy(&out).to_string()))
}

#[cfg(target_os = "linux")]
fn zenity(title: &str) -> Option<Vec<PathBuf>> {
    let out = std::process::Command::new("zenity").args(["--file-selection", "--multiple", "--separator=\n", "--title", title]).output().ok()?;
    let v: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout).lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    (!v.is_empty()).then_some(v)
}

#[cfg(windows)]
fn windows_dialog(title: &str) -> Option<Vec<PathBuf>> {
    use std::os::windows::process::CommandExt;
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Multiselect = $true; $d.Title = '{}'; if ($d.ShowDialog() -eq 'OK') {{ $d.FileNames -join \"`n\" }}",
        title.replace('\'', "''")
    );
    let out = std::process::Command::new("powershell").args(["-NoProfile", "-STA", "-Command", &script]).creation_flags(0x0800_0000).output().ok()?;
    let v: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect();
    (!v.is_empty()).then_some(v)
}

#[cfg(test)]
mod tests {
    #[test]
    fn uris_become_paths() {
        assert_eq!(super::file_uri_to_path("file:///home/a/My%20Song.mp3").unwrap(), std::path::PathBuf::from("/home/a/My Song.mp3"));
        assert_eq!(super::file_uri_to_path("file:///x/%D9%83.txt").unwrap(), std::path::PathBuf::from("/x/ك.txt"));
        assert!(super::file_uri_to_path("https://x").is_none());
        assert_eq!(super::file_uri_to_path("file:///a%2").unwrap(), std::path::PathBuf::from("/a%2"));
    }
}
