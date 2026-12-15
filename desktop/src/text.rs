//! Fonts and text direction: Kurdish (Sorani), Arabic and Persian show joined and right-to-left.

use eframe::egui;

const ARABIC: &[u8] = include_bytes!("../assets/fonts/NotoSansArabic-Regular.ttf");
const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const LUCIDE: &[u8] = include_bytes!("../assets/fonts/lucide.ttf");

/// A font file from the desktop itself, for the "System" choice.
fn system_font() -> Option<Vec<u8>> {
    [
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
}

/// Font choices offered in Appearance.
pub fn font_choices() -> Vec<&'static str> {
    let mut v = vec!["Inter", "Ubuntu", "Mono"];
    if system_font().is_some() {
        v.insert(1, "System");
    }
    v
}

/// The chosen UI font first (Inter by default, with Medium and SemiBold weights), Lucide for
/// icons, and Noto Sans Arabic as a fallback so Arabic-script text renders.
pub fn font_definitions(choice: &str) -> egui::FontDefinitions {
    use egui::{FontData, FontFamily};
    use std::sync::Arc;
    let mut f = egui::FontDefinitions::default();
    for (name, bytes) in [("inter", INTER), ("inter-medium", INTER_MEDIUM), ("inter-semibold", INTER_SEMIBOLD), ("lucide", LUCIDE), ("noto-arabic", ARABIC)] {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    // The fallbacks after the main face: emoji and other symbols from egui's defaults.
    let rest: Vec<String> =
        f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default().into_iter().filter(|n| n != "Ubuntu-Light" && n != "Hack").collect();
    let (regular, medium, semibold): (String, String, String) = match choice {
        "System" => match system_font() {
            Some(bytes) => {
                f.font_data.insert("system".into(), Arc::new(FontData::from_owned(bytes)));
                ("system".into(), "system".into(), "system".into())
            }
            None => ("inter".into(), "inter-medium".into(), "inter-semibold".into()),
        },
        "Ubuntu" => ("Ubuntu-Light".into(), "Ubuntu-Light".into(), "Ubuntu-Light".into()),
        "Mono" => ("Hack".into(), "Hack".into(), "Hack".into()),
        _ => ("inter".into(), "inter-medium".into(), "inter-semibold".into()),
    };
    for (fam, first) in [(FontFamily::Proportional, regular), (FontFamily::Name(MEDIUM.into()), medium), (FontFamily::Name(SEMIBOLD.into()), semibold)] {
        let mut list = vec![first, "noto-arabic".to_string()];
        list.extend(rest.iter().cloned());
        f.families.insert(fam, list);
    }
    f.families.entry(FontFamily::Monospace).or_default().push("noto-arabic".into());
    f.families.insert(FontFamily::Name(ICONS.into()), vec!["lucide".into()]);
    f
}

/// Font family names for the extra weights and the icon font.
pub const MEDIUM: &str = "medium";
pub const SEMIBOLD: &str = "semibold";
pub const ICONS: &str = "icons";

pub fn medium(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(MEDIUM.into()))
}
pub fn semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(SEMIBOLD.into()))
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
    // Split into runs: right-to-left letters, left-to-right text (Latin words and numbers,
    // with the spaces and punctuation between them), and single neutral characters
    // (spaces, punctuation, emoji). Laying the runs out in reverse puts every one where a
    // right-to-left reader expects it; egui itself draws each Arabic-script run's letters
    // right to left, and left-to-right runs keep their own order.
    let chars: Vec<char> = line.chars().collect();
    let strong_ltr = |c: char| is_ltr(c) || c.is_ascii_digit();
    let mut runs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let start = i;
        if is_rtl(c) {
            while i < chars.len() && (is_rtl(chars[i]) || is_mark(chars[i])) {
                i += 1;
            }
        } else if strong_ltr(c) {
            // Extend to the last strong left-to-right character before the next right-to-left one.
            let mut end = i + 1;
            let mut j = i + 1;
            while j < chars.len() && !is_rtl(chars[j]) {
                if strong_ltr(chars[j]) || (is_mark(chars[j]) && end == j) {
                    end = j + 1;
                }
                j += 1;
            }
            i = end;
        } else {
            i += 1;
            // Keep marks and emoji joiners with the character they belong to.
            while i < chars.len() && (is_mark(chars[i]) || matches!(chars[i] as u32, 0x200D | 0xFE0E | 0xFE0F | 0x1F3FB..=0x1F3FF)) {
                i += 1;
                if chars[i - 1] == '\u{200D}' && i < chars.len() {
                    i += 1;
                }
            }
        }
        let run: String = chars[start..i].iter().collect();
        runs.push(if is_rtl(c) || strong_ltr(c) { run } else { run.chars().map(mirror).collect() });
    }
    runs.reverse();
    runs.concat()
}

/// Combining marks (accents, Arabic vowel signs).
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0300..=0x036F | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06ED | 0x1AB0..=0x1AFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// Brackets swap sides in right-to-left text.
fn mirror(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// x of each laid-out glyph, in text order.
    fn xs(text: &str) -> Vec<(char, f32)> {
        let fonts = egui::epaint::text::Fonts::new(egui::epaint::TextOptions::default(), font_definitions("Inter"));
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
        let fonts = egui::epaint::text::Fonts::new(egui::epaint::TextOptions::default(), font_definitions("Inter"));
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
        assert_eq!(display("سڵاو (Ali)"), "(Ali) سڵاو");
        assert_eq!(display("من خۆشم دەوێیت"), "دەوێیت خۆشم من");
        assert_eq!(display("Hello سڵاو"), "Hello سڵاو", "left-to-right text untouched");
        assert_eq!(display("سڵاو\nچۆنی"), "سڵاو\nچۆنی");
    }

    fn x_of(g: &[(char, f32)], c: char) -> f32 {
        g.iter().find(|(ch, _)| *ch == c).unwrap_or_else(|| panic!("{c} not laid out: {g:?}")).1
    }

    #[test]
    fn rtl_punctuation_ends_on_the_left() {
        // "Game added!" in Kurdish: the "!" ends the sentence, so it sits left of every letter.
        let g = xs(&display("یاریەکی نوێ زیادکرا!"));
        let bang = x_of(&g, '!');
        assert!(g.iter().filter(|(c, _)| is_rtl(*c)).all(|(_, x)| *x > bang), "{g:?}");
    }

    #[test]
    fn rtl_leading_symbol_starts_on_the_right() {
        // A leading "(1)" / emoji / bullet comes first, so it sits right of every letter.
        let g = xs(&display("* سڵاو، چۆنی؟"));
        let star = x_of(&g, '*');
        assert!(g.iter().filter(|(c, _)| is_rtl(*c)).all(|(_, x)| *x < star), "{g:?}");
        let q = x_of(&g, '؟');
        assert!(g.iter().filter(|(c, _)| is_rtl(*c) && *c != '؟').all(|(_, x)| *x > q), "{g:?}");
    }

    #[test]
    fn rtl_with_latin_and_punctuation() {
        // "New Razer Gold game added!": Latin stays in order, inside the right-to-left sentence.
        let g = xs(&display("یاریەکی نوێی Razer Gold زیادکرا!"));
        assert!(x_of(&g, 'R') < x_of(&g, 'G'));
        assert!(x_of(&g, '!') < x_of(&g, 'R'));
        assert!(x_of(&g, 'ن') > x_of(&g, 'G'));
    }
}
