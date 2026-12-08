//! Small vector icons painted with egui shapes (the bundled fonts have no emoji).

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};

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
}

pub fn paint(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let w = (s * 0.09).max(1.4);
    let st = Stroke::new(w, color);
    let at = |x: f32, y: f32| -> Pos2 { pos2(c.x + x * s, c.y + y * s) };
    match icon {
        Icon::Home => {
            p.add(Shape::line(vec![at(-0.38, 0.0), at(0.0, -0.36), at(0.38, 0.0)], st));
            p.add(Shape::line(vec![at(-0.27, -0.08), at(-0.27, 0.36), at(0.27, 0.36), at(0.27, -0.08)], st));
            p.line_segment([at(-0.06, 0.36), at(-0.06, 0.12)], st);
            p.line_segment([at(0.06, 0.12), at(0.06, 0.36)], st);
            p.line_segment([at(-0.06, 0.12), at(0.06, 0.12)], st);
        }
        Icon::Phone => {
            let r = Rect::from_center_size(c, vec2(s * 0.5, s * 0.8));
            p.rect_stroke(r, CornerRadius::same((s * 0.1) as u8), st, egui::StrokeKind::Middle);
            p.circle_filled(at(0.0, 0.28), w * 0.9, color);
        }
        Icon::Gear => {
            p.circle_stroke(c, s * 0.2, st);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = Vec2::angled(a);
                p.line_segment([c + d * s * 0.27, c + d * s * 0.4], Stroke::new(w * 1.5, color));
            }
            p.circle_stroke(c, s * 0.29, st);
        }
        Icon::Speaker | Icon::Muted => {
            let body = vec![at(-0.38, -0.12), at(-0.2, -0.12), at(0.02, -0.32), at(0.02, 0.32), at(-0.2, 0.12), at(-0.38, 0.12)];
            p.add(Shape::convex_polygon(body, color, Stroke::NONE));
            if matches!(icon, Icon::Speaker) {
                for (r, a) in [(0.18, 0.75f32), (0.32, 0.8)] {
                    let pts: Vec<Pos2> = (0..=12).map(|i| {
                        let t = -a + 2.0 * a * i as f32 / 12.0;
                        at(0.04 + r * t.cos(), r * t.sin())
                    }).collect();
                    p.add(Shape::line(pts, st));
                }
            } else {
                p.line_segment([at(0.14, -0.14), at(0.40, 0.14)], st);
                p.line_segment([at(0.14, 0.14), at(0.40, -0.14)], st);
            }
        }
        Icon::Headphones => {
            let pts: Vec<Pos2> = (0..=20).map(|i| {
                let t = std::f32::consts::PI * (1.0 + i as f32 / 20.0);
                at(0.32 * t.cos(), 0.06 + 0.32 * t.sin())
            }).collect();
            p.add(Shape::line(pts, Stroke::new(w * 1.2, color)));
            for x in [-0.32, 0.32] {
                let r = Rect::from_center_size(at(x, 0.2), vec2(s * 0.16, s * 0.3));
                p.rect_filled(r, CornerRadius::same((s * 0.06) as u8), color);
            }
        }
        _ => paint_more(p, rect, icon, color),
    }
}

/// Media and alert glyphs (second half of `paint`).
fn paint_more(p: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let w = (s * 0.09).max(1.4);
    let st = Stroke::new(w, color);
    let at = |x: f32, y: f32| -> Pos2 { pos2(c.x + x * s, c.y + y * s) };
    let tri = |pts: Vec<Pos2>| Shape::convex_polygon(pts, color, Stroke::NONE);
    match icon {
        Icon::Palette => {
            p.circle_stroke(at(0.0, 0.0), s * 0.34, st);
            for (x, y) in [(-0.14, -0.12), (0.06, -0.18), (0.18, 0.0)] {
                p.circle_filled(at(x, y), s * 0.055, color);
            }
            p.circle_filled(at(-0.06, 0.16), s * 0.08, color);
        }
        Icon::Bell => {
            let pts: Vec<Pos2> = (0..=16).map(|i| {
                let t = std::f32::consts::PI * (1.0 + i as f32 / 16.0);
                at(0.24 * t.cos(), -0.04 + 0.26 * t.sin())
            }).collect();
            p.add(Shape::line(pts, st));
            p.line_segment([at(-0.24, -0.04), at(-0.26, 0.2)], st);
            p.line_segment([at(0.24, -0.04), at(0.26, 0.2)], st);
            p.line_segment([at(-0.36, 0.22), at(0.36, 0.22)], st);
            p.circle_filled(at(0.0, 0.34), w * 1.1, color);
        }
        Icon::Play => {
            p.add(tri(vec![at(-0.22, -0.32), at(0.34, 0.0), at(-0.22, 0.32)]));
        }
        Icon::Pause => {
            for x in [-0.16, 0.16] {
                p.rect_filled(Rect::from_center_size(at(x, 0.0), vec2(s * 0.14, s * 0.6)), CornerRadius::same(2), color);
            }
        }
        Icon::Next | Icon::Prev => {
            let k = if matches!(icon, Icon::Next) { 1.0 } else { -1.0 };
            p.add(tri(vec![at(-0.28 * k, -0.28), at(0.16 * k, 0.0), at(-0.28 * k, 0.28)]));
            p.rect_filled(Rect::from_center_size(at(0.24 * k, 0.0), vec2(s * 0.1, s * 0.56)), CornerRadius::same(1), color);
        }
        Icon::Monitor => {
            let r = Rect::from_center_size(at(0.0, -0.08), vec2(s * 0.76, s * 0.5));
            p.rect_stroke(r, CornerRadius::same((s * 0.06) as u8), st, egui::StrokeKind::Middle);
            p.line_segment([at(0.0, 0.17), at(0.0, 0.32)], st);
            p.line_segment([at(-0.18, 0.34), at(0.18, 0.34)], st);
        }
        Icon::Call => {
            // Handset: two rounded ends joined by an arc.
            let pts: Vec<Pos2> = (0..=14).map(|i| {
                let t = std::f32::consts::PI * (0.15 + 0.7 * i as f32 / 14.0);
                at(-0.34 * t.cos(), 0.1 - 0.34 * t.sin())
            }).collect();
            p.add(Shape::line(pts, Stroke::new(w * 1.6, color)));
            for x in [-0.3, 0.3] {
                p.circle_filled(at(x, 0.12), s * 0.1, color);
            }
        }
        _ => {}
    }
}

/// Allocates a square and paints an icon in it.
pub fn icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    paint(ui.painter(), rect, icon, color);
    resp
}
