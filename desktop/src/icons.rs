//! Lucide icons (ISC), rasterised from their SVGs at the screen's exact pixel size so
//! they stay smooth at any scale.

use std::cell::RefCell;
use std::collections::HashMap;

use eframe::egui::{self, Color32, Rect, TextureHandle, TextureOptions, Vec2, pos2};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Home,
    Phone,
    Gear,
    Speaker,
    Muted,
    Bell,
    Play,
    Pause,
    Next,
    Prev,
    Monitor,
    Call,
    Palette,
    Info,
    Clipboard,
    // Window buttons: the Linux window draws its own title bar.
    #[cfg_attr(windows, allow(dead_code))]
    Close,
    #[cfg_attr(windows, allow(dead_code))]
    Minimize,
    #[cfg_attr(windows, allow(dead_code))]
    Maximize,
}

impl Icon {
    fn svg(self) -> &'static str {
        macro_rules! svg {
            ($n:literal) => {
                include_str!(concat!("../assets/icons/", $n, ".svg"))
            };
        }
        match self {
            Icon::Home => svg!("house"),
            Icon::Phone => svg!("smartphone"),
            Icon::Gear => svg!("settings"),
            Icon::Speaker => svg!("volume-2"),
            Icon::Muted => svg!("volume-x"),
            Icon::Bell => svg!("bell"),
            Icon::Play => svg!("play"),
            Icon::Pause => svg!("pause"),
            Icon::Next => svg!("skip-forward"),
            Icon::Prev => svg!("skip-back"),
            Icon::Monitor => svg!("monitor"),
            Icon::Call => svg!("phone"),
            Icon::Palette => svg!("palette"),
            Icon::Info => svg!("info"),
            Icon::Clipboard => svg!("clipboard"),
            Icon::Close => svg!("x"),
            Icon::Minimize => svg!("minus"),
            Icon::Maximize => svg!("square"),
        }
    }
}

/// White, anti-aliased icon pixels, `px` square, premultiplied RGBA.
fn rasterise(icon: Icon, px: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    // Thin the 2-unit stroke a little at small sizes, as Lucide's own small icons look.
    let width = if px <= 18 { "1.75" } else { "2" };
    let src = icon.svg().replace("currentColor", "#ffffff").replace("stroke-width=\"2\"", &format!("stroke-width=\"{width}\""));
    let tree = usvg::Tree::from_str(&src, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pix = tiny_skia::Pixmap::new(px, px)?;
    let k = px as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut pix.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pix.data()))
}

thread_local! {
    static CACHE: RefCell<HashMap<(Icon, u32), Option<TextureHandle>>> = RefCell::new(HashMap::new());
}

/// Forgets every cached texture. Call when a new window (a new egui context) opens:
/// textures from a closed window are gone, and drawing them shows nothing.
pub fn reset() {
    CACHE.with(|c| c.borrow_mut().clear());
}

/// Paints `icon` centred in `rect`, sized to fit it.
pub fn paint(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let ppp = p.pixels_per_point();
    let px = (rect.width().min(rect.height()) * ppp).round().max(4.0) as u32;
    let tex = CACHE.with(|c| {
        c.borrow_mut()
            .entry((icon, px))
            .or_insert_with(|| rasterise(icon, px).map(|img| p.ctx().load_texture(format!("icon-{px}"), img, TextureOptions::LINEAR)))
            .clone()
    });
    let Some(tex) = tex else { return };
    // Whole device pixels, so each icon pixel lands on one screen pixel.
    let side = px as f32 / ppp;
    let min = rect.center() - Vec2::splat(side / 2.0);
    let min = pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
    p.image(tex.id(), Rect::from_min_size(min, Vec2::splat(side)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), color);
}

/// Allocates a square and paints an icon in it.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, color);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_rasterises_with_soft_edges() {
        for icon in [
            Icon::Home,
            Icon::Phone,
            Icon::Gear,
            Icon::Speaker,
            Icon::Muted,
            Icon::Bell,
            Icon::Play,
            Icon::Pause,
            Icon::Next,
            Icon::Prev,
            Icon::Monitor,
            Icon::Call,
            Icon::Palette,
            Icon::Close,
            Icon::Minimize,
            Icon::Maximize,
        ] {
            let img = rasterise(icon, 20).expect("renders");
            let alphas: Vec<u8> = img.pixels().iter().map(|c| c.a()).collect();
            assert!(alphas.iter().any(|&a| a > 180), "{} has no solid pixels, max {:?}", icon.svg().lines().nth(2).unwrap_or(""), alphas.iter().max());
            assert!(alphas.iter().any(|&a| a > 0 && a < 200), "has anti-aliased edge pixels");
        }
    }
}
