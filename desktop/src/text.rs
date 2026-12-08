//! Fonts and text direction: Kurdish (Sorani), Arabic and Persian show joined and right-to-left.

use eframe::egui;

const ARABIC: &[u8] = include_bytes!("../assets/fonts/NotoSansArabic-Regular.ttf");

/// The default fonts plus Noto Sans Arabic as a fallback, so Arabic-script text renders.
pub fn font_definitions() -> egui::FontDefinitions {
    let mut f = egui::FontDefinitions::default();
    f.font_data.insert("noto-arabic".into(), std::sync::Arc::new(egui::FontData::from_static(ARABIC)));
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        f.families.entry(fam).or_default().push("noto-arabic".into());
    }
    f
}

/// Arabic-script letters (Arabic, Persian, Kurdish Sorani, Urdu) and Hebrew.
fn is_rtl(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

fn is_ltr(c: char) -> bool {
    c.is_alphabetic() && !is_rtl(c)
}

/// Whether text reads right to left: its first letter is Arabic-script.
pub fn reads_rtl(s: &str) -> bool {
    s.chars().find(|&c| is_rtl(c) || is_ltr(c)).is_some_and(is_rtl)
}

/// Text in the order egui should draw it. egui shapes each Arabic-script run right to
/// left itself, but lays runs out left to right; a right-to-left sentence needs its runs
/// in reverse so it reads from the right. Left-to-right text is returned unchanged.
pub fn display(s: &str) -> String {
    if !reads_rtl(s) {
        return s.to_string();
    }
    s.lines().map(display_line).collect::<Vec<_>>().join("\n")
}

fn display_line(line: &str) -> String {
    // Group words into runs: right-to-left words stand alone, consecutive left-to-right
    // words (English, numbers) stay together and keep their own order.
    let mut runs: Vec<String> = Vec::new();
    let mut ltr_open = false;
    for w in line.split(' ') {
        let ltr = !w.chars().any(is_rtl) && w.chars().any(|c| c.is_alphanumeric());
        if ltr && ltr_open {
            let last = runs.last_mut().unwrap();
            last.push(' ');
            last.push_str(w);
        } else {
            runs.push(w.to_string());
        }
        ltr_open = ltr;
    }
    runs.reverse();
    runs.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// x of each laid-out glyph, in text order.
    fn xs(text: &str) -> Vec<(char, f32)> {
        let fonts = egui::epaint::text::Fonts::new(egui::epaint::TextOptions::default(), font_definitions());
        let mut fonts = fonts;
        let g = fonts.with_pixels_per_point(1.0).layout_no_wrap(text.into(), egui::FontId::proportional(16.0), egui::Color32::WHITE);
        g.rows[0].row.glyphs.iter().map(|gl| (gl.chr, gl.pos.x)).collect()
    }

    #[test]
    fn arabic_script_has_glyphs_and_runs_right_to_left() {
        // Kurdish "سڵاو": the first letter (س) is drawn right of the last (و).
        let g = xs("سڵاو");
        let x = |c| g.iter().find(|(ch, _)| *ch == c).unwrap().1;
        assert!(x('س') > x('و'), "{g:?}");
        let fonts = egui::epaint::text::Fonts::new(egui::epaint::TextOptions::default(), font_definitions());
        let mut fonts = fonts;
        let mut f = fonts.with_pixels_per_point(1.0);
        for c in ['ڵ', 'ڕ', 'ێ', 'ۆ', 'ە', 'ڤ', 'گ', 'چ', 'پ', 'ژ', 'ع', 'ة'] {
            assert!(f.has_glyph(&egui::FontId::proportional(16.0), c), "no glyph for {c}");
        }
    }

    #[test]
    fn direction_follows_first_letter() {
        assert!(reads_rtl("سڵاو Ali"));
        assert!(reads_rtl("12 مرحبا"));
        assert!(!reads_rtl("Ali سڵاو"));
        assert!(!reads_rtl("123"));
    }

    #[test]
    fn rtl_sentence_runs_reverse_but_latin_keeps_its_order() {
        assert_eq!(display("سڵاو Ali Hasan 12"), "Ali Hasan 12 سڵاو");
        assert_eq!(display("من خۆشم دەوێیت"), "دەوێیت خۆشم من");
        assert_eq!(display("Hello سڵاو"), "Hello سڵاو", "left-to-right text untouched");
        assert_eq!(display("سڵاو\nچۆنی"), "سڵاو\nچۆنی");
    }
}
