//! HeadsetBridge look: dark, rounded, violet → cyan accent (shared with the Android app).

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle};

pub const BG: Color32 = Color32::from_rgb(13, 15, 20);
pub const SIDEBAR: Color32 = Color32::from_rgb(18, 21, 28);
pub const CARD: Color32 = Color32::from_rgb(24, 28, 37);
pub const CARD_HI: Color32 = Color32::from_rgb(32, 37, 48);
pub const BORDER: Color32 = Color32::from_rgb(40, 46, 58);
pub const TEXT: Color32 = Color32::from_rgb(234, 236, 242);
pub const MUTED: Color32 = Color32::from_rgb(140, 148, 166);
/// Accent palettes (name, main, second), the same six as the phone app.
pub const ACCENTS: [(&str, Color32, Color32); 6] = [
    ("Violet", Color32::from_rgb(124, 92, 255), Color32::from_rgb(34, 211, 238)),
    ("Ocean", Color32::from_rgb(59, 130, 246), Color32::from_rgb(45, 212, 191)),
    ("Emerald", Color32::from_rgb(16, 185, 129), Color32::from_rgb(163, 230, 53)),
    ("Sunset", Color32::from_rgb(249, 115, 22), Color32::from_rgb(244, 63, 94)),
    ("Rose", Color32::from_rgb(236, 72, 153), Color32::from_rgb(167, 139, 250)),
    ("Gold", Color32::from_rgb(234, 179, 8), Color32::from_rgb(249, 115, 22)),
];

static ACCENT_INDEX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The palette at `i`, falling back to the first one for unknown indexes.
pub fn palette(i: usize) -> (&'static str, Color32, Color32) {
    ACCENTS.get(i).copied().unwrap_or(ACCENTS[0])
}

pub fn accent() -> Color32 {
    palette(ACCENT_INDEX.load(std::sync::atomic::Ordering::Relaxed)).1
}

pub fn accent2() -> Color32 {
    palette(ACCENT_INDEX.load(std::sync::atomic::Ordering::Relaxed)).2
}

/// Switches the accent and restyles; cheap no-op when unchanged.
pub fn set_accent(ctx: &egui::Context, i: usize) {
    if ACCENT_INDEX.swap(i, std::sync::atomic::Ordering::Relaxed) != i {
        apply(ctx);
    }
}
pub const OK: Color32 = Color32::from_rgb(52, 211, 153);
pub const WARN: Color32 = Color32::from_rgb(245, 158, 11);
pub const DANGER: Color32 = Color32::from_rgb(244, 63, 94);

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(24.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.0, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(13.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        style.spacing.button_padding = egui::vec2(16.0, 8.0);
        style.spacing.slider_width = 220.0;
        style.spacing.slider_rail_height = 6.0;
        style.spacing.interact_size.y = 30.0;
        let v = &mut style.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(TEXT);
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(20);
        v.menu_corner_radius = CornerRadius::same(12);
        v.extreme_bg_color = Color32::from_rgb(10, 12, 16);
        v.faint_bg_color = CARD_HI;
        v.selection.bg_fill = accent();
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.hyperlink_color = accent2();
        v.slider_trailing_fill = true;
        for (w, fill) in [
            (&mut v.widgets.noninteractive, CARD),
            (&mut v.widgets.inactive, CARD_HI),
            (&mut v.widgets.hovered, Color32::from_rgb(44, 50, 64)),
            (&mut v.widgets.active, Color32::from_rgb(52, 58, 74)),
            (&mut v.widgets.open, CARD_HI),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.corner_radius = CornerRadius::same(10);
            w.bg_stroke = Stroke::NONE;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    });
}

pub fn card() -> egui::Frame {
    egui::Frame::new().fill(CARD).corner_radius(16).stroke(Stroke::new(1.0, BORDER)).inner_margin(Margin::same(18))
}

/// Linear blend between two colors, t in 0..=1.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// App/window icon: accent gradient disc with a white headphone arc.
pub fn icon_rgba(size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    let c = size as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let d = (dx * dx + dy * dy).sqrt() / c;
            let i = ((y * size + x) * 4) as usize;
            if d > 1.0 {
                continue;
            }
            let col = mix(ACCENTS[0].1, ACCENTS[0].2, (x + y) as f32 / (2 * size) as f32);
            let (mut r, mut g, mut b) = (col.r(), col.g(), col.b());
            // Headband: upper ring segment; ear cups: two rounded blocks.
            let ring = (d - 0.55).abs() < 0.07 && dy < 0.1 * c;
            let cup = dy > -0.05 * c && dy < 0.42 * c && (dx.abs() - 0.52 * c).abs() < 0.13 * c;
            if ring || cup {
                (r, g, b) = (255, 255, 255);
            }
            let alpha = ((1.0 - d) * c * 2.0).clamp(0.0, 1.0);
            px[i..i + 4].copy_from_slice(&[r, g, b, (alpha * 255.0) as u8]);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_accent_falls_back_to_violet() {
        assert_eq!(palette(99).0, "Violet");
        assert_eq!(palette(3).0, "Sunset");
    }
}
