//! The HeadsetBridge window: sidebar (Home / Phones / Alerts / Settings), live phone cards
//! with level meters, media controls and PC-sound sharing, a call banner, pairing dialog.

use crate::icons::{self, Icon};
use crate::media::NowPlaying;
use crate::notes::Note;
use crate::receiver::{Hub, HubCmd, PhoneView};
use hb_core::proto::MediaCmd;
use crate::settings::Settings;
use crate::theme::{self, accent, accent2, BORDER, CARD_HI, DANGER, MUTED, OK, SIDEBAR, TEXT, WARN};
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
    Alerts,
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
    update: Arc<std::sync::Mutex<Upd>>,
}

/// Where the updater is, shown in Settings and the sidebar.
#[derive(Clone)]
enum Upd {
    Idle,
    Checking,
    UpToDate,
    Available(crate::update::Release),
    Installing(String),
    Installed(String),
    Failed(String),
}

impl App {
    /// Checks for, or installs, an update on a background thread.
    fn run_update(&self, ctx: &egui::Context, install: Option<crate::update::Release>) {
        let st = self.update.clone();
        let ctx = ctx.clone();
        *st.lock().unwrap() = match &install {
            Some(r) => Upd::Installing(r.version.clone()),
            None => Upd::Checking,
        };
        std::thread::spawn(move || {
            let next = match install {
                None => match crate::update::check() {
                    Ok(Some(r)) => Upd::Available(r),
                    Ok(None) => Upd::UpToDate,
                    Err(e) => Upd::Failed(format!("Couldn't check: {e}")),
                },
                Some(r) => match crate::update::install(&r) {
                    Ok(()) => Upd::Installed(r.version),
                    Err(e) => Upd::Failed(e),
                },
            };
            *st.lock().unwrap() = next;
            ctx.request_repaint();
        });
    }

    pub fn new(cc: &eframe::CreationContext<'_>, hub: Hub, tray_ok: Arc<AtomicBool>, quitting: Arc<AtomicBool>) -> Self {
        // Kurdish, Arabic and Persian text from phones (notifications, callers, songs).
        cc.egui_ctx.set_fonts(crate::text::font_definitions());
        theme::apply(&cc.egui_ctx);
        let autostart = crate::autostart::autostart_dir().is_some_and(|d| crate::autostart::is_enabled(&d));
        let check = hub.state.lock().unwrap().settings.check_updates;
        let app = Self {
            hub,
            page: Page::Home,
            lan_ips: lan_ips(),
            autostart,
            tray_ok,
            quitting,
            forget_armed: None,
            meters: HashMap::new(),
            update: Arc::new(std::sync::Mutex::new(Upd::Idle)),
        };
        if check {
            app.run_update(&cc.egui_ctx, None);
        }
        app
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
        theme::set_accent(&ctx, settings.accent);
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
            use crate::text::display as d;
            let mut phones: Vec<_> = s
                .phones
                .iter()
                .map(|(fp, v)| {
                    let mut v = v.clone();
                    v.name = d(&v.name);
                    if let Some(np) = v.now_playing.as_mut() {
                        np.title = d(&np.title);
                        np.artist = d(&np.artist);
                    }
                    (*fp, v)
                })
                .collect();
            phones.sort_by(|a, b| b.1.streaming.cmp(&a.1.streaming).then(b.1.online.cmp(&a.1.online)).then(a.1.name.cmp(&b.1.name)));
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
                pc_now_playing: s.pc_now_playing.clone().map(|mut np| {
                    np.title = d(&np.title);
                    np.artist = d(&np.artist);
                    np
                }),
                notes: s
                    .notes
                    .list()
                    .iter()
                    .map(|n| {
                        let mut n = n.clone();
                        n.app = d(&n.app);
                        n.title = d(&n.title);
                        n.text = d(&n.text);
                        n
                    })
                    .collect(),
                ringing: s.ringing.clone().map(|(fp, caller)| {
                    let phone = s.phones.get(&fp).map(|v| d(&v.name)).unwrap_or_default();
                    (phone, d(&caller))
                }),
            }
        };

        title_bar(ui, &snap.pc_name);
        resize_edges(&ctx);

        egui::Panel::left("nav")
            .exact_size(220.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(18)))
            .show(ui, |ui| self.sidebar(ui, &snap));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(32, 26))).show(ui, |ui| {
            if let Some((phone, caller)) = &snap.ringing {
                self.call_banner(ui, phone, caller);
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.page {
                Page::Home => self.home(ui, &snap, &settings),
                Page::Phones => self.phones_page(ui, &snap),
                Page::Alerts => self.alerts_page(ui, &snap),
                Page::Settings => self.settings_page(ui, &snap, settings.clone()),
            });
        });

        if let Some(p) = &snap.pairing {
            egui::Modal::new(egui::Id::unique("pairing")).backdrop_color(Color32::from_black_alpha(170)).show(&ctx, |ui| {
                ui.set_width(380.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    icons::icon(ui, Icon::Phone, 44.0, accent2());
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
                        if ui.add_sized([w, 40.0], egui::Button::new(RichText::new("Approve").strong().color(Color32::WHITE)).fill(accent())).clicked() {
                            self.send(HubCmd::Approve(p.fp, p.name.clone()));
                        }
                    });
                });
            });
        }

        // Keep meters and pulses moving while something is live.
        let live = snap.phones.iter().any(|(_, p)| p.streaming) || snap.phones.is_empty() || snap.ringing.is_some();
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
    pc_now_playing: Option<NowPlaying>,
    notes: Vec<Note>,
    /// (phone name, caller) while a call rings.
    ringing: Option<(String, String)>,
}

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
            let p = ui.painter();
            p.circle_filled(rect.center(), 17.0, accent());
            p.circle_filled(rect.center() + egui::vec2(5.0, 5.0), 12.0, theme::mix(accent(), accent2(), 0.7));
            icons::paint(p, rect.shrink(6.0), Icon::Headphones, Color32::WHITE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("HeadsetBridge").size(16.0).strong());
                ui.label(RichText::new(&snap.pc_name).small().color(MUTED));
            });
        });
        ui.add_space(22.0);
        let alerts = if snap.notes.is_empty() { "Alerts".to_string() } else { format!("Alerts  ·  {}", snap.notes.len()) };
        for (page, icon, label) in [
            (Page::Home, Icon::Home, "Home"),
            (Page::Phones, Icon::Phone, "Phones"),
            (Page::Alerts, Icon::Bell, alerts.as_str()),
            (Page::Settings, Icon::Gear, "Settings"),
        ] {
            if nav_item(ui, icon, label, self.page == page) {
                self.page = page;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(2.0);
            let busy = snap.ringing.is_some() || snap.phones.iter().any(|(_, p)| (p.streaming && !p.muted) || p.receiving_pc);
            let stop = egui::Button::new(RichText::new("Stop everything").color(if busy { Color32::WHITE } else { MUTED }))
                .fill(if busy { DANGER } else { theme::CARD })
                .corner_radius(10.0)
                .min_size(Vec2::new(ui.available_width(), 34.0));
            if ui
                .add(stop)
                .on_hover_text("Stops PC sound to phones, stops ringing, mutes every phone here and unmutes this PC. Unmute a phone on its card.")
                .clicked()
            {
                let _ = self.hub.cmds.send(crate::receiver::HubCmd::StopAll);
            }
            ui.add_space(10.0);
            let (dot, text) = match (&snap.error, snap.port) {
                (Some(_), _) => (DANGER, "Not running".to_string()),
                (None, 0) => (WARN, "Starting…".to_string()),
                (None, p) => (OK, format!("Ready · UDP {p}")),
            };
            status_line(ui, dot, &text);
            if let Upd::Available(r) = &*self.update.lock().unwrap() {
                status_line(ui, accent(), &format!("Update {} ready", r.version));
            }
            if snap.discoverable {
                status_line(ui, accent2(), "Visible to phones");
            }
            if snap.pc_playing {
                status_line(ui, WARN, "PC media playing");
            }
        });
    }

    fn home(&mut self, ui: &mut egui::Ui, snap: &Snapshot, settings: &Settings) {
        let online: Vec<_> = snap.phones.iter().filter(|(_, p)| p.online || p.streaming).collect();
        let streaming = online.iter().any(|(_, p)| p.streaming);
        ui.label(RichText::new(if online.is_empty() { "Waiting for your phone" } else if streaming { "Now playing" } else { "Connected" }).size(26.0).strong());
        ui.label(
            RichText::new(if online.is_empty() {
                "Open HeadsetBridge on your phone. Its sound, notifications and calls come here."
            } else if streaming {
                "Phone audio is playing through this PC's output."
            } else {
                "Tap the big button on the phone to stream its sound here."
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
        if online.is_empty() {
            self.empty_state(ui, snap);
            ui.add_space(12.0);
        }
        for (fp, view) in &online {
            self.phone_card(ui, *fp, view);
            ui.add_space(12.0);
        }
        if let Some(np) = &snap.pc_now_playing {
            self.pc_card(ui, snap, np);
            ui.add_space(12.0);
        }
        let idle: Vec<_> = snap.phones.iter().filter(|(_, p)| !p.online && !p.streaming).collect();
        if !idle.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Recently connected").color(MUTED));
            for (_, v) in idle {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        avatar(ui, &v.name, 30.0, false);
                        ui.label(RichText::new(&v.name).strong());
                        chip(ui, "Offline", MUTED);
                        if let Some((pct, _)) = v.battery {
                            chip(ui, &format!("last seen at {pct}%"), MUTED);
                        }
                    });
                });
            }
        }
        if settings.pause_pc_media && !snap.media_control {
            ui.add_space(8.0);
            ui.label(RichText::new("Auto-pause is unavailable: no media-player connection (D-Bus).").small().color(MUTED));
        }
    }

    /// What this PC is playing, with buttons (they also work from the phone).
    fn pc_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, np: &NowPlaying) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(10), theme::mix(accent(), accent2(), 0.5));
                icons::paint(ui.painter(), rect.shrink(9.0), Icon::Monitor, Color32::WHITE);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(format!("This PC · {}", snap.pc_name)).small().color(MUTED));
                    ui.label(RichText::new(if np.title.is_empty() { np.app.as_str() } else { np.title.as_str() }).size(16.0).strong());
                    let sub = [np.artist.as_str(), np.app.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    ui.label(RichText::new(sub).small().color(MUTED));
                });
            });
        });
    }

    fn call_banner(&mut self, ui: &mut egui::Ui, phone: &str, caller: &str) {
        let t = ui.input(|i| i.time) as f32;
        let pulse = 0.5 + 0.5 * (t * 4.0).sin();
        egui::Frame::new().fill(theme::mix(OK.gamma_multiply(0.18), OK.gamma_multiply(0.3), pulse)).corner_radius(16).stroke(Stroke::new(1.0, OK)).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icons::icon(ui, Icon::Call, 30.0, OK);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(if caller.is_empty() { "Incoming call" } else { caller }).size(17.0).strong());
                    ui.label(RichText::new(format!("Ringing on {phone} · answer on the phone")).small().color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Silence ring").clicked() {
                        self.send(HubCmd::StopRinging);
                    }
                });
            });
        });
        ui.add_space(14.0);
    }

    fn alerts_page(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Alerts").size(26.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !snap.notes.is_empty() && ui.button("Clear all").clicked() {
                    self.send(HubCmd::ClearNotes);
                }
            });
        });
        ui.label(RichText::new("Notifications and calls from your phones. They leave this list when you read them on the phone.").color(MUTED));
        ui.add_space(14.0);
        if snap.notes.is_empty() {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    icons::icon(ui, Icon::Bell, 40.0, MUTED);
                    ui.label(RichText::new("Nothing new").size(16.0).strong());
                    ui.label(RichText::new("On the phone, allow notification access in HeadsetBridge → Settings.").small().color(MUTED));
                });
            });
        }
        for n in &snap.notes {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    let col = if n.call { OK } else { accent() };
                    ui.painter().circle_filled(rect.center(), 18.0, col.gamma_multiply(0.22));
                    icons::paint(ui.painter(), rect.shrink(8.0), if n.call { Icon::Call } else { Icon::Bell }, col);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&n.app).small().strong().color(col));
                            ui.label(RichText::new(format!("· {} · {}", n.phone, ago(n.at))).small().color(MUTED));
                        });
                        ui.label(RichText::new(&n.title).strong());
                        if !n.text.is_empty() {
                            ui.label(RichText::new(&n.text).color(theme::mix(MUTED, TEXT, 0.5)));
                        }
                    });
                });
            });
            ui.add_space(8.0);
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
                    p.circle_stroke(c, r, Stroke::new(2.0, Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), a)));
                }
                p.circle_filled(c, 30.0, theme::mix(accent(), accent2(), 0.35));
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
                        if v.receiving_pc {
                            chip(ui, "Hearing this PC", accent2());
                        } else if v.muted {
                            chip(ui, "Muted", WARN);
                        } else if v.playing() {
                            chip(ui, "● Playing", OK);
                        } else if v.streaming {
                            chip(ui, "Streaming · silent", MUTED);
                        } else {
                            chip(ui, "Connected", OK);
                        }
                        if let Some((pct, charging)) = v.battery {
                            let col = if charging { OK } else if pct <= 15 { DANGER } else { MUTED };
                            chip(ui, &format!("{pct}%{}", if charging { " · charging" } else { "" }), col);
                        }
                        if let Some(l) = v.last_latency_ms {
                            chip(ui, &format!("≈ {l:.0} ms"), accent2());
                        }
                        if v.streaming {
                            chip(ui, &format!("buffer {} ms", v.buffer_ms), MUTED);
                        }
                    });
                });
            });
            ui.add_space(10.0);
            if v.streaming {
                let target = if v.muted || v.receiving_pc { 0.0 } else { v.level };
                let m = self.meters.entry(fp).or_insert(0.0);
                *m = if target > *m { target } else { *m * 0.86 + target * 0.14 };
                meter(ui, *m);
                ui.add_space(10.0);
            }
            if let Some(np) = &v.now_playing {
                self.media_row(ui, fp, np);
                ui.add_space(8.0);
            }
            let mut share = v.receiving_pc;
            toggle_row(ui, &mut share, "Send this PC's sound to the phone", "The phone plays everything this PC plays; the PC goes quiet.");
            if share != v.receiving_pc {
                self.send(HubCmd::PcToPhone(fp, share));
            }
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

    /// The phone's media player, with previous / play-pause / next.
    fn media_row(&mut self, ui: &mut egui::Ui, fp: Fingerprint, np: &NowPlaying) {
        egui::Frame::new().fill(CARD_HI).corner_radius(12).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(if np.title.is_empty() { np.app.as_str() } else { np.title.as_str() }).strong());
                    let sub = [np.artist.as_str(), np.app.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    ui.label(RichText::new(sub).small().color(MUTED));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Next, false).on_hover_text("Next").clicked() {
                        self.send(HubCmd::PhoneMedia(fp, MediaCmd::Next));
                    }
                    if icon_button(ui, if np.playing { Icon::Pause } else { Icon::Play }, true).on_hover_text("Play / pause").clicked() {
                        self.send(HubCmd::PhoneMedia(fp, MediaCmd::PlayPause));
                    }
                    if icon_button(ui, Icon::Prev, false).on_hover_text("Previous").clicked() {
                        self.send(HubCmd::PhoneMedia(fp, MediaCmd::Previous));
                    }
                });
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
                            Some(v) if v.online => chip(ui, "Connected", OK),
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
                    let b = egui::Button::new(RichText::new(name).color(if sel { Color32::WHITE } else { TEXT })).fill(if sel { accent() } else { CARD_HI });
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

        section(ui, "Notifications & calls", |ui| {
            toggle_row(ui, &mut s.notify_desktop, "Show phone notifications on this PC", "Messages and calls appear as desktop notifications.");
            toggle_row(ui, &mut s.notify_sound, "Chime in the headset", "A soft two-note chime for each new notification.");
            toggle_row(ui, &mut s.ring_on_calls, "Ring in the headset for calls", "Rings until you answer or decline on the phone (at most 45 s).");
            percent_slider(ui, &mut s.alert_volume, 0.0..=1.0, "Alert loudness", "How loud the chime and the call ring are in the headset.");
        });

        section(ui, "PC sound to phones", |ui| {
            toggle_row(
                ui,
                &mut s.mute_pc_while_sending,
                "Silence this PC while a phone plays its sound",
                "The PC's speakers or headset go quiet; restored when sharing stops or the app quits.",
            );
        });

        section(ui, "New phones", |ui| {
            percent_slider(ui, &mut s.default_volume, 0.0..=1.5, "Starting volume", "The volume a phone gets on this PC the first time it plays.");
        });

        section(ui, "Look", |ui| {
            ui.label(RichText::new("Accent color").strong());
            ui.horizontal(|ui| {
                for (i, (name, a, b)) in theme::ACCENTS.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                    let p = ui.painter();
                    p.circle_filled(rect.center(), 16.0, *a);
                    p.circle_filled(rect.center() + egui::vec2(5.0, 5.0), 10.0, theme::mix(*a, *b, 0.8));
                    if s.accent == i {
                        p.circle_stroke(rect.center(), 17.5, Stroke::new(2.5, Color32::WHITE));
                    }
                    if resp.on_hover_text(*name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        s.accent = i;
                    }
                }
            });
            ui.label(RichText::new(format!("{} · matches the phone app's palettes", theme::palette(s.accent).0)).small().color(MUTED));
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

        section(ui, "Updates", |ui| {
            let upd = self.update.lock().unwrap().clone();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("HeadsetBridge {}", crate::update::CURRENT)).strong());
                    let (line, col) = match &upd {
                        Upd::Idle => ("Not checked yet".to_string(), MUTED),
                        Upd::Checking => ("Checking GitHub…".to_string(), MUTED),
                        Upd::UpToDate => ("You have the latest version".to_string(), OK),
                        Upd::Available(r) => (format!("Version {} is available", r.version), accent()),
                        Upd::Installing(v) => (format!("Downloading and checking {v}…"), MUTED),
                        Upd::Installed(v) => (format!("{v} installed. Restart to use it."), OK),
                        Upd::Failed(e) => (e.clone(), DANGER),
                    };
                    ui.label(RichText::new(line).small().color(col));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &upd {
                    Upd::Available(r) => {
                        if ui.add(egui::Button::new(RichText::new("Install").color(Color32::WHITE)).fill(accent())).clicked() {
                            self.run_update(ui.ctx(), Some(r.clone()));
                        }
                    }
                    Upd::Installed(_) => {
                        if ui.add(egui::Button::new(RichText::new("Restart now").color(Color32::WHITE)).fill(accent())).clicked() {
                            crate::update::restart();
                        }
                    }
                    Upd::Checking | Upd::Installing(_) => {
                        ui.spinner();
                    }
                    _ => {
                        if ui.button("Check now").clicked() {
                            self.run_update(ui.ctx(), None);
                        }
                    }
                });
            });
            if let Upd::Available(r) = &upd {
                if !r.notes.trim().is_empty() {
                    ui.label(RichText::new(r.notes.trim()).small().color(MUTED));
                }
            }
            toggle_row(ui, &mut s.check_updates, "Check for updates at start", "Asks GitHub for the latest release. Nothing is installed without your click.");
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
    ui.label(RichText::new(title.to_uppercase()).small().strong().color(accent2()));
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
        let fill = if selected { accent().gamma_multiply(0.22) } else { CARD_HI.gamma_multiply(hover) };
        p.rect_filled(rect, CornerRadius::same(10), fill);
    }
    if selected {
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 10.0), egui::vec2(3.0, 20.0));
        p.rect_filled(bar, CornerRadius::same(2), accent());
    }
    let col = if selected { TEXT } else { theme::mix(MUTED, TEXT, hover) };
    icons::paint(p, egui::Rect::from_center_size(rect.left_center() + egui::vec2(24.0, 0.0), Vec2::splat(20.0)), icon, col);
    p.text(rect.left_center() + egui::vec2(44.0, 0.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(15.0), col);
    ui.add_space(2.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, primary: bool) -> egui::Response {
    let b = ui.add(egui::Button::new("").min_size(egui::vec2(34.0, 30.0)).fill(if primary { accent() } else { CARD_HI }));
    icons::paint(ui.painter(), egui::Rect::from_center_size(b.rect.center(), Vec2::splat(16.0)), icon, Color32::WHITE);
    b.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "just now", "4 min ago", "2 h ago".
fn ago(t: std::time::Instant) -> String {
    let s = t.elapsed().as_secs();
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        _ => format!("{} h ago", s / 3600),
    }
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
    p.circle_filled(c, size / 2.0, theme::mix(accent(), accent2(), 0.3));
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
        let col = theme::mix(accent(), accent2(), k as f32 / n as f32);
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
    p.rect_filled(rect, CornerRadius::same(13), theme::mix(CARD_HI, accent(), t));
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 10.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::ago;
    use std::time::{Duration, Instant};

    #[test]
    fn relative_times() {
        let now = Instant::now();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - Duration::from_secs(300)), "5 min ago");
        assert_eq!(ago(now - Duration::from_secs(7300)), "2 h ago");
    }
}

/// Our own title bar: the window has no system frame, so it looks the same everywhere.
fn title_bar(ui: &mut egui::Ui, pc_name: &str) {
    use egui::{Align2, FontId, Sense, Vec2, ViewportCommand as V};
    egui::Panel::top("title").exact_size(38.0).frame(egui::Frame::new().fill(SIDEBAR)).show(ui, |ui| {
        let ctx = ui.ctx().clone();
        let rect = ui.max_rect();
        let bar = ui.interact(rect, egui::Id::unique("hb_title_drag"), Sense::click_and_drag());
        if bar.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(V::StartDrag);
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if bar.double_clicked() {
            ctx.send_viewport_cmd(V::Maximized(!maximized));
        }
        let p = ui.painter();
        p.text(rect.left_center() + Vec2::new(18.0, 0.0), Align2::LEFT_CENTER, "HeadsetBridge", FontId::proportional(13.0), theme::MUTED);
        if !pc_name.is_empty() {
            p.text(rect.center(), Align2::CENTER_CENTER, pc_name, FontId::proportional(12.0), theme::MUTED.gamma_multiply(0.7));
        }
        // Buttons, right to left: close, maximize, minimize.
        let size = Vec2::new(46.0, rect.height());
        for (i, kind) in [0u8, 1, 2].into_iter().enumerate() {
            let r = egui::Rect::from_min_size(egui::pos2(rect.right() - size.x * (i as f32 + 1.0), rect.top()), size);
            let resp = ui.interact(r, egui::Id::unique(("hb_title_btn", kind)), Sense::click());
            let hover = resp.hovered();
            if hover {
                let fill = if kind == 0 { theme::DANGER } else { theme::CARD_HI };
                ui.painter().rect_filled(r, 0.0, fill);
            }
            let col = if hover { theme::TEXT } else { theme::MUTED };
            let st = egui::Stroke::new(1.3, col);
            let c = r.center();
            let d = 5.0;
            let pt = ui.painter();
            match kind {
                0 => {
                    pt.line_segment([c + Vec2::new(-d, -d), c + Vec2::new(d, d)], st);
                    pt.line_segment([c + Vec2::new(-d, d), c + Vec2::new(d, -d)], st);
                }
                1 => {
                    pt.rect_stroke(egui::Rect::from_center_size(c, Vec2::splat(d * 2.0)), 1.5, st, egui::StrokeKind::Middle);
                }
                _ => {
                    pt.line_segment([c + Vec2::new(-d, 0.0), c + Vec2::new(d, 0.0)], st);
                }
            }
            if resp.clicked() {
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
fn resize_edges(ctx: &egui::Context) {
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

/// A labelled 0–N% slider for a setting.
fn percent_slider(ui: &mut egui::Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>, title: &str, help: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title));
            ui.label(RichText::new(help).small().color(MUTED));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Slider::new(v, range).show_value(false).trailing_fill(true));
            ui.label(RichText::new(format!("{:.0}%", *v * 100.0)).color(MUTED));
        });
    });
}
