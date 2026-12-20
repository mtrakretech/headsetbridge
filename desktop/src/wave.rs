//! Live sound animations for phone cards: several looks, all driven by one level (0..=1).

use crate::theme;
use eframe::egui::{self, CornerRadius, Pos2, Rect, Sense, Shape, Stroke, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum WaveStyle {
    /// Centred rounded bars.
    #[default]
    Bars,
    /// Bars growing from the bottom, like a hi-fi equaliser, with falling peak caps.
    Equalizer,
    /// A smooth flowing ribbon.
    Ribbon,
    /// A row of dots that swell.
    Dots,
    /// Round pulses with a bright centre.
    Orb,
    /// Mirrored spectrum bars with a soft glow, like a studio meter.
    Spectrum,
    /// Bars radiating from a ring in the middle.
    Radial,
    /// Layered filled waves, like hills.
    Mountains,
    /// A glowing neon line.
    Neon,
    /// Floating particles that rise with the sound.
    Particles,
}

pub const ALL: [(WaveStyle, &str); 10] = [
    (WaveStyle::Bars, "Bars"),
    (WaveStyle::Equalizer, "Equalizer"),
    (WaveStyle::Spectrum, "Spectrum"),
    (WaveStyle::Radial, "Radial"),
    (WaveStyle::Mountains, "Mountains"),
    (WaveStyle::Neon, "Neon"),
    (WaveStyle::Ribbon, "Ribbon"),
    (WaveStyle::Particles, "Particles"),
    (WaveStyle::Dots, "Dots"),
    (WaveStyle::Orb, "Orb"),
];

/// Height of a wave in points.
pub const HEIGHT: f32 = 120.0;

/// Draws the animation for `level` (0..=1) across the available width.
pub fn show(ui: &mut egui::Ui, style: WaveStyle, level: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), HEIGHT), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    paint(ui.painter(), rect, style, level, t);
}

pub fn paint(p: &egui::Painter, rect: Rect, style: WaveStyle, level: f32, t: f32) {
    p.rect_filled(rect, CornerRadius::same(14), theme::well());
    let inner = rect.shrink2(Vec2::new(16.0, 12.0));
    let lvl = level.clamp(0.0, 1.0).powf(0.6);
    let (a, b) = (theme::accent(), theme::accent2());
    let idle = theme::border();
    match style {
        WaveStyle::Bars => {
            let n = ((inner.width() / 9.0) as usize).clamp(16, 64);
            let gap = 3.0;
            let w = (inner.width() - gap * (n as f32 - 1.0)) / n as f32;
            for k in 0..n {
                let x = inner.left() + k as f32 * (w + gap);
                let wave = 0.55 + 0.45 * ((k as f32 * 0.55 + t * 6.0).sin() * (k as f32 * 0.21 - t * 3.7).cos()).abs();
                let h = (4.0 + (inner.height() - 4.0) * lvl * wave).max(4.0);
                let bar = Rect::from_center_size(Pos2::new(x + w / 2.0, inner.center().y), Vec2::new(w, h));
                let col = theme::mix(a, b, k as f32 / n as f32);
                p.rect_filled(bar, CornerRadius::same((w / 2.0) as u8), if lvl > 0.01 { col } else { idle });
            }
        }
        WaveStyle::Equalizer => {
            let n = ((inner.width() / 14.0) as usize).clamp(12, 40);
            let gap = 4.0;
            let w = (inner.width() - gap * (n as f32 - 1.0)) / n as f32;
            for k in 0..n {
                let x = inner.left() + k as f32 * (w + gap);
                // Low frequencies on the left move more than the highs.
                let tilt = 1.0 - 0.55 * (k as f32 / n as f32);
                let wave = 0.4 + 0.6 * ((k as f32 * 0.9 + t * 5.0).sin() * 0.5 + 0.5) * ((k as f32 * 0.37 - t * 2.3).cos() * 0.5 + 0.5).sqrt();
                let h = (3.0 + (inner.height() - 3.0) * lvl * wave * tilt).clamp(3.0, inner.height());
                let col = theme::mix(a, b, k as f32 / n as f32);
                let bar = Rect::from_min_max(Pos2::new(x, inner.bottom() - h), Pos2::new(x + w, inner.bottom()));
                p.rect_filled(bar, CornerRadius::same(2), if lvl > 0.01 { col } else { idle });
                if lvl > 0.01 {
                    let cap = Rect::from_min_size(Pos2::new(x, (inner.bottom() - h - 4.0).max(inner.top())), Vec2::new(w, 2.0));
                    p.rect_filled(cap, CornerRadius::same(1), col.gamma_multiply(0.8));
                }
            }
        }
        WaveStyle::Ribbon => {
            let steps = (inner.width() / 3.0) as usize;
            let cy = inner.center().y;
            let amp = inner.height() * 0.5 * lvl.max(0.04);
            for (i, (alpha, speed, phase)) in [(0.35f32, 1.3f32, 0.0f32), (0.6, 1.0, 1.7), (1.0, 0.8, 3.1)].into_iter().enumerate() {
                let pts: Vec<Pos2> = (0..=steps)
                    .map(|s| {
                        let u = s as f32 / steps as f32;
                        // Taper to the ends so the ribbon looks anchored.
                        let env = (u * std::f32::consts::PI).sin();
                        let y = ((u * 9.0 + t * 3.0 * speed + phase).sin() * 0.6 + (u * 4.0 - t * 2.0 * speed).sin() * 0.4) * amp * env;
                        Pos2::new(inner.left() + u * inner.width(), cy + y)
                    })
                    .collect();
                let col = theme::mix(a, b, i as f32 / 2.0).gamma_multiply(alpha);
                p.add(Shape::line(pts, Stroke::new(if i == 2 { 3.0 } else { 2.0 }, if lvl > 0.01 { col } else { idle })));
            }
        }
        WaveStyle::Dots => {
            let n = ((inner.width() / 16.0) as usize).clamp(10, 48);
            let step = inner.width() / n as f32;
            for k in 0..n {
                let wave = 0.5 + 0.5 * (k as f32 * 0.45 - t * 4.5).sin();
                let r = 2.0 + (inner.height() * 0.5 - 2.0) * lvl * wave;
                let c = Pos2::new(inner.left() + step * (k as f32 + 0.5), inner.center().y);
                let col = theme::mix(a, b, k as f32 / n as f32);
                p.circle_filled(c, r.max(2.0), if lvl > 0.01 { col } else { idle });
            }
        }
        WaveStyle::Spectrum => {
            let n = ((inner.width() / 10.0) as usize).clamp(16, 72);
            let gap = 3.0;
            let w = (inner.width() - gap * (n as f32 - 1.0)) / n as f32;
            let cy = inner.center().y;
            for k in 0..n {
                let u = k as f32 / n as f32;
                // Peak in the middle, like a voice or a song's body.
                let shape = 0.35 + 0.65 * (u * std::f32::consts::PI).sin();
                let jitter = 0.5 + 0.5 * ((k as f32 * 1.3 + t * 7.0).sin() * (k as f32 * 0.4 - t * 2.9).cos()).abs();
                let h = (3.0 + (inner.height() * 0.5 - 3.0) * lvl * shape * jitter).max(2.0);
                let x = inner.left() + k as f32 * (w + gap) + w / 2.0;
                let col = theme::mix(a, b, u);
                if lvl > 0.01 {
                    // Glow behind the bar.
                    p.rect_filled(Rect::from_center_size(Pos2::new(x, cy), Vec2::new(w + 4.0, h * 2.0 + 6.0)), CornerRadius::same(4), col.gamma_multiply(0.12));
                }
                p.rect_filled(
                    Rect::from_center_size(Pos2::new(x, cy), Vec2::new(w, h * 2.0)),
                    CornerRadius::same((w / 2.0).min(6.0) as u8),
                    if lvl > 0.01 { col } else { idle },
                );
            }
        }
        WaveStyle::Radial => {
            let c = inner.center();
            let r0 = inner.height() * 0.22;
            let max = inner.height() * 0.5 - r0;
            let n = 64;
            for k in 0..n {
                let ang = k as f32 / n as f32 * std::f32::consts::TAU + t * 0.3;
                let wave = 0.45 + 0.55 * ((k as f32 * 0.7 + t * 6.0).sin() * 0.5 + 0.5);
                let len = 2.0 + max * lvl * wave;
                let dir = Vec2::angled(ang);
                let col = theme::mix(a, b, (k as f32 / n as f32 * 2.0 - 1.0).abs());
                p.line_segment([c + dir * r0, c + dir * (r0 + len)], Stroke::new(2.5, if lvl > 0.01 { col } else { idle }));
            }
            p.circle_stroke(c, r0 - 3.0, Stroke::new(2.0, theme::mix(a, b, 0.5).gamma_multiply(0.6 + 0.4 * lvl)));
            // Streams on both sides so a wide card isn't empty.
            let steps = 60;
            for side in [-1.0f32, 1.0] {
                let start = c.x + side * (inner.height() * 0.55);
                let end = if side < 0.0 { inner.left() } else { inner.right() };
                let pts: Vec<Pos2> = (0..=steps)
                    .map(|i| {
                        let u = i as f32 / steps as f32;
                        let x = start + (end - start) * u;
                        let y = c.y + (u * 14.0 - t * 4.0).sin() * inner.height() * 0.3 * lvl.max(0.03) * (1.0 - u);
                        Pos2::new(x, y)
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(2.0, if lvl > 0.01 { a.gamma_multiply(0.7) } else { idle })));
            }
        }
        WaveStyle::Mountains => {
            let steps = ((inner.width() / 4.0) as usize).max(20);
            for (layer, (alpha, speed, freq)) in [(0.25f32, 0.6f32, 3.0f32), (0.45, 0.9, 5.0), (0.85, 1.3, 7.5)].into_iter().enumerate() {
                let mut pts = vec![Pos2::new(inner.left(), inner.bottom())];
                for i in 0..=steps {
                    let u = i as f32 / steps as f32;
                    let v = ((u * freq + t * speed + layer as f32).sin() * 0.5 + 0.5) * 0.7 + ((u * freq * 2.3 - t * speed * 1.7).sin() * 0.5 + 0.5) * 0.3;
                    let h = inner.height() * (0.06 + 0.9 * lvl * v * (0.5 + 0.5 * (u * std::f32::consts::PI).sin()));
                    pts.push(Pos2::new(inner.left() + u * inner.width(), inner.bottom() - h));
                }
                pts.push(Pos2::new(inner.right(), inner.bottom()));
                let col = theme::mix(a, b, layer as f32 / 2.0).gamma_multiply(alpha);
                // Filled with a triangle fan from the baseline (convex pieces).
                for w in pts[1..pts.len() - 1].windows(2) {
                    let (p0, p1) = (w[0], w[1]);
                    let mesh = Shape::convex_polygon(
                        vec![p0, p1, Pos2::new(p1.x, inner.bottom()), Pos2::new(p0.x, inner.bottom())],
                        if lvl > 0.01 { col } else { idle.gamma_multiply(0.3) },
                        Stroke::NONE,
                    );
                    p.add(mesh);
                }
            }
        }
        WaveStyle::Neon => {
            let steps = (inner.width() / 2.5) as usize;
            let cy = inner.center().y;
            let amp = inner.height() * 0.45 * lvl.max(0.03);
            let pts: Vec<Pos2> = (0..=steps)
                .map(|s| {
                    let u = s as f32 / steps as f32;
                    let env = (u * std::f32::consts::PI).sin().powf(0.7);
                    let y = ((u * 22.0 + t * 7.0).sin() * 0.55 + (u * 9.0 - t * 4.0).sin() * 0.3 + (u * 47.0 + t * 11.0).sin() * 0.15) * amp * env;
                    Pos2::new(inner.left() + u * inner.width(), cy + y)
                })
                .collect();
            let col = if lvl > 0.01 { theme::mix(a, b, 0.5 + 0.5 * (t * 0.7).sin()) } else { idle };
            for (w, al) in [(12.0, 0.06), (7.0, 0.12), (4.0, 0.3)] {
                p.add(Shape::line(pts.clone(), Stroke::new(w, col.gamma_multiply(al))));
            }
            p.add(Shape::line(pts, Stroke::new(2.0, col)));
        }
        WaveStyle::Particles => {
            let n = ((inner.width() / 7.0) as usize).clamp(30, 160);
            for k in 0..n {
                // A fixed pseudo-random lane and speed per particle.
                let seed = (k as f32 * 12.9898).sin() * 43758.547;
                let r1 = seed - seed.floor();
                let r2 = ((k as f32 * 78.233).sin() * 12345.678).fract().abs();
                let speed = 0.15 + 0.5 * r2 * (0.4 + lvl);
                let life = (t * speed + r1) % 1.0;
                let x = inner.left() + r1 * inner.width() + (life * 6.0 + k as f32).sin() * 6.0;
                let y = inner.bottom() - life * inner.height() * (0.3 + 0.7 * lvl);
                let size = (1.0 + 3.5 * r2) * (1.0 - life * 0.6) * (0.5 + lvl);
                let col = theme::mix(a, b, r1).gamma_multiply((1.0 - life) * if lvl > 0.01 { 0.95 } else { 0.25 });
                p.circle_filled(Pos2::new(x, y), size.max(0.8), col);
            }
        }
        WaveStyle::Orb => {
            let c = inner.center();
            let max_r = inner.height() * 0.5;
            for k in 0..3 {
                let phase = (t * (0.4 + lvl * 0.9) + k as f32 / 3.0) % 1.0;
                let r = max_r * (0.35 + 0.65 * phase) * (0.6 + 0.4 * lvl);
                p.circle_stroke(c, r, Stroke::new(2.0, a.gamma_multiply((1.0 - phase) * 0.8 * lvl.max(0.15))));
            }
            let core = max_r * (0.28 + 0.2 * lvl * (0.7 + 0.3 * (t * 9.0).sin().abs()));
            p.circle_filled(c, core, theme::mix(a, b, 0.5));
            // Side streaks so a wide card does not look empty.
            for side in [-1.0f32, 1.0] {
                for k in 1..=6 {
                    let x = c.x + side * (max_r + k as f32 * (inner.width() * 0.5 - max_r) / 7.0);
                    let h = (3.0 + inner.height() * 0.45 * lvl * (0.5 + 0.5 * (k as f32 * 0.8 - t * 5.0).sin())) * (1.0 - k as f32 / 8.0);
                    let bar = Rect::from_center_size(Pos2::new(x, c.y), Vec2::new(3.0, h.max(3.0)));
                    p.rect_filled(bar, CornerRadius::same(1), theme::mix(a, b, k as f32 / 6.0).gamma_multiply(if lvl > 0.01 { 0.9 } else { 0.25 }));
                }
            }
        }
    }
}
