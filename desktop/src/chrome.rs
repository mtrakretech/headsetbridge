//! The window frame we draw ourselves on Linux (GNOME gives apps like this no frame).

use crate::icons::{self, Icon};
use crate::theme::{self, border, sidebar, surface_hi, text};
use eframe::egui::{self, Color32, Stroke};

/// A GNOME-style title bar: centred title, round minimize / maximize / close buttons.
#[cfg(not(windows))]
pub fn title_bar(ui: &mut egui::Ui, pc_name: &str) {
    use egui::{Align2, Sense, Vec2, ViewportCommand as V};
    egui::Panel::top("title").exact_size(46.0).show_separator_line(false).frame(egui::Frame::new().fill(sidebar())).show(ui, |ui| {
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        let bar = ui.interact(rect, egui::Id::unique("hb_title_drag"), Sense::click_and_drag());
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if bar.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(V::StartDrag);
        }
        if bar.double_clicked() {
            ctx.send_viewport_cmd(V::Maximized(!maximized));
        }
        if bar.secondary_clicked() {
            // Nothing: GNOME's window menu isn't reachable from here.
        }
        let title = if pc_name.is_empty() { "HeadsetBridge".to_string() } else { format!("HeadsetBridge · {pc_name}") };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, title, crate::text::semibold(13.5), text());
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, border()));
        // Round buttons on the right: close, maximize, minimize.
        let d = 28.0;
        for (i, kind) in [0u8, 1, 2].into_iter().enumerate() {
            let c = egui::pos2(rect.right() - 22.0 - i as f32 * (d + 8.0), rect.center().y);
            let r = egui::Rect::from_center_size(c, Vec2::splat(d));
            let resp = ui.interact(r, egui::Id::unique(("hb_title_btn", kind)), Sense::click());
            let fill = match (kind, resp.hovered()) {
                (0, true) => theme::DANGER,
                (_, true) => theme::mix(surface_hi(), text(), 0.12),
                _ => surface_hi(),
            };
            ui.painter().circle_filled(c, d / 2.0, fill);
            let (glyph, sz) = match kind {
                0 => (Icon::Close, 14.0),
                1 => (Icon::Maximize, 11.0),
                _ => (Icon::Minimize, 14.0),
            };
            let name = ["Close", "Maximize", "Minimize"][kind as usize];
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            let col = if kind == 0 && resp.hovered() { Color32::WHITE } else { text() };
            icons::paint(ui.painter(), egui::Rect::from_center_size(c, Vec2::splat(sz)), glyph, col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                ctx.send_viewport_cmd(match kind {
                    0 => V::Close,
                    1 => V::Maximized(!maximized),
                    _ => V::Minimized(true),
                });
            }
        }
    });
}

/// Without a system frame, the window edges resize it.
#[cfg(not(windows))]
pub fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let screen = ctx.content_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let m = 6.0;
    let (l, r, t, b) = (pos.x < screen.left() + m, pos.x > screen.right() - m, pos.y < screen.top() + m, pos.y > screen.bottom() - m);
    let dir = match (l, r, t, b) {
        (true, _, true, _) => Some((D::NorthWest, C::ResizeNorthWest)),
        (_, true, true, _) => Some((D::NorthEast, C::ResizeNorthEast)),
        (true, _, _, true) => Some((D::SouthWest, C::ResizeSouthWest)),
        (_, true, _, true) => Some((D::SouthEast, C::ResizeSouthEast)),
        (true, ..) => Some((D::West, C::ResizeWest)),
        (_, true, ..) => Some((D::East, C::ResizeEast)),
        (_, _, true, _) => Some((D::North, C::ResizeNorth)),
        (.., true) => Some((D::South, C::ResizeSouth)),
        _ => None,
    };
    if let Some((d, c)) = dir {
        ctx.set_cursor_icon(c);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

/// A thin outline around the whole window, so it does not melt into a dark desktop.
pub fn window_border(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)) {
        return;
    }
    let rect = ctx.content_rect();
    ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("hb_window_border"))).rect_stroke(
        rect.shrink(0.5),
        0.0,
        Stroke::new(1.0, theme::mix(border(), text(), 0.15)),
        egui::StrokeKind::Inside,
    );
}
