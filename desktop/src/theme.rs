//! HeadsetBridge look: dark, rounded, violet → cyan accent (shared with the Android app).

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};

/// Everything the user can change about the look. Colors are sRGBA (alpha = opacity).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Look {
    /// Preset this started from; "Custom" once any color is edited.
    pub preset: String,
    pub accent: [u8; 4],
    pub accent2: [u8; 4],
    pub background: [u8; 4],
    pub surface: [u8; 4],
    pub text: [u8; 4],
    /// Corner roundness of cards and buttons, 0..=24 px.
    pub radius: u8,
    /// Accent → second accent gradients on the logo and big buttons.
    pub gradients: bool,
}

impl Default for Look {
    fn default() -> Self {
        preset("Midnight").unwrap()
    }
}

/// (name, background, surface, text, accent, accent2), all #RRGGBBAA.
pub const PRESETS: [(&str, u32, u32, u32, u32, u32); 18] = [
    ("Midnight", 0x0E1015FF, 0x171A21FF, 0xE8EAF0FF, 0x7C8CFFFF, 0x38BDF8FF),
    ("Graphite", 0x121212FF, 0x1C1C1EFF, 0xF2F2F7FF, 0x0A84FFFF, 0x64D2FFFF),
    ("Aurora", 0x0B1215FF, 0x132027FF, 0xE6F1F2FF, 0x2DD4BFFF, 0xA3E635FF),
    ("Ember", 0x140F0DFF, 0x1F1815FF, 0xF5EDE8FF, 0xFF7A45FF, 0xFFC53DFF),
    ("Orchid", 0x120E17FF, 0x1C1624FF, 0xEFE8F6FF, 0xC084FCFF, 0xF472B6FF),
    ("Black", 0x000000FF, 0x101012FF, 0xFFFFFFFF, 0xF4F4F5FF, 0xA1A1AAFF),
    ("Paper", 0xF4F5F7FF, 0xFFFFFFFF, 0x15171CFF, 0x3B5BDBFF, 0x0CA678FF),
    ("Glass", 0x0E1015D0, 0xFFFFFF14, 0xF2F4F8FF, 0x7DD3FCFF, 0xC4B5FDFF),
    ("Frost", 0x10151CFF, 0x18212BFF, 0xE5ECF4FF, 0x88C0D0FF, 0x81A1C1FF),
    ("Ocean", 0x07131FFF, 0x0D1F30FF, 0xE3F2FDFF, 0x0EA5E9FF, 0x22D3EEFF),
    ("Forest", 0x0C130FFF, 0x142019FF, 0xE7F2EAFF, 0x4ADE80FF, 0xA3E635FF),
    ("Rose", 0x150D11FF, 0x22151BFF, 0xF8E8EEFF, 0xFB7185FF, 0xF9A8D4FF),
    ("Sunset", 0x150E14FF, 0x221622FF, 0xFBEDE6FF, 0xF97316FF, 0xEC4899FF),
    ("Slate", 0x0F172AFF, 0x1E293BFF, 0xE2E8F0FF, 0x94A3B8FF, 0x60A5FAFF),
    ("Neon", 0x07070CFF, 0x12121CFF, 0xF5F5FFFF, 0x22FFAAFF, 0xFF2BD6FF),
    ("Mint", 0x0B1414FF, 0x132222FF, 0xE6F7F4FF, 0x5EEAD4FF, 0x86EFACFF),
    ("Latte", 0xF3EEE8FF, 0xFFFBF6FF, 0x2B211AFF, 0xB45309FF, 0x0F766EFF),
    ("Sky", 0xEEF4FBFF, 0xFFFFFFFF, 0x0F1B2DFF, 0x2563EBFF, 0x06B6D4FF),
];

fn rgba(x: u32) -> [u8; 4] {
    x.to_be_bytes()
}

pub fn preset(name: &str) -> Option<Look> {
    let (n, bg, sf, tx, a, a2) = *PRESETS.iter().find(|p| p.0 == name)?;
    Some(Look {
        preset: n.into(),
        accent: rgba(a),
        accent2: rgba(a2),
        background: rgba(bg),
        surface: rgba(sf),
        text: rgba(tx),
        radius: 12,
        gradients: !matches!(n, "Black" | "Paper" | "Latte" | "Sky"),
    })
}

pub fn c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

/// "#RRGGBB" or "#RRGGBBAA" (the # is optional) → sRGBA.
pub fn parse_hex(s: &str) -> Option<[u8; 4]> {
    let h = s.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(rgba(v << 8 | 0xFF)),
        8 => Some(rgba(v)),
        _ => None,
    }
}

pub fn to_hex(c: [u8; 4]) -> String {
    if c[3] == 255 { format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]) } else { format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3]) }
}

/// Relative luminance 0..=1 (sRGB, alpha ignored).
pub fn luminance(c: [u8; 4]) -> f32 {
    let f = |x: u8| {
        let v = x as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

/// Black or white, whichever reads better on `c`.
pub fn readable_on(c: [u8; 4]) -> Color32 {
    if luminance(c) > 0.45 { Color32::from_rgb(12, 13, 16) } else { Color32::WHITE }
}

/// Colors derived from a Look, computed once per change.
#[derive(Clone)]
struct Palette {
    look: Look,
    light: bool,
}

static PALETTE: std::sync::RwLock<Option<Palette>> = std::sync::RwLock::new(None);

fn with<T>(f: impl FnOnce(&Palette) -> T) -> T {
    if let Some(p) = PALETTE.read().unwrap().as_ref() {
        return f(p);
    }
    let p = Palette { look: Look::default(), light: false };
    f(&p)
}

/// `a` moved toward white (dark themes) or black (light themes) by `t`.
fn lift(c: Color32, t: f32, light: bool) -> Color32 {
    let target = if light { Color32::BLACK } else { Color32::WHITE };
    let m = mix(c, target, t);
    Color32::from_rgba_unmultiplied(m.r(), m.g(), m.b(), c.a())
}

pub fn is_light() -> bool {
    with(|p| p.light)
}
pub fn bg() -> Color32 {
    with(|p| c32(p.look.background))
}
pub fn sidebar() -> Color32 {
    with(|p| lift(c32(p.look.background), 0.03, p.light))
}
pub fn surface() -> Color32 {
    with(|p| c32(p.look.surface))
}
pub fn surface_hi() -> Color32 {
    with(|p| {
        let s = c32(p.look.surface);
        let l = lift(s, 0.06, p.light);
        // Translucent surfaces get a little more body when raised.
        Color32::from_rgba_unmultiplied(l.r(), l.g(), l.b(), s.a().saturating_add(14))
    })
}
pub fn border() -> Color32 {
    with(|p| {
        let t = c32(p.look.text);
        Color32::from_rgba_unmultiplied(t.r(), t.g(), t.b(), if p.light { 28 } else { 20 })
    })
}
pub fn text() -> Color32 {
    with(|p| c32(p.look.text))
}
pub fn muted() -> Color32 {
    with(|p| mix(c32(p.look.text), c32(p.look.background), 0.42))
}
pub fn accent() -> Color32 {
    with(|p| c32(p.look.accent))
}
pub fn accent2() -> Color32 {
    with(|p| c32(p.look.accent2))
}
/// Text/icon color on top of the accent.
pub fn on_accent() -> Color32 {
    with(|p| readable_on(p.look.accent))
}
pub fn radius() -> u8 {
    with(|p| p.look.radius.min(24))
}
pub fn gradients() -> bool {
    with(|p| p.look.gradients)
}
/// Sunken fill for meters and wells.
pub fn well() -> Color32 {
    with(|p| if p.light { mix(c32(p.look.background), Color32::BLACK, 0.06) } else { mix(c32(p.look.background), Color32::BLACK, 0.35) })
}

/// Switches the look and restyles; cheap no-op when unchanged.
pub fn set_look(ctx: &egui::Context, look: &Look) {
    {
        let cur = PALETTE.read().unwrap();
        if cur.as_ref().is_some_and(|p| &p.look == look) {
            return;
        }
    }
    let light = luminance(look.background) > 0.5;
    *PALETTE.write().unwrap() = Some(Palette { look: look.clone(), light });
    apply(ctx);
}

pub const OK: Color32 = Color32::from_rgb(52, 211, 153);
pub const WARN: Color32 = Color32::from_rgb(245, 158, 11);
pub const DANGER: Color32 = Color32::from_rgb(244, 63, 94);

pub fn apply(ctx: &egui::Context) {
    let light = is_light();
    ctx.set_theme(if light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(24.0, FontFamily::Name(crate::text::SEMIBOLD.into()))),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Name(crate::text::MEDIUM.into()))),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        // Thin scroll bars that float over the content and fade away, instead of a fat track.
        style.spacing.scroll =
            egui::style::ScrollStyle { bar_width: 8.0, floating_width: 4.0, floating_allocated_width: 0.0, ..egui::style::ScrollStyle::floating() };
        style.spacing.button_padding = egui::vec2(16.0, 8.0);
        style.spacing.slider_width = 220.0;
        style.spacing.slider_rail_height = 6.0;
        style.spacing.interact_size.y = 30.0;
        let v = &mut style.visuals;
        v.dark_mode = !light;
        v.override_text_color = Some(text());
        v.panel_fill = bg();
        v.window_fill = mix(bg(), surface(), 0.9);
        v.window_stroke = Stroke::new(1.0, border());
        v.window_corner_radius = CornerRadius::same(radius().saturating_add(6));
        v.menu_corner_radius = CornerRadius::same(radius());
        v.extreme_bg_color = well();
        v.faint_bg_color = surface_hi();
        v.selection.bg_fill = accent().gamma_multiply(0.45);
        v.selection.stroke = Stroke::new(1.0, text());
        v.hyperlink_color = accent();
        v.slider_trailing_fill = true;
        let hover = lift(surface_hi(), 0.06, light);
        for (w, fill) in [
            (&mut v.widgets.noninteractive, surface()),
            (&mut v.widgets.inactive, surface_hi()),
            (&mut v.widgets.hovered, hover),
            (&mut v.widgets.active, lift(hover, 0.06, light)),
            (&mut v.widgets.open, surface_hi()),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = CornerRadius::same(radius().min(14));
            w.bg_stroke = Stroke::NONE;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border());
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, muted());
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, text());
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, text());
        v.widgets.active.fg_stroke = Stroke::new(1.0, text());
    });
}

pub fn card() -> egui::Frame {
    egui::Frame::new().fill(surface()).corner_radius(radius().saturating_add(4)).stroke(Stroke::new(1.0, border())).inner_margin(Margin::same(18))
}

/// A rounded rectangle filled with a diagonal gradient from `a` (top-left) to `b`.
pub fn gradient_rect(p: &egui::Painter, rect: egui::Rect, radius: f32, a: Color32, b: Color32) {
    use egui::epaint::{Mesh, Vertex, WHITE_UV};
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (rect.right_bottom() - egui::vec2(r, r), 0.0f32),
        (rect.left_bottom() + egui::vec2(r, -r), 90.0),
        (rect.left_top() + egui::vec2(r, r), 180.0),
        (rect.right_top() + egui::vec2(-r, r), 270.0),
    ];
    // Points round the outline, each with its outward direction, for a smooth edge.
    let mut pts = Vec::new();
    for (c, start) in corners {
        for i in 0..=12 {
            let ang = (start + i as f32 * 90.0 / 12.0).to_radians();
            let n = egui::vec2(ang.cos(), ang.sin());
            pts.push((c + n * r, n));
        }
    }
    let span = (rect.width() + rect.height()).max(1.0);
    let color = |pt: egui::Pos2| mix(a, b, ((pt.x - rect.left()) + (pt.y - rect.top())) / span);
    // A one-pixel ring fading to transparent: the anti-aliasing egui gives its own shapes.
    let f = 1.0 / p.pixels_per_point();
    let mut mesh = Mesh::default();
    mesh.vertices.push(Vertex { pos: rect.center(), uv: WHITE_UV, color: color(rect.center()) });
    for &(pt, n) in &pts {
        let inner = pt - n * (f / 2.0);
        mesh.vertices.push(Vertex { pos: inner, uv: WHITE_UV, color: color(inner) });
        mesh.vertices.push(Vertex { pos: pt + n * (f / 2.0), uv: WHITE_UV, color: Color32::TRANSPARENT });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        let (ii, io, ji, jo) = (1 + 2 * i, 2 + 2 * i, 1 + 2 * j, 2 + 2 * j);
        mesh.add_triangle(0, ii, ji);
        mesh.add_triangle(ii, io, jo);
        mesh.add_triangle(ii, jo, ji);
    }
    p.add(mesh);
}

/// The accent fill for logos and big buttons: a gradient when enabled, else flat.
pub fn accent_fill(p: &egui::Painter, rect: egui::Rect, radius: f32) {
    if gradients() {
        // A gentle sheen (accent toward half way to the second accent), not a rainbow.
        gradient_rect(p, rect, radius, mix(accent(), Color32::WHITE, 0.10), mix(accent(), accent2(), 0.55));
    } else {
        p.rect_filled(rect, radius, accent());
    }
}

/// Linear blend between two colors, t in 0..=1.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// The app icon: the headset glyph itself in the accent gradient, on a transparent background
/// (assets/app-icon.svg; assets/app-icon.png is the same at 1024 px).
pub const APP_ICON_SVG: &str = include_str!("../assets/app-icon.svg");

/// Rasterises an SVG to straight (non-premultiplied) RGBA, `size` pixels square.
pub fn render_svg_rgba(svg: &str, size: u32) -> Vec<u8> {
    use resvg::{tiny_skia, usvg};
    let Ok(tree) = usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()) else {
        return vec![0; (size * size * 4) as usize];
    };
    let Some(mut pix) = tiny_skia::Pixmap::new(size, size) else { return Vec::new() };
    let k = size as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pix.as_mut());
    pix.pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

/// App/window icon pixels at `size`: the user's own icon if they set one.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    crate::appicon::rgba(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_with_and_without_alpha() {
        assert_eq!(parse_hex("#7C8CFF"), Some([0x7C, 0x8C, 0xFF, 0xFF]));
        assert_eq!(parse_hex("ffffff14"), Some([255, 255, 255, 0x14]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#GGGGGG"), None);
        assert_eq!(to_hex([0x7C, 0x8C, 0xFF, 0xFF]), "#7C8CFF");
        assert_eq!(to_hex([255, 255, 255, 0x14]), "#FFFFFF14");
    }

    #[test]
    fn every_preset_loads_and_text_is_readable() {
        for p in PRESETS {
            let l = preset(p.0).unwrap();
            let (lt, lb) = (luminance(l.text), luminance(l.background));
            let contrast = (lt.max(lb) + 0.05) / (lt.min(lb) + 0.05);
            assert!(contrast >= 7.0, "{}: text contrast {contrast:.1}", p.0);
        }
        assert!(preset("Nope").is_none());
    }

    #[test]
    fn app_icon_renders_opaque_in_the_middle() {
        let px = icon_rgba(64);
        assert_eq!(px.len(), 64 * 64 * 4);
        assert!(px[3] == 0, "no background: corners are transparent");
        assert!(px.chunks(4).any(|p| p[3] == 255), "the glyph is drawn");
    }

    /// Dev helper: `cargo test -p hb-desktop write_icon_png -- --ignored` rewrites assets/app-icon.png.
    #[test]
    #[ignore]
    fn write_icon_png() {
        let px = icon_rgba(1024);
        let file = std::fs::File::create(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/app-icon.png")).unwrap();
        let mut enc = png::Encoder::new(file, 1024, 1024);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
    }

    /// Dev helper: `cargo test -p hb-desktop write_store_icons -- --ignored` rewrites the PNGs.
    #[test]
    #[ignore]
    fn write_store_icons() {
        let svg = include_str!("../assets/app-icon-square.svg");
        let px = render_svg_rgba(svg, 1024);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let file = std::fs::File::create(root.join("ios/App/Assets.xcassets/AppIcon.appiconset/icon-1024.png")).unwrap();
        let mut enc = png::Encoder::new(file, 1024, 1024);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
    }

    #[test]
    fn text_on_accent_picks_black_or_white() {
        assert_eq!(readable_on([255, 255, 255, 255]), Color32::from_rgb(12, 13, 16));
        assert_eq!(readable_on([20, 30, 120, 255]), Color32::WHITE);
    }
}

/// Whether the system is in dark mode; `None` when it has no preference or can't be asked.
pub fn system_dark() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        let conn = zbus::blocking::Connection::session().ok()?;
        let m = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "ReadOne",
                &("org.freedesktop.appearance", "color-scheme"),
            )
            .ok()?;
        let v: zbus::zvariant::OwnedValue = m.body().deserialize().ok()?;
        // 1 = prefer dark, 2 = prefer light, 0 = no preference.
        match u32::try_from(v).ok()? {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
    #[cfg(windows)]
    {
        let key =
            winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").ok()?;
        let light: u32 = key.get_value("AppsUseLightTheme").ok()?;
        Some(light == 0)
    }
}

/// A theme by name: built-in first, then the user's own.
pub fn find(name: &str, mine: &[Look]) -> Option<Look> {
    preset(name).or_else(|| mine.iter().find(|l| l.preset == name).cloned())
}

/// The look to show: the light or dark choice when following the system, else `look`.
pub fn effective(s: &crate::settings::Settings, system_dark: Option<bool>) -> Look {
    match (s.follow_system, system_dark) {
        (true, Some(dark)) => find(if dark { &s.dark_theme } else { &s.light_theme }, &s.custom_themes).unwrap_or_else(|| s.look.clone()),
        _ => s.look.clone(),
    }
}

/// A theme file's contents.
pub fn export_json(l: &Look) -> String {
    serde_json::to_string_pretty(l).unwrap_or_default()
}

/// Reads a theme file; the name is kept unless it clashes with a built-in or one of `mine`.
pub fn import_json(text: &str, mine: &[Look]) -> Result<Look, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not a theme file ({e})"))?;
    // Missing fields fall back to defaults, so make sure this really is a theme.
    if ["accent", "background", "surface", "text"].iter().any(|k| v.get(k).is_none()) {
        return Err("not a theme file (no colors in it)".into());
    }
    let mut l: Look = serde_json::from_value(v).map_err(|e| format!("not a theme file ({e})"))?;
    l.radius = l.radius.min(24);
    let base = if l.preset.trim().is_empty() { "Imported".to_string() } else { l.preset.trim().chars().take(40).collect() };
    let taken = |n: &str| PRESETS.iter().any(|p| p.0.eq_ignore_ascii_case(n)) || mine.iter().any(|m| m.preset == n);
    l.preset = if taken(&base) { (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap() } else { base };
    Ok(l)
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn export_then_import_keeps_colors_and_avoids_clashes() {
        let mut mine = vec![];
        let mut l = preset("Ocean").unwrap();
        l.preset = "Mine".into();
        let back = import_json(&export_json(&l), &mine).unwrap();
        assert_eq!(back, l);
        mine.push(back);
        assert_eq!(import_json(&export_json(&l), &mine).unwrap().preset, "Mine 2");
        let builtin = preset("Midnight").unwrap();
        assert_eq!(import_json(&export_json(&builtin), &[]).unwrap().preset, "Midnight 2");
        assert!(import_json("{}", &[]).is_err());
    }

    #[test]
    fn follows_the_system() {
        let mut s = crate::settings::Settings { look: preset("Ember").unwrap(), ..Default::default() };
        assert_eq!(effective(&s, Some(true)).preset, "Ember", "off: the chosen look");
        s.follow_system = true;
        assert_eq!(effective(&s, Some(true)).preset, s.dark_theme);
        assert_eq!(effective(&s, Some(false)).preset, s.light_theme);
        assert_eq!(effective(&s, None).preset, "Ember", "no preference: the chosen look");
    }
}
