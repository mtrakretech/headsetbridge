//! Icons from the bundled Lucide icon font (ISC), drawn as crisp glyphs.

use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Rect, Vec2};

#[derive(Clone, Copy)]
pub enum Icon {
    Home,
    Phone,
    Gear,
    Speaker,
    Muted,
    Headphones,
    Bell,
    Play,
    Pause,
    Next,
    Prev,
    Monitor,
    Call,
    Palette,
    Close,
    Minimize,
    Maximize,
}

impl Icon {
    /// The icon's code point in lucide.ttf (from lucide-static's codepoints.json).
    fn glyph(self) -> char {
        let cp = match self {
            Icon::Home => 0xe0f5,       // house
            Icon::Phone => 0xe163,      // smartphone
            Icon::Gear => 0xe154,       // settings
            Icon::Speaker => 0xe1ab,    // volume-2
            Icon::Muted => 0xe1ac,      // volume-x
            Icon::Headphones => 0xe0f1, // headphones
            Icon::Bell => 0xe059,       // bell
            Icon::Play => 0xe13c,       // play
            Icon::Pause => 0xe12e,      // pause
            Icon::Next => 0xe160,       // skip-forward
            Icon::Prev => 0xe15f,       // skip-back
            Icon::Monitor => 0xe11d,    // monitor
            Icon::Call => 0xe133,       // phone
            Icon::Palette => 0xe1dd,    // palette
            Icon::Close => 0xe1b2,      // x
            Icon::Minimize => 0xe11c,   // minus
            Icon::Maximize => 0xe167,   // square
        };
        char::from_u32(cp).unwrap_or('?')
    }
}

/// Paints `icon` centred in `rect`, sized to fit it.
pub fn paint(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width().min(rect.height());
    let font = FontId::new(s, FontFamily::Name(crate::text::ICONS.into()));
    p.text(rect.center(), Align2::CENTER_CENTER, icon.glyph(), font, color);
}

/// Allocates a square and paints an icon in it.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, color);
    resp
}
