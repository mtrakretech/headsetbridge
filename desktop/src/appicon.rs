//! The app's own icon, which the user can replace with a PNG, JPG-free PNG or SVG of their own,
//! tinted and sized. Used for the window, the tray, the app menu and the sidebar logo.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tint {
    #[default]
    Original,
    Accent,
    White,
    Grey,
}

impl Tint {
    pub const ALL: [Tint; 4] = [Tint::Original, Tint::Accent, Tint::White, Tint::Grey];
    pub fn label(self) -> &'static str {
        match self {
            Tint::Original => "Original",
            Tint::Accent => "Accent",
            Tint::White => "White",
            Tint::Grey => "Grey",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IconPrefs {
    pub tint: Tint,
    /// Sidebar logo size in points.
    pub size: f32,
    /// Accent colour used for the Accent tint (RGB).
    pub accent: [u8; 3],
}

impl Default for IconPrefs {
    fn default() -> Self {
        IconPrefs { tint: Tint::Original, size: 36.0, accent: [0x0A, 0x84, 0xFF] }
    }
}

fn dir() -> PathBuf {
    crate::settings::config_dir()
}
fn prefs_path() -> PathBuf {
    dir().join("icon.json")
}
/// The user's picture, kept as given: custom-icon.png or custom-icon.svg.
fn custom_file() -> Option<PathBuf> {
    ["png", "svg"].iter().map(|e| dir().join(format!("custom-icon.{e}"))).find(|p| p.exists())
}

fn state() -> &'static Mutex<IconPrefs> {
    static S: OnceLock<Mutex<IconPrefs>> = OnceLock::new();
    S.get_or_init(|| {
        let p = std::fs::read_to_string(prefs_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Mutex::new(p)
    })
}

pub fn prefs() -> IconPrefs {
    state().lock().unwrap().clone()
}

pub fn set_prefs(p: IconPrefs) {
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(prefs_path(), serde_json::to_string_pretty(&p).unwrap_or_default());
    *state().lock().unwrap() = p;
    bump();
}

/// Changes each time the picture or its look changes, so textures can be rebuilt.
pub fn version() -> u64 {
    VERSION.load(std::sync::atomic::Ordering::Relaxed)
}
static VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
fn bump() {
    VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn has_custom() -> bool {
    custom_file().is_some()
}

/// Uses `src` (PNG or SVG) as the icon. Checks that it can be drawn first.
pub fn set_custom(src: &Path) -> Result<(), String> {
    let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let ext = match ext.as_str() {
        "png" => "png",
        "svg" => "svg",
        _ => return Err("Choose a PNG or SVG file (save JPG pictures as PNG first)".into()),
    };
    let bytes = std::fs::read(src).map_err(|e| format!("Couldn't read it: {e}"))?;
    if raster(ext, &bytes, 64).is_none() {
        return Err("That picture couldn't be read".into());
    }
    reset_custom();
    let _ = std::fs::create_dir_all(dir());
    std::fs::write(dir().join(format!("custom-icon.{ext}")), bytes).map_err(|e| e.to_string())?;
    bump();
    Ok(())
}

pub fn reset_custom() {
    for e in ["png", "svg"] {
        let _ = std::fs::remove_file(dir().join(format!("custom-icon.{e}")));
    }
    bump();
}

/// The icon at `size` px, square, straight RGBA, with the chosen tint.
pub fn rgba(size: u32) -> Vec<u8> {
    let p = prefs();
    let base = custom_file()
        .and_then(|f| {
            let ext = f.extension()?.to_str()?.to_string();
            raster(&ext, &std::fs::read(&f).ok()?, size)
        })
        .unwrap_or_else(|| crate::theme::render_svg_rgba(crate::theme::APP_ICON_SVG, size));
    tint(base, p.tint, p.accent)
}

fn raster(ext: &str, bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    match ext {
        "svg" => {
            let text = std::str::from_utf8(bytes).ok()?;
            resvg::usvg::Tree::from_str(text, &Default::default(), &Default::default()).ok()?;
            Some(crate::theme::render_svg_rgba(text, size))
        }
        _ => {
            let (w, h, px) = crate::clipboard::decode_png(bytes)?;
            Some(fit_square(w, h, &px, size as usize))
        }
    }
}

/// Scales a picture to fit a `n`×`n` square (centred, transparent around), box-filtered.
pub fn fit_square(w: usize, h: usize, px: &[u8], n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 4];
    if w == 0 || h == 0 || n == 0 {
        return out;
    }
    let k = n as f32 / w.max(h) as f32;
    let (dw, dh) = (((w as f32 * k).round() as usize).max(1), ((h as f32 * k).round() as usize).max(1));
    let (ox, oy) = ((n - dw.min(n)) / 2, (n - dh.min(n)) / 2);
    for y in 0..dh.min(n) {
        let (sy0, sy1) = (y * h / dh, ((y + 1) * h / dh).max(y * h / dh + 1).min(h));
        for x in 0..dw.min(n) {
            let (sx0, sx1) = (x * w / dw, ((x + 1) * w / dw).max(x * w / dw + 1).min(w));
            let mut acc = [0u32; 4];
            let mut cnt = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = (sy * w + sx) * 4;
                    let a = px[i + 3] as u32;
                    acc[0] += px[i] as u32 * a;
                    acc[1] += px[i + 1] as u32 * a;
                    acc[2] += px[i + 2] as u32 * a;
                    acc[3] += a;
                    cnt += 1;
                }
            }
            let o = ((oy + y) * n + ox + x) * 4;
            for c in 0..3 {
                out[o + c] = acc[c].checked_div(acc[3]).unwrap_or(0) as u8;
            }
            out[o + 3] = (acc[3] / cnt.max(1)) as u8;
        }
    }
    out
}

fn tint(mut px: Vec<u8>, t: Tint, accent: [u8; 3]) -> Vec<u8> {
    for p in px.chunks_mut(4) {
        match t {
            Tint::Original => return px,
            Tint::Accent => p[..3].copy_from_slice(&accent),
            Tint::White => p[..3].copy_from_slice(&[255, 255, 255]),
            Tint::Grey => {
                let g = (0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32) as u8;
                p[..3].copy_from_slice(&[g, g, g]);
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_square_centres_and_keeps_aspect() {
        // 4×2 opaque red into 4×4: rows 1 and 2 filled, 0 and 3 transparent.
        let px: Vec<u8> = (0..8).flat_map(|_| [255, 0, 0, 255]).collect();
        let out = fit_square(4, 2, &px, 4);
        let alpha = |x: usize, y: usize| out[(y * 4 + x) * 4 + 3];
        assert_eq!((alpha(0, 0), alpha(0, 1), alpha(3, 2), alpha(3, 3)), (0, 255, 255, 0));
        assert_eq!(&out[(4 + 1) * 4..(4 + 1) * 4 + 3], &[255, 0, 0]);
    }

    #[test]
    fn tints_keep_alpha() {
        let px = vec![10, 20, 30, 128];
        assert_eq!(tint(px.clone(), Tint::White, [0; 3]), vec![255, 255, 255, 128]);
        assert_eq!(tint(px.clone(), Tint::Accent, [1, 2, 3]), vec![1, 2, 3, 128]);
        assert_eq!(tint(px.clone(), Tint::Original, [0; 3]), px);
    }
}
