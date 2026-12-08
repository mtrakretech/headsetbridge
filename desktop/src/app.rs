//! The HeadsetBridge window: sidebar (Home / Phones / Settings), live phone cards with
//! level meters and controls, pairing dialog.

use crate::icons::{self, Icon};
use crate::receiver::{Hub, HubCmd, PhoneView};
use crate::settings::Settings;
use crate::theme::{self, ACCENT, ACCENT2, BORDER, CARD_HI, DANGER, MUTED, OK, SIDEBAR, TEXT, WARN};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2};
use hb_core::audio::LatencyMode;
use hb_core::identity::Fingerprint;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Phones,
    Settings,
}

pub struct App {
    hub: Hub,
    page: Page,
    lan_ips: Vec<(String, String)>,
    autostart: bool,
    tray_ok: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
    forget_armed: Option<Fingerprint>,
    meters: HashMap<Fingerprint, f32>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, hub: Hub, tray_ok: Arc<AtomicBool>, quitting: Arc<AtomicBool>) -> Self {
        theme::apply(&cc.egui_ctx);
        let autostart = crate::autostart::autostart_dir().is_some_and(|d| crate::autostart::is_enabled(&d));
        Self { hub, page: Page::Home, lan_ips: lan_ips(), autostart, tray_ok, quitting, forget_armed: None, meters: HashMap::new() }
    }

    fn send(&self, c: HubCmd) {
        let _ = self.hub.cmds.send(c);
    }
}

fn lan_ips() -> Vec<(String, String)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && i.ip().is_ipv4() && !i.name.starts_with("docker") && !i.name.starts_with("br-") && !i.name.starts_with("veth"))
        .map(|i| (i.ip().to_string(), i.name))
        .collect()
}

fn mode_label(m: LatencyMode) -> (&'static str, &'static str) {
    match m {
        LatencyMode::Low => ("Low latency", "Fastest; best on a strong Wi-Fi or USB"),
        LatencyMode::Balanced => ("Balanced", "Smooth on most home Wi-Fi"),
        LatencyMode::Stable => ("Stable", "Extra buffer for weak or busy networks"),
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let settings = self.hub.state.lock().unwrap().settings.clone();
        if ctx.input(|i| i.viewport().close_requested())
            && settings.close_to_tray
            && self.tray_ok.load(Ordering::Relaxed)
            && !self.quitting.load(Ordering::Relaxed)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        let snap = {
            let s = self.hub.state.lock().unwrap();
            let mut phones: Vec<_> = s.phones.iter().map(|(fp, v)| (*fp, v.clone())).collect();
            phones.sort_by(|a, b| b.1.streaming.cmp(&a.1.streaming).then(a.1.name.cmp(&b.1.name)));
            Snapshot {
                port: s.port,
                error: s.error.clone(),
                pairing: s.pairing.first().cloned(),
                phones,
                trusted: s.trusted.clone(),
                discoverable: s.discoverable,
                media_control: s.media_control,
                pc_playing: s.pc_playing,
                pc_name: s.pc_name.clone(),
            }
        };

        egui::Panel::left("nav")
            .exact_size(220.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(18)))
            .show(ui, |ui| self.sidebar(ui, &snap));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(32, 26))).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.page {
                Page::Home => self.home(ui, &snap, &settings),
                Page::Phones => self.phones_page(ui, &snap),
                Page::Settings => self.settings_page(ui, &snap, settings.clone()),
            });
        });

        if let Some(p) = &snap.pairing {
            egui::Modal::new(egui::Id::unique("pairing")).backdrop_color(Color32::from_black_alpha(170)).show(&ctx, |ui| {
                ui.set_width(380.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    icons::icon(ui, Icon::Phone, 44.0, ACCENT2);
                    ui.label(RichText::new("Pair new phone?").size(22.0).strong());
                    ui.label(RichText::new(format!("{} wants to play its audio on this PC.", p.name)).color(MUTED));
                    ui.add_space(10.0);
                    egui::Frame::new().fill(CARD_HI).corner_radius(14).inner_margin(Margin::symmetric(22, 12)).show(ui, |ui| {
                        let spaced: String = p.code.chars().enumerate().flat_map(|(i, c)| if i == 3 { vec![' ', c] } else { vec![c] }).collect();
                        ui.label(RichText::new(spaced).size(38.0).monospace().strong().color(TEXT));
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Approve only if your phone shows the same code.").small().color(MUTED));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 10.0) / 2.0;
                        if ui.add_sized([w, 40.0], egui::Button::new("Not now")).clicked() {
                            self.send(HubCmd::Reject(p.fp));
                        }
                        if ui.add_sized([w, 40.0], egui::Button::new(RichText::new("Approve").strong().color(Color32::WHITE)).fill(ACCENT)).clicked() {
                            self.send(HubCmd::Approve(p.fp, p.name.clone()));
                        }
                    });
                });
            });
        }

        // Keep meters and pulses moving while something is live.
        let live = snap.phones.iter().any(|(_, p)| p.streaming) || snap.phones.is_empty();
        if live {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
    }
}

struct Snapshot {
    port: u16,
    error: Option<String>,
    pairing: Option<crate::receiver::PairingPrompt>,
    phones: Vec<(Fingerprint, PhoneView)>,
    trusted: Vec<(Fingerprint, String)>,
    discoverable: bool,
    media_control: bool,
    pc_playing: bool,
    pc_name: String,
}

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
            let p = ui.painter();
            p.circle_filled(rect.center(), 17.0, ACCENT);
            p.circle_filled(rect.center() + egui::vec2(5.0, 5.0), 12.0, theme::mix(ACCENT, ACCENT2, 0.7));
            icons::paint(p, rect.shrink(6.0), Icon::Headphones, Color32::WHITE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("HeadsetBridge").size(16.0).strong());
                ui.label(RichText::new(&snap.pc_name).small().color(MUTED));
            });
        });
        ui.add_space(22.0);
        for (page, icon, label) in [(Page::Home, Icon::Home, "Home"), (Page::Phones, Icon::Phone, "Phones"), (Page::Settings, Icon::Gear, "Settings")] {
            if nav_item(ui, icon, label, self.page == page) {
                self.page = page;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(2.0);
            let (dot, text) = match (&snap.error, snap.port) {
                (Some(_), _) => (DANGER, "Not running".to_string()),
                (None, 0) => (WARN, "Starting…".to_string()),
                (None, p) => (OK, format!("Ready · UDP {p}")),
            };
            status_line(ui, dot, &text);
            if snap.discoverable {
                status_line(ui, ACCENT2, "Visible to phones");
            }
            if snap.pc_playing {
                status_line(ui, WARN, "PC media playing");
            }
        });
    }

    fn home(&mut self, ui: &mut egui::Ui, snap: &Snapshot, settings: &Settings) {
        let streaming: Vec<_> = snap.phones.iter().filter(|(_, p)| p.streaming).collect();
        ui.label(RichText::new(if streaming.is_empty() { "Waiting for your phone" } else { "Now playing" }).size(26.0).strong());
        ui.label(
            RichText::new(if streaming.is_empty() {
                "Start streaming in the HeadsetBridge app on your phone. Its sound comes out here."
            } else {
                "Phone audio is playing through this PC's output."
            })
            .color(MUTED),
        );
        ui.add_space(14.0);
        if let Some(e) = &snap.error {
            theme::card().fill(DANGER.gamma_multiply(0.15)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Problem: {e}")).color(DANGER));
            });
            ui.add_space(10.0);
        }
        if streaming.is_empty() {
            self.empty_state(ui, snap);
        }
        for (fp, view) in snap.phones.iter().filter(|(_, p)| p.streaming) {
            self.phone_card(ui, *fp, view);
            ui.add_space(12.0);
        }
        let idle: Vec<_> = snap.phones.iter().filter(|(_, p)| !p.streaming).collect();
        if !idle.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Recently connected").color(MUTED));
            for (_, v) in idle {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        avatar(ui, &v.name, 30.0, false);
                        ui.label(RichText::new(&v.name).strong());
                        chip(ui, "Idle", MUTED);
                    });
                });
            }
        }
        if settings.pause_pc_media && !snap.media_control {
            ui.add_space(8.0);
            ui.label(RichText::new("Auto-pause is unavailable: no media-player connection (D-Bus).").small().color(MUTED));
        }
    }

    fn empty_state(&self, ui: &mut egui::Ui, snap: &Snapshot) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(200.0, 170.0), Sense::hover());
                let t = ui.input(|i| i.time) as f32;
                let c = rect.center();
                let p = ui.painter();
                for k in 0..3 {
                    let phase = ((t * 0.5 + k as f32 / 3.0) % 1.0).max(0.0);
                    let r = 30.0 + phase * 55.0;
                    let a = ((1.0 - phase) * 120.0) as u8;
                    p.circle_stroke(c, r, Stroke::new(2.0, Color32::from_rgba_unmultiplied(ACCENT.r(), ACCENT.g(), ACCENT.b(), a)));
                }
                p.circle_filled(c, 30.0, theme::mix(ACCENT, ACCENT2, 0.35));
                icons::paint(p, egui::Rect::from_center_size(c, Vec2::splat(30.0)), Icon::Phone, Color32::WHITE);
                ui.label(RichText::new("Listening for phones").size(17.0).strong());
                ui.label(
                    RichText::new(if snap.discoverable {
                        "Phones on the same Wi-Fi find this PC automatically."
                    } else {
                        "Automatic discovery is off. On your phone, enter one of these addresses:"
                    })
                    .color(MUTED),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (ip, nic) in &self.lan_ips {
                        let text = format!("{ip}:{}", snap.port);
                        let r = chip_button(ui, &format!("{text}  ·  {nic}"));
                        if r.clicked() {
                            ui.ctx().copy_text(text);
                        }
                        r.on_hover_text("Click to copy");
                    }
                });
                ui.add_space(4.0);
            });
        });
    }

    fn phone_card(&mut self, ui: &mut egui::Ui, fp: Fingerprint, v: &PhoneView) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                avatar(ui, &v.name, 40.0, v.playing());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(&v.name).size(17.0).strong());
                    ui.horizontal(|ui| {
                        if v.muted {
                            chip(ui, "Muted", WARN);
                        } else if v.playing() {
                            chip(ui, "● Playing", OK);
                        } else {
                            chip(ui, "Connected · silent", MUTED);
                        }
                        if let Some(l) = v.last_latency_ms {
                            chip(ui, &format!("≈ {l:.0} ms"), ACCENT2);
                        }
                        chip(ui, &format!("buffer {} ms", v.buffer_ms), MUTED);
                    });
                });
            });
            ui.add_space(10.0);
            let target = if v.muted { 0.0 } else { v.level };
            let m = self.meters.entry(fp).or_insert(0.0);
            *m = if target > *m { target } else { *m * 0.86 + target * 0.14 };
            meter(ui, *m);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let b = ui.add(egui::Button::new("").min_size(egui::vec2(44.0, 36.0)).fill(if v.muted { WARN.gamma_multiply(0.25) } else { CARD_HI }));
                icons::paint(ui.painter(), egui::Rect::from_center_size(b.rect.center(), Vec2::splat(22.0)), if v.muted { Icon::Muted } else { Icon::Speaker }, if v.muted { WARN } else { TEXT });
                if b.on_hover_text(if v.muted { "Unmute" } else { "Mute" }).clicked() {
                    self.send(HubCmd::SetMute(fp, !v.muted));
                }
                let mut vol = v.volume;
                let r = ui.add_enabled(!v.muted, egui::Slider::new(&mut vol, 0.0..=1.5).show_value(false));
                if r.changed() {
                    self.send(HubCmd::SetVolume(fp, vol));
                }
                ui.label(RichText::new(format!("{:.0}%", v.volume * 100.0)).monospace().color(MUTED));
            });
        });
    }

    fn phones_page(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.label(RichText::new("Phones").size(26.0).strong());
        ui.label(RichText::new("Phones you approved can connect without asking again.").color(MUTED));
        ui.add_space(14.0);
        if snap.trusted.is_empty() {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label("No paired phones yet. Open HeadsetBridge on your phone and pick this PC — you'll be asked to approve a code here.");
            });
        }
        for (fp, name) in &snap.trusted {
            let live = snap.phones.iter().find(|(f, _)| f == fp).map(|(_, v)| v);
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    avatar(ui, name, 34.0, live.is_some_and(|v| v.playing()));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(name).strong());
                        ui.label(RichText::new(format!("ID {}", &fp.to_hex()[..16])).small().monospace().color(MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let armed = self.forget_armed == Some(*fp);
                        let label = if armed { RichText::new("Click again to forget").color(Color32::WHITE) } else { RichText::new("Forget") };
                        let mut b = egui::Button::new(label);
                        if armed {
                            b = b.fill(DANGER);
                        }
                        if ui.add(b).clicked() {
                            if armed {
                                self.send(HubCmd::Forget(*fp));
                                self.forget_armed = None;
                            } else {
                                self.forget_armed = Some(*fp);
                            }
                        }
                        match live {
                            Some(v) if v.streaming => chip(ui, "Streaming", OK),
                            _ => chip(ui, "Offline", MUTED),
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, snap: &Snapshot, mut s: Settings) {
        let before = format!("{s:?}");
        ui.label(RichText::new("Settings").size(26.0).strong());
        ui.add_space(12.0);

        section(ui, "Sound", |ui| {
            ui.label(RichText::new("Latency mode").strong());
            ui.label(RichText::new("Applies the next time a phone starts streaming.").small().color(MUTED));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for m in [LatencyMode::Low, LatencyMode::Balanced, LatencyMode::Stable] {
                    let (name, help) = mode_label(m);
                    let sel = s.latency_mode == m;
                    let b = egui::Button::new(RichText::new(name).color(if sel { Color32::WHITE } else { TEXT })).fill(if sel { ACCENT } else { CARD_HI });
                    if ui.add(b).on_hover_text(help).clicked() {
                        s.latency_mode = m;
                    }
                }
            });
        });

        section(ui, "Smart pause", |ui| {
            toggle_row(
                ui,
                &mut s.pause_pc_media,
                "Pause PC media while a phone plays",
                if snap.media_control { "Music and videos on this PC pause, then resume 3 s after the phone goes quiet." } else { "Unavailable: media players can't be reached over D-Bus." },
            );
            toggle_row(ui, &mut s.pause_phone_when_pc_plays, "Pause phone media while the PC plays", "When you start something on this PC, the phone's music or video pauses.");
        });

        section(ui, "Startup", |ui| {
            let mut auto = self.autostart;
            toggle_row(ui, &mut auto, "Start at login", "Runs quietly in the background, ready for your phone.");
            if auto != self.autostart {
                if let (Some(dir), Ok(exe)) = (crate::autostart::autostart_dir(), std::env::current_exe()) {
                    if crate::autostart::set_enabled(&dir, &exe, auto).is_ok() {
                        self.autostart = auto;
                    }
                }
            }
            let tray = self.tray_ok.load(Ordering::Relaxed);
            toggle_row(
                ui,
                &mut s.close_to_tray,
                "Keep running when the window is closed",
                if tray { "Closing minimizes; use the tray icon to show or quit." } else { "No tray available here: closing quits the app." },
            );
        });

        section(ui, "Network", |ui| {
            toggle_row(ui, &mut s.discoverable, "Let phones find this PC automatically", "Announces this PC on your local network (mDNS).");
            ui.label(RichText::new(format!("Listening on UDP port {}", snap.port)).small().color(MUTED));
        });

        ui.add_space(8.0);
        ui.label(RichText::new(format!("HeadsetBridge {} · free and open", env!("CARGO_PKG_VERSION"))).small().color(MUTED));

        if format!("{s:?}") != before {
            self.send(HubCmd::Settings(s));
        }
    }
}

fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.label(RichText::new(title.to_uppercase()).small().strong().color(ACCENT2));
    ui.add_space(2.0);
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
    ui.add_space(14.0);
}

fn nav_item(ui: &mut egui::Ui, icon: Icon, label: &str, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), Sense::click());
    let hover = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || selected, 0.12);
    let p = ui.painter();
    if hover > 0.0 {
        let fill = if selected { ACCENT.gamma_multiply(0.22) } else { CARD_HI.gamma_multiply(hover) };
        p.rect_filled(rect, CornerRadius::same(10), fill);
    }
    if selected {
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 10.0), egui::vec2(3.0, 20.0));
        p.rect_filled(bar, CornerRadius::same(2), ACCENT);
    }
    let col = if selected { TEXT } else { theme::mix(MUTED, TEXT, hover) };
    icons::paint(p, egui::Rect::from_center_size(rect.left_center() + egui::vec2(24.0, 0.0), Vec2::splat(20.0)), icon, col);
    p.text(rect.left_center() + egui::vec2(44.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(15.0), col);
    ui.add_space(2.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn status_line(ui: &mut egui::Ui, dot: Color32, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, dot);
        ui.label(RichText::new(text).small().color(MUTED));
    });
}

fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new().fill(color.gamma_multiply(0.16)).corner_radius(99).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.label(RichText::new(text).small().strong().color(color));
    });
}

fn chip_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).monospace()).fill(CARD_HI).stroke(Stroke::new(1.0, BORDER)).corner_radius(99))
}

fn avatar(ui: &mut egui::Ui, name: &str, size: f32, active: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    if active {
        let t = ui.input(|i| i.time) as f32;
        let glow = 0.5 + 0.5 * (t * 3.0).sin();
        p.circle_stroke(c, size / 2.0 + 2.0, Stroke::new(2.0, OK.gamma_multiply(0.4 + 0.5 * glow)));
    }
    p.circle_filled(c, size / 2.0, theme::mix(ACCENT, ACCENT2, 0.3));
    let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    p.text(c, egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(size * 0.45), Color32::WHITE);
}

/// Bar meter: 40 rounded bars, height follows the level with a gentle wave so it feels alive.
fn meter(ui: &mut egui::Ui, level: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(16, 19, 25));
    let n = 40;
    let gap = 3.0;
    let w = (rect.width() - 16.0 - gap * (n as f32 - 1.0)) / n as f32;
    let t = ui.input(|i| i.time) as f32;
    let lvl = level.clamp(0.0, 1.0).powf(0.6);
    for k in 0..n {
        let x = rect.left() + 8.0 + k as f32 * (w + gap);
        let wave = 0.55 + 0.45 * ((k as f32 * 0.55 + t * 6.0).sin() * (k as f32 * 0.21 - t * 3.7).cos()).abs();
        let h = (4.0 + (rect.height() - 14.0) * lvl * wave).max(4.0);
        let bar = egui::Rect::from_center_size(egui::pos2(x + w / 2.0, rect.center().y), egui::vec2(w, h));
        let col = theme::mix(ACCENT, ACCENT2, k as f32 / n as f32);
        p.rect_filled(bar, CornerRadius::same(2), if lvl > 0.01 { col } else { BORDER });
    }
}

/// A row with a title, help text and an animated switch on the right.
fn toggle_row(ui: &mut egui::Ui, on: &mut bool, title: &str, help: &str) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            toggle(ui, on);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).strong());
                ui.label(RichText::new(help).small().color(MUTED));
            });
        });
    });
    ui.add_space(6.0);
}

fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = egui::vec2(46.0, 26.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), theme::mix(CARD_HI, ACCENT, t));
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 10.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
