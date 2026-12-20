//! The HeadsetBridge window: sidebar (Home / Phones / Alerts / Settings), live phone cards
//! with level meters, media controls and PC-sound sharing, a call banner, pairing dialog.

use crate::icons::{self, Icon};
use crate::media::NowPlaying;
use crate::nic::{Nic, nics, same_subnet};
use crate::notes::Note;
use crate::receiver::{Hub, HubCmd, PhoneView};
use crate::settings::Settings;
use crate::theme::{self, DANGER, OK, WARN, accent, accent2, border, muted, on_accent, sidebar, surface_hi, text};
use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2};
use hb_core::audio::LatencyMode;
use hb_core::identity::Fingerprint;
use hb_core::proto::MediaCmd;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// First window size and the smallest the user can shrink it to (points).
pub const DEFAULT_SIZE: (f32, f32) = (1100.0, 760.0);
pub const MIN_SIZE: (f32, f32) = (820.0, 560.0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Phones,
    Alerts,
    Appearance,
    Settings,
    Clipboard,
    About,
}

pub struct App {
    hub: Hub,
    page: Page,
    /// Showing the mini player; the full window's size to go back to.
    mini: bool,
    before_mini: Option<Vec2>,
    /// The open text-message composer: phone, number, message.
    sms_to: Option<(Fingerprint, String, String)>,
    lan_ips: Vec<Nic>,
    lan_checked: std::time::Instant,
    /// The window has been checked against the screen size once.
    fitted: bool,
    /// Font choice the loaded fonts were built for.
    font_applied: String,
    autostart: bool,
    tray_ok: Arc<AtomicBool>,
    window: Arc<crate::window::Window>,
    forget_armed: Option<Fingerprint>,
    meters: HashMap<Fingerprint, f32>,
    update: UpdState,
    /// The update version whose "ready" popup the user closed with Later.
    later: Option<String>,
    /// The PC name being typed in Settings; saved only on "Save" so phones don't see every keystroke.
    name_edit: Option<String>,
    /// The sidebar logo (the app icon), made for this window.
    logo: Option<egui::TextureHandle>,
    /// The developer's photo on the About page.
    developer: Option<egui::TextureHandle>,
    clip_page: crate::clippage::ClipPage,
    /// Icon version and size the sidebar logo was drawn for.
    logo_for: (u64, u32),
    icon_preview: Option<(u64, egui::TextureHandle)>,
    icon_msg: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// Alerts page shows History instead of new alerts.
    alerts_history: bool,
    /// Output devices for "Play on", refreshed now and then.
    outputs: Vec<(String, String)>,
    history_query: String,
    /// Reply being typed, per phone notification.
    replies: HashMap<(Fingerprint, String), String>,
    /// Window geometry last saved, and when it last changed (saved once it settles).
    geom_saved: Option<crate::settings::WinGeom>,
    geom_changed: Option<(crate::settings::WinGeom, std::time::Instant)>,
}

/// Where the updater is, shown in Settings and the sidebar.
#[derive(Clone)]
pub enum Upd {
    Idle,
    Checking,
    UpToDate,
    Available(crate::update::Release),
    Downloading(String),
    /// Downloaded and verified; installs when the user clicks "Restart to update".
    Ready(String),
    Failed(String),
}

pub type UpdState = Arc<std::sync::Mutex<Upd>>;

/// The first window size for a monitor of size `m`: the default, shrunk to fit small screens
/// (kept well under full size so window managers don't auto-maximize it).
fn want_size(m: egui::Vec2) -> egui::Vec2 {
    egui::vec2(DEFAULT_SIZE.0.min(m.x * 0.8), DEFAULT_SIZE.1.min(m.y * 0.8))
}

pub fn new_update_state() -> UpdState {
    Arc::new(std::sync::Mutex::new(Upd::Idle))
}

impl Upd {
    /// Nothing in progress and nothing waiting: a new check may start.
    fn idle(&self) -> bool {
        matches!(self, Upd::Idle | Upd::UpToDate | Upd::Available(_) | Upd::Failed(_))
    }
}

/// Checks GitHub (unless `install` names a release already found) and, when `download`
/// is set, fetches and verifies the new version. Never installs: that needs a click.
pub fn update_job(
    st: &std::sync::Mutex<Upd>,
    repaint: &dyn Fn(),
    cmds: &tokio::sync::mpsc::UnboundedSender<HubCmd>,
    install: Option<crate::update::Release>,
    download: bool,
) {
    let set = |u: Upd| {
        *st.lock().unwrap() = u;
        repaint();
    };
    let r = match install {
        Some(r) => r,
        None => {
            set(Upd::Checking);
            match crate::update::check() {
                Ok(Some(r)) => r,
                Ok(None) => return set(Upd::UpToDate),
                Err(e) => return set(Upd::Failed(format!("Couldn't check: {e}"))),
            }
        }
    };
    if !download {
        return set(Upd::Available(r));
    }
    set(Upd::Downloading(r.version.clone()));
    match crate::update::download(&r) {
        Ok(()) => {
            let _ = cmds.send(HubCmd::Notify {
                key: "update".into(),
                title: format!("HeadsetBridge {} is ready", r.version),
                body: "Open HeadsetBridge and click \"Restart to update\".".into(),
            });
            set(Upd::Ready(r.version));
        }
        Err(e) => set(Upd::Failed(e)),
    }
}

/// Looks for updates at start and every few hours while running, window open or not.
pub fn start_update_timer(st: UpdState, window: Arc<crate::window::Window>, hub: Hub) {
    std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            let mut last: Option<std::time::Instant> = None;
            loop {
                let (on, auto) = {
                    let s = &hub.state.lock().unwrap().settings;
                    (s.check_updates, s.auto_download_updates)
                };
                let idle = st.lock().unwrap().idle();
                let now = std::time::Instant::now();
                if crate::update::should_check(on, idle, last, now) {
                    last = Some(now);
                    update_job(&st, &|| window.repaint(), &hub.cmds, None, auto);
                    // Automatic checks stay quiet without internet; "Check now" still shows errors.
                    let mut u = st.lock().unwrap();
                    if matches!(*u, Upd::Failed(_)) {
                        *u = Upd::Idle;
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        })
        .expect("spawn update thread");
}

/// Checks for, or downloads, an update on a background thread.
pub fn run_update(st: &UpdState, window: &Arc<crate::window::Window>, hub: &Hub, install: Option<crate::update::Release>) {
    let (st, window, hub) = (st.clone(), window.clone(), hub.clone());
    let download = install.is_some() || hub.state.lock().unwrap().settings.auto_download_updates;
    std::thread::spawn(move || update_job(&st, &|| window.repaint(), &hub.cmds, install, download));
}

impl App {
    /// Same as the phone: once an update is downloaded and verified, ask to install it.
    fn update_popup(&mut self, ctx: &egui::Context) {
        let Upd::Ready(v) = self.update.lock().unwrap().clone() else { return };
        if self.later.as_deref() == Some(v.as_str()) {
            return;
        }
        egui::Window::new("Update ready").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("HeadsetBridge {v} is downloaded and verified."));
            ui.label(RichText::new("Install it now? The app restarts in a moment.").small().color(muted()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("Install & restart").color(on_accent())).fill(accent())).clicked()
                    && let Err(e) = crate::update::apply_and_restart()
                {
                    *self.update.lock().unwrap() = Upd::Failed(e);
                }
                if ui.button("Later").clicked() {
                    self.later = Some(v.clone());
                }
            });
        });
    }

    fn run_update(&self, install: Option<crate::update::Release>) {
        run_update(&self.update, &self.window, &self.hub, install);
    }

    pub fn new(cc: &eframe::CreationContext<'_>, hub: Hub, tray_ok: Arc<AtomicBool>, window: Arc<crate::window::Window>, update: UpdState) -> Self {
        // Kurdish, Arabic and Persian text from phones (notifications, callers, songs).
        let font = hub.state.lock().unwrap().settings.ui_font.clone();
        cc.egui_ctx.set_fonts(crate::text::font_definitions(&font));
        // Zoom is ours (saved, and shared with the slider in Appearance), not egui's own.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        theme::apply(&cc.egui_ctx);
        crate::icons::reset();
        let autostart = crate::autostart::autostart_dir().is_some_and(|d| crate::autostart::is_enabled(&d));
        let page = match std::env::args().find_map(|a| a.strip_prefix("--page=").map(str::to_string)).as_deref() {
            Some("phones") => Page::Phones,
            Some("alerts") => Page::Alerts,
            Some("appearance") => Page::Appearance,
            Some("settings") => Page::Settings,
            Some("about") => Page::About,
            Some("clipboard") => Page::Clipboard,
            _ => Page::Home,
        };
        #[cfg(debug_assertions)]
        if std::env::args().any(|a| a == "--demo-alerts") {
            // Sample notifications in Kurdish, Arabic and with emoji, to check how they render.
            let mut st = hub.state.lock().unwrap();
            let fp = hb_core::identity::Fingerprint([0; 32]);
            for (i, (app, title, text)) in [
                ("iFollow App", "🎮 یاریەکی نوێ زیادکرا!", "یاریەکی نوێی Razer Gold زیادکرا بۆ iFollow! ئێستا دەتوانیت بیکڕیت و خۆشی ببینیت 🎉✨"),
                ("Instagram", "ρΔ͟ι", "Liked your message. ❤️👍🏻"),
                ("WhatsApp", "محمد (العمل)", "مرحبا، كيف حالك؟ 😂🙏"),
                ("Snapchat", "🐤", "sent you a Snap • 🔥"),
            ]
            .into_iter()
            .enumerate()
            {
                st.notes.push(crate::notes::Note {
                    fp,
                    phone: "Demo phone".into(),
                    id: i.to_string(),
                    app: app.into(),
                    title: title.into(),
                    text: text.into(),
                    call: false,
                    at: std::time::Instant::now(),
                    can_reply: i % 2 == 0,
                });
            }
        }

        Self {
            hub,
            page,
            sms_to: None,
            mini: false,
            before_mini: None,
            lan_ips: nics(),
            lan_checked: std::time::Instant::now(),
            fitted: false,
            font_applied: font,
            autostart,
            tray_ok,
            window,
            forget_armed: None,
            meters: HashMap::new(),
            update,
            later: None,
            name_edit: None,
            logo: None,
            developer: None,
            clip_page: Default::default(),
            logo_for: (0, 0),
            icon_preview: None,
            icon_msg: Default::default(),
            alerts_history: false,
            outputs: crate::player::outputs(),
            history_query: String::new(),
            replies: HashMap::new(),
            geom_saved: None,
            geom_changed: None,
        }
    }

    /// Per-frame housekeeping: keyboard zoom, saved zoom and font, first-frame window fit,
    /// and a refreshed address list.
    fn window_chores(&mut self, ctx: &egui::Context, settings: &mut Settings) {
        use egui::{Key, Modifiers};
        // Ctrl + / Ctrl - / Ctrl 0 (Cmd on macOS), with or without Shift for the + sign.
        let mut scale = settings.ui_scale;
        ctx.input_mut(|i| {
            for m in [Modifiers::COMMAND, Modifiers::COMMAND | Modifiers::SHIFT] {
                if i.consume_key(m, Key::Equals) || i.consume_key(m, Key::Plus) {
                    scale += 0.1;
                }
                if i.consume_key(m, Key::Minus) {
                    scale -= 0.1;
                }
            }
            if i.consume_key(Modifiers::COMMAND, Key::Num0) {
                scale = 1.0;
            }
        });
        scale = ((scale.clamp(0.7, 2.0)) * 100.0).round() / 100.0;
        if (scale - settings.ui_scale).abs() > f32::EPSILON {
            settings.ui_scale = scale;
            self.send(HubCmd::Settings(settings.clone()));
        }
        if (ctx.zoom_factor() - settings.ui_scale).abs() > 0.001 {
            ctx.set_zoom_factor(settings.ui_scale);
        }
        if settings.ui_font != self.font_applied {
            ctx.set_fonts(crate::text::font_definitions(&settings.ui_font));
            self.font_applied = settings.ui_font.clone();
        }
        if !self.mini {
            self.track_geometry(ctx, settings);
        }
        // A window that remembers its place opens there; only a first-ever window is fitted.
        if !self.fitted && settings.window.is_some() {
            self.fitted = true;
        }
        // A fresh window is sized for a big screen; on a small one, shrink it to fit.
        if !self.fitted
            && let Some(m) = ctx.input(|i| i.viewport().monitor_size)
        {
            self.fitted = true;
            // Some desktops (GNOME) maximize a new window that is nearly screen-sized; we never
            // ask for that, so undo it and use the fitted size instead.
            if ctx.input(|i| i.viewport().maximized).unwrap_or(false) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            }
            let want = want_size(m);
            let have = ctx.input(|i| i.viewport().inner_rect).map(|r| r.size() * ctx.zoom_factor());
            if have.is_some_and(|h| h.x > want.x + 1.0 || h.y > want.y + 1.0) {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want / ctx.zoom_factor()));
            }
        }
        if self.lan_checked.elapsed() > Duration::from_secs(5) {
            self.lan_checked = std::time::Instant::now();
            self.lan_ips = nics();
        }
    }

    fn send(&self, c: HubCmd) {
        let _ = self.hub.cmds.send(c);
    }

    /// Saves the window's size, position and maximized state once they stop changing.
    fn track_geometry(&mut self, ctx: &egui::Context, settings: &mut Settings) {
        let z = ctx.zoom_factor();
        let Some(g) = ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) || v.fullscreen == Some(true) {
                return None;
            }
            let inner = v.inner_rect?;
            let maximized = v.maximized.unwrap_or(false);
            let prev = settings.window;
            // While maximized keep the normal size, so un-maximizing goes back to it.
            let (w, h) = match (maximized, prev) {
                (true, Some(p)) => (p.w, p.h),
                _ => (inner.width() * z, inner.height() * z),
            };
            let pos = if maximized { prev.and_then(|p| p.x.zip(p.y)) } else { v.outer_rect.map(|r| (r.min.x * z, r.min.y * z)) };
            Some(crate::settings::WinGeom { w: w.round(), h: h.round(), x: pos.map(|p| p.0.round()), y: pos.map(|p| p.1.round()), maximized })
        }) else {
            return;
        };
        if self.geom_saved.is_none() {
            self.geom_saved = settings.window;
        }
        if self.geom_saved == Some(g) {
            self.geom_changed = None;
            return;
        }
        match self.geom_changed {
            Some((last, at)) if last == g => {
                if at.elapsed() > Duration::from_millis(700) {
                    self.geom_saved = Some(g);
                    self.geom_changed = None;
                    settings.window = Some(g);
                    self.send(HubCmd::Settings(settings.clone()));
                } else {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
            }
            _ => {
                self.geom_changed = Some((g, std::time::Instant::now()));
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
    }
}

fn mode_label(m: LatencyMode) -> (&'static str, &'static str) {
    match m {
        LatencyMode::Low => ("Low latency", "Fastest; best on a strong Wi-Fi or USB"),
        LatencyMode::Balanced => ("Balanced", "Smooth on most home Wi-Fi"),
        LatencyMode::Stable => ("Stable", "Extra buffer for weak or busy networks"),
    }
}

impl eframe::App for App {
    /// Transparent, so "Window opacity" can show the desktop through the window.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_dropped_files(&ctx);
        let (mut settings, dark) = {
            let st = self.hub.state.lock().unwrap();
            (st.settings.clone(), st.system_dark)
        };
        theme::set_look(&ctx, &theme::effective(&settings, dark));
        if settings.follow_system {
            ctx.request_repaint_after(std::time::Duration::from_secs(3));
        }
        self.window_chores(&ctx, &mut settings);
        if ctx.input(|i| i.viewport().close_requested())
            && crate::window::close_action(settings.close_to_tray, self.tray_ok.load(Ordering::Relaxed), self.window.quitting.load(Ordering::Relaxed))
                == crate::window::CloseAction::HideToTray
        {
            // Linux (Wayland can't hide windows): let the window close; main keeps the app in
            // the tray and opens a new window on request. Windows: just hide it in place.
            self.window.hide();
            #[cfg(windows)]
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        self.update_popup(&ctx);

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
                hotkeys_error: s.hotkeys_error.clone(),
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

        let want_mini = self.hub.state.lock().unwrap().mini;
        if want_mini != self.mini {
            self.set_mini(&ctx, want_mini);
        }

        #[cfg(not(windows))]
        {
            crate::chrome::title_bar(ui, &snap.pc_name);
            crate::chrome::resize_edges(&ctx);
            crate::chrome::window_border(&ctx);
        }

        if self.mini {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(theme::bg()).inner_margin(Margin::symmetric(16, 12)))
                .show(ui, |ui| self.mini_player(ui, &snap));
            if snap.phones.iter().any(|(_, p)| p.streaming) {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            return;
        }

        egui::Panel::left("nav")
            .exact_size(220.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(sidebar()).inner_margin(Margin::same(18)))
            .show(ui, |ui| self.sidebar(ui, &snap));

        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::bg()).inner_margin(Margin::symmetric(32, 26))).show(ui, |ui| {
            if let Some((phone, caller)) = &snap.ringing {
                self.call_banner(ui, phone, caller);
            }
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.page {
                Page::Home => self.home(ui, &snap, &settings),
                Page::Phones => self.phones_page(ui, &snap),
                Page::Alerts => self.alerts_page(ui, &snap),
                Page::Appearance => self.appearance_page(ui, settings.clone()),
                Page::Settings => self.settings_page(ui, &snap, settings.clone()),
                Page::About => self.about_page(ui),
                Page::Clipboard => {
                    let clips = self.hub.state.lock().unwrap().clips.clone();
                    let tx = self.hub.cmds.clone();
                    let mut s2 = settings.clone();
                    let tx2 = tx.clone();
                    self.clip_page.show(
                        ui,
                        &clips,
                        settings.clipboard_sync,
                        |c| {
                            let _ = tx.send(c);
                        },
                        || {
                            s2.clipboard_sync = true;
                            let _ = tx2.send(HubCmd::Settings(s2.clone()));
                        },
                    );
                }
            });
        });

        if let Some(p) = &snap.pairing {
            egui::Modal::new(egui::Id::unique("pairing")).backdrop_color(Color32::from_black_alpha(170)).show(&ctx, |ui| {
                ui.set_width(380.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    icons::icon(ui, Icon::Phone, 44.0, accent2());
                    ui.label(RichText::new("Pair new phone?").font(crate::text::semibold(22.0)));
                    ui.label(RichText::new(format!("{} wants to play its audio on this PC.", p.name)).color(muted()));
                    ui.add_space(10.0);
                    egui::Frame::new().fill(surface_hi()).corner_radius(14).inner_margin(Margin::symmetric(22, 12)).show(ui, |ui| {
                        let spaced: String = p.code.chars().enumerate().flat_map(|(i, c)| if i == 3 { vec![' ', c] } else { vec![c] }).collect();
                        ui.label(RichText::new(spaced).size(38.0).monospace().strong().color(text()));
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("Approve only if your phone shows the same code.").small().color(muted()));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let w = (ui.available_width() - 10.0) / 2.0;
                        if ui.add_sized([w, 40.0], egui::Button::new("Not now")).clicked() {
                            self.send(HubCmd::Reject(p.fp));
                        }
                        if ui.add_sized([w, 40.0], egui::Button::new(RichText::new("Approve").strong().color(on_accent())).fill(accent())).clicked() {
                            self.send(HubCmd::Approve(p.fp, p.name.clone()));
                        }
                    });
                });
            });
        }

        // Keep meters and pulses moving while something is live.
        let live = snap.phones.iter().any(|(_, p)| p.streaming) || snap.phones.is_empty() || snap.ringing.is_some();
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        if live && !minimized {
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
    hotkeys_error: Option<String>,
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
            let size = crate::appicon::prefs().size.clamp(20.0, 56.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
            let px = (size * ui.ctx().pixels_per_point()).round() as u32;
            if self.logo_for != (crate::appicon::version(), px) {
                self.logo = None;
                self.logo_for = (crate::appicon::version(), px);
            }
            let logo = self.logo.get_or_insert_with(|| {
                let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &theme::icon_rgba(px));
                ui.ctx().load_texture("app-logo", img, egui::TextureOptions::LINEAR)
            });
            ui.painter().image(logo.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            ui.label(RichText::new("HeadsetBridge").size(16.0).strong());
        });
        ui.add_space(22.0);
        let alerts = if snap.notes.is_empty() { "Alerts".to_string() } else { format!("Alerts  ·  {}", snap.notes.len()) };
        for (page, icon, label) in [
            (Page::Home, Icon::Home, "Home"),
            (Page::Phones, Icon::Phone, "Phones"),
            (Page::Alerts, Icon::Bell, alerts.as_str()),
            (Page::Appearance, Icon::Palette, "Appearance"),
            (Page::Clipboard, Icon::Clipboard, "Clipboard"),
            (Page::Settings, Icon::Gear, "Settings"),
            (Page::About, Icon::Info, "About"),
        ] {
            if nav_item(ui, icon, label, self.page == page) {
                self.page = page;
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(2.0);
            let mini = egui::Button::new(RichText::new("Mini player").color(muted()))
                .fill(theme::surface())
                .corner_radius(10.0)
                .min_size(Vec2::new(ui.available_width(), 30.0));
            if ui.add(mini).on_hover_text("A small window with just the controls").clicked() {
                self.hub.state.lock().unwrap().mini = true;
            }
            ui.add_space(8.0);
            let busy = snap.ringing.is_some() || snap.phones.iter().any(|(_, p)| (p.streaming && !p.muted) || p.receiving_pc);
            let stop = egui::Button::new(RichText::new("Stop everything").color(if busy { Color32::WHITE } else { muted() }))
                .fill(if busy { DANGER } else { theme::surface() })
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
            match &*self.update.lock().unwrap() {
                Upd::Available(r) => status_line(ui, accent(), &format!("Update {} available", r.version)),
                Upd::Ready(v) => status_line(ui, accent(), &format!("Update {v} ready · restart")),
                _ => {}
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
        ui.label(
            RichText::new(if online.is_empty() {
                "Waiting for your phone"
            } else if streaming {
                "Now playing"
            } else {
                "Connected"
            })
            .font(crate::text::semibold(26.0)),
        );
        ui.label(
            RichText::new(if online.is_empty() {
                "Open HeadsetBridge on your phone. Its sound, notifications and calls come here."
            } else if streaming {
                "Phone audio is playing through this PC's output."
            } else {
                "Tap the big button on the phone to stream its sound here."
            })
            .color(muted()),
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
        self.transfers_card(ui);
        if let Some(np) = &snap.pc_now_playing {
            self.pc_card(ui, snap, np);
            ui.add_space(12.0);
        }
        let idle: Vec<_> = snap.phones.iter().filter(|(_, p)| !p.online && !p.streaming).collect();
        if !idle.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Recently connected").color(muted()));
            for (_, v) in idle {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        avatar(ui, &v.name, 30.0, false);
                        ui.label(RichText::new(&v.name).strong());
                        chip(ui, "Offline", muted());
                        if let Some((pct, _)) = v.battery {
                            chip(ui, &format!("last seen at {pct}%"), muted());
                        }
                    });
                });
            }
        }
        if settings.pause_pc_media && !snap.media_control {
            ui.add_space(8.0);
            ui.label(RichText::new("Auto-pause is unavailable: this PC's media players can't be reached.").small().color(muted()));
        }
    }

    /// What this PC is playing, with buttons (they also work from the phone).
    fn pc_card(&mut self, ui: &mut egui::Ui, snap: &Snapshot, np: &NowPlaying) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                theme::accent_fill(ui.painter(), rect, theme::radius() as f32 * 0.8 + 2.0);
                icons::paint(ui.painter(), rect.shrink(9.0), Icon::Monitor, on_accent());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(format!("This PC · {}", snap.pc_name)).small().color(muted()));
                    ui.label(RichText::new(if np.title.is_empty() { np.app.as_str() } else { np.title.as_str() }).size(16.0).strong());
                    let sub = [np.artist.as_str(), np.app.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    ui.label(RichText::new(sub).small().color(muted()));
                });
            });
        });
    }

    fn call_banner(&mut self, ui: &mut egui::Ui, phone: &str, caller: &str) {
        let t = ui.input(|i| i.time) as f32;
        let pulse = 0.5 + 0.5 * (t * 4.0).sin();
        egui::Frame::new()
            .fill(theme::mix(OK.gamma_multiply(0.18), OK.gamma_multiply(0.3), pulse))
            .corner_radius(16)
            .stroke(Stroke::new(1.0, OK))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icons::icon(ui, Icon::Call, 30.0, OK);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(RichText::new(if caller.is_empty() { "Incoming call" } else { caller }).size(17.0).strong());
                        ui.label(RichText::new(format!("Ringing on {phone} · answer on the phone")).small().color(muted()));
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
            ui.label(RichText::new("Alerts").font(crate::text::semibold(26.0)));
            ui.add_space(16.0);
            for (h, name) in [(false, "New"), (true, "History")] {
                let sel = self.alerts_history == h;
                let b = egui::Button::new(RichText::new(name).color(if sel { on_accent() } else { text() })).fill(if sel { accent() } else { surface_hi() });
                if ui.add(b).clicked() {
                    self.alerts_history = h;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.alerts_history && !snap.notes.is_empty() && ui.button("Clear all").on_hover_text("Clears them here and on the phones").clicked() {
                    self.send(HubCmd::ClearNotes);
                }
                if self.alerts_history && ui.button("Delete history").clicked() {
                    self.send(HubCmd::ClearHistory);
                }
            });
        });
        if self.alerts_history {
            return self.history_list(ui);
        }
        ui.label(RichText::new("Notifications and calls from your phones. Clear one here and it's cleared on the phone too.").color(muted()));
        ui.add_space(14.0);
        if snap.notes.is_empty() {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    icons::icon(ui, Icon::Bell, 40.0, muted());
                    ui.label(RichText::new("Nothing new").size(16.0).strong());
                    ui.label(RichText::new("On the phone, allow notification access in HeadsetBridge → Settings.").small().color(muted()));
                });
            });
        }
        let features: HashMap<Fingerprint, u32> = snap.phones.iter().map(|(fp, v)| (*fp, v.features)).collect();
        for n in &snap.notes {
            let modern = features.get(&n.fp).is_some_and(|f| *f >= 1);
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
                            ui.label(RichText::new(format!("· {} · {}", n.phone, ago(n.at))).small().color(muted()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let tip = if modern { "Clear here and on the phone" } else { "Clear here (update the phone app to clear it there too)" };
                                if !n.call && ui.small_button("Clear").on_hover_text(tip).clicked() {
                                    self.send(HubCmd::DismissNote(n.fp, n.id.clone()));
                                }
                            });
                        });
                        note_body(ui, &n.title, RichText::new(&n.title).strong());
                        if !n.text.is_empty() {
                            note_body(ui, &n.text, RichText::new(&n.text).color(theme::mix(muted(), text(), 0.5)));
                        }
                        if n.can_reply && modern {
                            let key = (n.fp, n.id.clone());
                            let draft = self.replies.entry(key.clone()).or_default();
                            let mut send = false;
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                let r = ui.add(egui::TextEdit::singleline(draft).hint_text("Reply…").desired_width((ui.available_width() - 70.0).max(120.0)));
                                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    send = true;
                                }
                                if ui.add_enabled(!draft.trim().is_empty(), egui::Button::new("Send")).clicked() {
                                    send = true;
                                }
                            });
                            if send && !draft.trim().is_empty() {
                                let text = std::mem::take(draft);
                                self.send(HubCmd::ReplyNote(key.0, key.1, text));
                            }
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    /// Saved notifications with a search box.
    fn history_list(&mut self, ui: &mut egui::Ui) {
        let days = self.hub.state.lock().unwrap().settings.history_days;
        ui.label(
            RichText::new(if days == 0 {
                "History is off (Settings → Notifications).".to_string()
            } else {
                format!("The last {days} days of notifications, on this PC only.")
            })
            .color(muted()),
        );
        ui.add_space(8.0);
        ui.add(egui::TextEdit::singleline(&mut self.history_query).hint_text("Search apps, names and messages").desired_width(f32::INFINITY));
        ui.add_space(10.0);
        let items: Vec<crate::notes::Past> = self.hub.state.lock().unwrap().history.search(&self.history_query).into_iter().take(300).cloned().collect();
        if items.is_empty() {
            ui.label(RichText::new("Nothing found.").color(muted()));
        }
        for p in items {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.app).small().strong().color(if p.call { OK } else { accent() }));
                    let when = chrono::DateTime::from_timestamp(p.at, 0)
                        .map(|t| t.with_timezone(&chrono::Local).format("%a %d %b · %H:%M").to_string())
                        .unwrap_or_default();
                    ui.label(RichText::new(format!("· {} · {when}", p.phone)).small().color(muted()));
                });
                note_body(ui, &p.title, RichText::new(&p.title).strong());
                if !p.text.is_empty() {
                    note_body(ui, &p.text, RichText::new(&p.text).color(theme::mix(muted(), text(), 0.5)));
                }
            });
            ui.add_space(6.0);
        }
    }

    fn empty_state(&self, ui: &mut egui::Ui, snap: &Snapshot) {
        // Side by side on a wide window (no scrolling), stacked on a narrow one.
        if ui.available_width() >= 700.0 {
            ui.columns(2, |cols| {
                self.waiting_card(&mut cols[0], snap);
                self.addresses_card(&mut cols[1], snap);
            });
        } else {
            self.waiting_card(ui, snap);
            ui.add_space(12.0);
            self.addresses_card(ui, snap);
        }
        #[cfg(windows)]
        {
            ui.add_space(12.0);
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Phone can't find this PC?").strong());
                ui.label(
                    RichText::new("Windows Firewall may be blocking it. Allow HeadsetBridge on Private networks, and set your Wi-Fi to Private (not Public).")
                        .small()
                        .color(muted()),
                );
                ui.horizontal(|ui| {
                    if ui.button("Firewall: allowed apps").on_hover_text("Tick HeadsetBridge under Private").clicked() {
                        let _ = std::process::Command::new("control.exe").args(["/name", "Microsoft.WindowsFirewall", "/page", "pageConfigureApps"]).spawn();
                    }
                    if ui.button("Wi-Fi: make Private").on_hover_text("Open the network profile setting").clicked() {
                        let _ = std::process::Command::new("explorer.exe").arg("ms-settings:network-status").spawn();
                    }
                });
            });
        }
    }

    /// The radar and the three steps.
    fn waiting_card(&self, ui: &mut egui::Ui, snap: &Snapshot) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(300.0);
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(160.0, 130.0), Sense::hover());
                let t = ui.input(|i| i.time) as f32;
                let c = rect.center();
                let p = ui.painter();
                for k in 0..3 {
                    let phase = ((t * 0.5 + k as f32 / 3.0) % 1.0).max(0.0);
                    let r = 26.0 + phase * 40.0;
                    let a = ((1.0 - phase) * 120.0) as u8;
                    p.circle_stroke(c, r, Stroke::new(2.0, Color32::from_rgba_unmultiplied(accent().r(), accent().g(), accent().b(), a)));
                }
                theme::accent_fill(p, egui::Rect::from_center_size(c, Vec2::splat(52.0)), 26.0);
                icons::paint(p, egui::Rect::from_center_size(c, Vec2::splat(28.0)), Icon::Phone, on_accent());
                ui.label(RichText::new("Listening for phones").size(17.0).strong());
                ui.label(
                    RichText::new(if snap.discoverable {
                        "Phones on the same Wi-Fi find this PC automatically."
                    } else {
                        "Automatic discovery is off: enter an address on the phone."
                    })
                    .small()
                    .color(muted()),
                );
            });
            ui.add_space(12.0);
            for (n, step) in [
                "Open HeadsetBridge on your phone (same Wi-Fi, hotspot or USB tethering).",
                "Pick this PC in \"Your PCs\", or type one of the addresses on the right.",
                "Approve the code that pops up here. Next time it connects by itself.",
            ]
            .iter()
            .enumerate()
            {
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    theme::accent_fill(ui.painter(), r, 11.0);
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, (n + 1).to_string(), egui::FontId::proportional(12.0), on_accent());
                    ui.add(egui::Label::new(*step).wrap());
                });
            }
        });
    }

    /// Every address a phone can use, each labelled with the kind of network it is.
    fn addresses_card(&self, ui: &mut egui::Ui, snap: &Snapshot) {
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(300.0);
            ui.label(RichText::new("Connect by address").size(17.0).strong());
            ui.label(
                RichText::new(
                    "If your phone does not find this PC by itself, type one of these on the phone. Pick the one that matches how the phone is connected.",
                )
                .small()
                .color(muted()),
            );
            ui.add_space(8.0);
            if self.lan_ips.is_empty() {
                ui.label(RichText::new("No network found. Join Wi-Fi or turn on the phone's hotspot.").color(muted()));
            }
            for nic in &self.lan_ips {
                let text = format!("{}:{}", nic.ip, snap.port);
                egui::Frame::new().fill(theme::surface_hi()).corner_radius(12).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        chip(ui, nic.kind.label(), nic.kind.color());
                        ui.label(RichText::new(&nic.name).small().color(muted())).on_hover_text("Network adapter name");
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&text).monospace().size(17.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Copy").on_hover_text("Copy this address").clicked() {
                                ui.ctx().copy_text(text.clone());
                            }
                        });
                    });
                    ui.label(RichText::new(nic.kind.hint()).small().color(muted()));
                });
                ui.add_space(2.0);
            }
            let shared = self.lan_ips.iter().enumerate().any(|(i, a)| self.lan_ips[i + 1..].iter().any(|b| same_subnet(a.ip, b.ip)));
            if shared {
                ui.add_space(4.0);
                ui.label(RichText::new("These are on the same network, so either one works from a phone on this router.").small().color(muted()));
            }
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
                            chip(ui, "Streaming · silent", muted());
                        } else {
                            chip(ui, "Connected", OK);
                        }
                        if let Some((pct, charging)) = v.battery {
                            let col = if charging {
                                OK
                            } else if pct <= 15 {
                                DANGER
                            } else {
                                muted()
                            };
                            chip(ui, &format!("{pct}%{}", if charging { " · charging" } else { "" }), col);
                        }
                        if let Some(l) = v.last_latency_ms {
                            chip(ui, &format!("≈ {l:.0} ms"), accent2());
                        }
                        if v.streaming {
                            chip(ui, &format!("buffer {} ms", v.buffer_ms), muted());
                        }
                    });
                });
            });
            ui.add_space(10.0);
            if v.streaming {
                let target = if v.muted || v.receiving_pc { 0.0 } else { v.level };
                let m = self.meters.entry(fp).or_insert(0.0);
                *m = if target > *m { target } else { *m * 0.86 + target * 0.14 };
                crate::wave::show(ui, self.hub.state.lock().unwrap().settings.wave_style, *m);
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
                let b = ui.add(egui::Button::new("").min_size(egui::vec2(44.0, 36.0)).fill(if v.muted { WARN.gamma_multiply(0.25) } else { surface_hi() }));
                icons::paint(
                    ui.painter(),
                    egui::Rect::from_center_size(b.rect.center(), Vec2::splat(22.0)),
                    if v.muted { Icon::Muted } else { Icon::Speaker },
                    if v.muted { WARN } else { text() },
                );
                if b.on_hover_text(if v.muted { "Unmute" } else { "Mute" }).clicked() {
                    self.send(HubCmd::SetMute(fp, !v.muted));
                }
                let mut vol = v.volume;
                let r = ui.add_enabled(!v.muted, egui::Slider::new(&mut vol, 0.0..=hb_core::audio::MAX_VOLUME).show_value(false));
                if r.changed() {
                    self.send(HubCmd::SetVolume(fp, vol));
                }
                ui.label(RichText::new(format!("{:.0}%", v.volume * 100.0)).color(muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if v.features >= 1 {
                        let (label, fill) = if v.finding { ("Stop ringing", WARN.gamma_multiply(0.3)) } else { ("Find phone", surface_hi()) };
                        if ui.add(egui::Button::new(label).fill(fill)).on_hover_text("Rings the phone loudly, even on silent").clicked() {
                            self.send(HubCmd::FindPhone(fp, !v.finding));
                        }
                    }
                    if v.features >= 1
                        && ui.add(egui::Button::new("Text…").fill(surface_hi())).on_hover_text("Send a text message (SMS) through this phone").clicked()
                    {
                        self.sms_to = if self.sms_to.as_ref().is_some_and(|(f, _, _)| *f == fp) { None } else { Some((fp, String::new(), String::new())) };
                    }
                    if v.features >= 1 && ui.add(egui::Button::new("Send files…").fill(surface_hi())).on_hover_text("Or drop files on this window").clicked()
                    {
                        self.pick_and_send(fp, v.name.clone());
                    }
                    if v.playing() || v.recording {
                        let (label, fill) = if v.recording { ("● Stop recording", WARN.gamma_multiply(0.3)) } else { ("● Record", surface_hi()) };
                        if ui.add(egui::Button::new(label).fill(fill)).on_hover_text("Saves this phone's sound as a WAV file in Music/HeadsetBridge").clicked()
                        {
                            self.send(HubCmd::Record(fp, !v.recording));
                        }
                    }
                });
            });
            if let Some(path) = v.last_recording.as_ref().filter(|_| !v.recording) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Saved: {}", path.display())).color(muted()).small());
                    if ui.small_button("Open folder").clicked()
                        && let Some(dir) = path.parent()
                    {
                        crate::record::open_folder(dir);
                    }
                });
            }
            if self.sms_to.as_ref().is_some_and(|(f, _, _)| *f == fp) {
                self.sms_composer(ui, fp);
            }
            self.sound_panel(ui, fp);
        });
    }

    /// Write a text message to send through the phone, and how the last ones went.
    fn sms_composer(&mut self, ui: &mut egui::Ui, fp: Fingerprint) {
        let Some((_, mut to, mut text)) = self.sms_to.take() else { return };
        let (to, text) = (&mut to, &mut text);
        let mut sent_now = false;
        ui.add_space(8.0);
        theme::card().fill(surface_hi()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Text message").strong());
            ui.add(egui::TextEdit::singleline(to).hint_text("Phone number, e.g. +964 750 123 4567").desired_width(f32::INFINITY));
            ui.add(egui::TextEdit::multiline(text).hint_text("Message").desired_rows(3).desired_width(f32::INFINITY));
            let ok = valid_number(to) && !text.trim().is_empty();
            ui.horizontal(|ui| {
                if ui.add_enabled(ok, egui::Button::new("Send").fill(accent())).clicked() {
                    let (to, text) = (to.trim().to_string(), text.trim().to_string());
                    let _ = self.hub.cmds.send(HubCmd::SendSms(fp, to, text));
                    sent_now = true;
                }
                ui.label(RichText::new(format!("{} characters · the phone must allow texts from the PC", text.chars().count())).color(muted()).small());
            });
            let sent = self.hub.state.lock().unwrap().sms.clone();
            for m in sent.iter().take(4) {
                let (status, color) = match m.result.as_deref() {
                    None => ("sending…".to_string(), muted()),
                    Some("") => ("sent".to_string(), OK),
                    Some(e) => (e.to_string(), WARN),
                };
                let preview: String = m.text.chars().take(40).collect();
                ui.label(RichText::new(format!("To {} · \"{preview}\" · {status}", m.to)).color(color).small());
            }
        });
        if sent_now {
            text.clear();
        }
        self.sms_to = Some((fp, std::mem::take(to), std::mem::take(text)));
    }

    /// Switches between the full window and the mini player.
    fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        use egui::ViewportCommand as V;
        self.mini = on;
        if on {
            self.before_mini = ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()));
            ctx.send_viewport_cmd(V::Maximized(false));
            // The full window's minimum size would stop it from getting this small.
            ctx.send_viewport_cmd(V::MinInnerSize(Vec2::new(360.0, 170.0)));
            ctx.send_viewport_cmd(V::InnerSize(Vec2::new(440.0, 196.0)));
            ctx.send_viewport_cmd(V::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        } else {
            ctx.send_viewport_cmd(V::WindowLevel(egui::WindowLevel::Normal));
            ctx.send_viewport_cmd(V::MinInnerSize(Vec2::new(MIN_SIZE.0, MIN_SIZE.1)));
            if let Some(size) = self.before_mini.take() {
                ctx.send_viewport_cmd(V::InnerSize(size));
            }
        }
    }

    /// The mini player: the playing (or first) phone with its essential controls.
    fn mini_player(&mut self, ui: &mut egui::Ui, snap: &Snapshot) {
        let phone = snap.phones.iter().filter(|(_, p)| p.online || p.streaming).min_by_key(|(_, p)| (!p.playing(), p.name.clone()));
        ui.horizontal(|ui| {
            match phone {
                Some((_, v)) => {
                    avatar(ui, &v.name, 30.0, v.playing());
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let title = v.now_playing.as_ref().map(|np| if np.title.is_empty() { np.app.clone() } else { np.title.clone() });
                        ui.label(RichText::new(title.unwrap_or_else(|| v.name.clone())).strong());
                        let sub = match &v.now_playing {
                            Some(np) if !np.artist.is_empty() => format!("{} · {}", np.artist, v.name),
                            _ => {
                                if v.playing() {
                                    format!("{} · playing", v.name)
                                } else {
                                    v.name.clone()
                                }
                            }
                        };
                        ui.label(RichText::new(sub).small().color(muted()));
                    });
                }
                None => {
                    ui.label(RichText::new("Waiting for your phone").color(muted()));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("⤢ Full").on_hover_text("Back to the full window").clicked() {
                    self.hub.state.lock().unwrap().mini = false;
                }
            });
        });
        let Some((fp, v)) = phone else { return };
        let fp = *fp;
        ui.add_space(6.0);
        // A thin live level bar instead of the big animation.
        let target = if v.muted || v.receiving_pc || !v.streaming { 0.0 } else { v.level };
        let m = self.meters.entry(fp).or_insert(0.0);
        *m = if target > *m { target } else { *m * 0.86 + target * 0.14 };
        let level = *m;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
        ui.painter().rect_filled(rect, 2.0, surface_hi());
        let mut fill = rect;
        fill.set_width(rect.width() * level.clamp(0.0, 1.0));
        ui.painter().rect_filled(fill, 2.0, accent());
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Prev, false).on_hover_text("Previous").clicked() {
                self.send(HubCmd::PhoneMedia(fp, MediaCmd::Previous));
            }
            let playing = v.now_playing.as_ref().map(|n| n.playing).unwrap_or(v.playing());
            if icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, true).on_hover_text("Play / pause").clicked() {
                self.send(HubCmd::PhoneMedia(fp, MediaCmd::PlayPause));
            }
            if icon_button(ui, Icon::Next, false).on_hover_text("Next").clicked() {
                self.send(HubCmd::PhoneMedia(fp, MediaCmd::Next));
            }
            ui.add_space(8.0);
            if icon_button(ui, if v.muted { Icon::Muted } else { Icon::Speaker }, v.muted).on_hover_text(if v.muted { "Unmute" } else { "Mute" }).clicked() {
                self.send(HubCmd::SetMute(fp, !v.muted));
            }
            let mut vol = v.volume;
            ui.spacing_mut().slider_width = (ui.available_width() - 50.0).max(60.0);
            if ui.add_enabled(!v.muted, egui::Slider::new(&mut vol, 0.0..=hb_core::audio::MAX_VOLUME).show_value(false)).changed() {
                self.send(HubCmd::SetVolume(fp, vol));
            }
            ui.label(RichText::new(format!("{:.0}%", v.volume * 100.0)).small().color(muted()));
        });
    }

    /// Opens the file dialog off the UI thread and sends what was chosen to the phone.
    fn pick_and_send(&self, fp: Fingerprint, phone: String) {
        let cmds = self.hub.cmds.clone();
        std::thread::spawn(move || {
            if let Some(paths) = crate::pick::files(&format!("Send files to {phone}")) {
                let _ = cmds.send(HubCmd::SendFiles(fp, paths));
            }
        });
    }

    /// Files dropped on the window go to the phone: the playing one, else the first.
    fn take_dropped_files(&self, ctx: &egui::Context) {
        let paths: Vec<std::path::PathBuf> =
            ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !paths.is_empty() {
            self.hub.send_files_to_best_phone(paths);
        }
    }

    /// File transfers in progress and recent ones.
    fn transfers_card(&mut self, ui: &mut egui::Ui) {
        use crate::transfer::{Status, human};
        let list = self.hub.state.lock().unwrap().transfers.clone();
        if list.is_empty() {
            return;
        }
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Files").font(crate::text::semibold(17.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Clear").clicked() {
                        self.hub.state.lock().unwrap().transfers.retain(|t| t.status == Status::Active);
                    }
                    if ui.small_button("Open received").clicked() {
                        crate::record::open_folder(&crate::transfer::inbox_dir());
                    }
                });
            });
            ui.add_space(6.0);
            for t in list.iter().take(8) {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if t.incoming { "↓" } else { "↑" }).color(accent2()));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&t.name).strong());
                        let dir = if t.incoming { format!("from {}", t.phone) } else { format!("to {}", t.phone) };
                        let (text, color) = match &t.status {
                            Status::Active => (format!("{dir} · {} of {}", human(t.done), human(t.size)), muted()),
                            Status::Saved(_) => (format!("{dir} · {} · saved", human(t.size)), OK),
                            Status::Sent => (format!("{dir} · {} · sent", human(t.size)), OK),
                            Status::Failed(r) => (format!("{dir} · {r}"), WARN),
                        };
                        ui.label(RichText::new(text).color(color).small());
                        if t.status == Status::Active && t.size > 0 {
                            ui.add(egui::ProgressBar::new(t.done as f32 / t.size as f32).desired_height(4.0));
                        }
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &t.status {
                        Status::Active => {
                            if ui.small_button("Cancel").clicked() {
                                self.send(HubCmd::CancelTransfer(t.id));
                            }
                        }
                        Status::Saved(path) => {
                            if ui.small_button("Show").clicked()
                                && let Some(d) = path.parent()
                            {
                                crate::record::open_folder(d);
                            }
                        }
                        _ => {}
                    });
                });
                ui.add_space(4.0);
            }
        });
        ui.add_space(12.0);
    }

    /// Per-phone equalizer, normalizer and output device.
    fn sound_panel(&mut self, ui: &mut egui::Ui, fp: Fingerprint) {
        let hex = fp.to_hex();
        let mut settings = self.hub.state.lock().unwrap().settings.clone();
        let before = settings.sound_per_phone.get(&hex).cloned().unwrap_or_default();
        let mut s = before.clone();
        let summary = {
            let mut parts = Vec::new();
            if s.eq_on {
                parts.push(format!("EQ {}", s.preset));
            }
            if s.normalize {
                parts.push("normalizer".into());
            }
            if !s.output.is_empty() {
                parts.push(self.outputs.iter().find(|o| o.0 == s.output).map(|o| o.1.clone()).unwrap_or_else(|| s.output.clone()));
            }
            if parts.is_empty() { "Sound: default".to_string() } else { format!("Sound: {}", parts.join(" · ")) }
        };
        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new(summary).color(muted())).id_salt(("sound", &hex)).default_open(before.eq_on || before.normalize).show(
            ui,
            |ui| {
                toggle_row(ui, &mut s.eq_on, "Equalizer", "Shape the phone's sound: more bass, clearer voices…");
                if s.eq_on {
                    ui.horizontal_wrapped(|ui| {
                        for (name, gains) in crate::dsp::PRESETS {
                            let sel = s.preset == name;
                            let b = egui::Button::new(RichText::new(name).color(if sel { on_accent() } else { text() })).fill(if sel {
                                accent()
                            } else {
                                surface_hi()
                            });
                            if ui.add(b).clicked() {
                                s.preset = name.into();
                                s.gains = gains;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for (i, f) in crate::dsp::BANDS.iter().enumerate() {
                            ui.vertical(|ui| {
                                ui.spacing_mut().slider_width = 110.0;
                                let r = ui.add(
                                    egui::Slider::new(&mut s.gains[i], -crate::dsp::MAX_DB..=crate::dsp::MAX_DB)
                                        .vertical()
                                        .step_by(0.5)
                                        .show_value(false)
                                        .trailing_fill(true),
                                );
                                if r.changed() {
                                    s.preset = "Custom".into();
                                }
                                let label = if *f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") };
                                ui.label(RichText::new(label).small().color(muted()));
                                ui.label(RichText::new(format!("{:+.0}", s.gains[i])).small());
                            });
                        }
                    });
                }
                toggle_row(ui, &mut s.normalize, "Volume normalizer", "Evens out quiet and loud apps and videos, so you don't keep adjusting.");
                ui.horizontal(|ui| {
                    ui.label("Play on");
                    let current = if s.output.is_empty() {
                        "System default".to_string()
                    } else {
                        self.outputs.iter().find(|o| o.0 == s.output).map(|o| o.1.clone()).unwrap_or_else(|| s.output.clone())
                    };
                    egui::ComboBox::from_id_salt(("out", &hex)).selected_text(current).width(280.0).show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.output, String::new(), "System default");
                        for (name, desc) in &self.outputs {
                            ui.selectable_value(&mut s.output, name.clone(), desc);
                        }
                    });
                    if ui.small_button("Refresh").clicked() {
                        self.outputs = crate::player::outputs();
                    }
                });
            },
        );
        if s != before {
            settings.sound_per_phone.insert(hex, s);
            self.send(HubCmd::Settings(settings));
        }
    }

    /// The phone's media player, with previous / play-pause / next.
    fn media_row(&mut self, ui: &mut egui::Ui, fp: Fingerprint, np: &NowPlaying) {
        egui::Frame::new().fill(surface_hi()).corner_radius(12).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(if np.title.is_empty() { np.app.as_str() } else { np.title.as_str() }).strong());
                    let sub = [np.artist.as_str(), np.app.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" · ");
                    ui.label(RichText::new(sub).small().color(muted()));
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
        ui.label(RichText::new("Phones").font(crate::text::semibold(26.0)));
        ui.label(RichText::new("Phones you approved can connect without asking again.").color(muted()));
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
                        ui.label(RichText::new(format!("ID {}", &fp.to_hex()[..16])).small().monospace().color(muted()));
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
                            _ => chip(ui, "Offline", muted()),
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }
    }

    fn appearance_page(&mut self, ui: &mut egui::Ui, mut s: Settings) {
        let before = format!("{s:?}");
        ui.label(RichText::new("Appearance").font(crate::text::semibold(26.0)));
        ui.label(RichText::new("Pick a theme, then make it yours. Changes apply instantly.").color(muted()));
        ui.add_space(14.0);
        self.icon_section(ui);

        section(ui, "Text and size", |ui| {
            ui.label(RichText::new("Font").strong());
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                for name in crate::text::font_choices() {
                    let sel = s.ui_font == name;
                    let b =
                        egui::Button::new(RichText::new(name).color(if sel { on_accent() } else { text() })).fill(if sel { accent() } else { surface_hi() });
                    if ui.add(b).clicked() {
                        s.ui_font = name.to_string();
                    }
                }
            });
            ui.add_space(6.0);
            if let Some(v) = size_slider(ui, s.ui_scale) {
                s.ui_scale = v;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Shortcuts: Ctrl + bigger · Ctrl − smaller · Ctrl 0 reset").small().color(muted()));
                if (s.ui_scale - 1.0).abs() > 0.001 && ui.small_button("Reset size").clicked() {
                    s.ui_scale = 1.0;
                }
            });
        });

        section(ui, "Live sound animation", |ui| {
            ui.label(RichText::new("Shown on a phone's card while it plays.").small().color(muted()));
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (style, name) in crate::wave::ALL {
                    let sel = s.wave_style == style;
                    let b =
                        egui::Button::new(RichText::new(name).color(if sel { on_accent() } else { text() })).fill(if sel { accent() } else { surface_hi() });
                    if ui.add(b).clicked() {
                        s.wave_style = style;
                    }
                }
            });
            ui.add_space(6.0);
            // A made-up level that rises and falls, so every style can be judged.
            let t = ui.input(|i| i.time) as f32;
            crate::wave::show(ui, s.wave_style, 0.55 + 0.4 * (t * 1.7).sin());
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        });

        section(ui, "Light and dark", |ui| {
            toggle_row(ui, &mut s.follow_system, "Follow the system", "Use one theme while your desktop is light and another while it is dark.");
            if s.follow_system {
                let names: Vec<String> = theme::PRESETS.iter().map(|p| p.0.to_string()).chain(s.custom_themes.iter().map(|l| l.preset.clone())).collect();
                for (label, slot) in [("Light", &mut s.light_theme), ("Dark", &mut s.dark_theme)] {
                    ui.horizontal(|ui| {
                        ui.add_sized([60.0, 20.0], egui::Label::new(label));
                        egui::ComboBox::from_id_salt(("follow", label)).selected_text(slot.as_str()).show_ui(ui, |ui| {
                            for n in &names {
                                ui.selectable_value(slot, n.clone(), n);
                            }
                        });
                    });
                }
                ui.label(RichText::new("Edits below change the theme in use only while this is off.").small().color(muted()));
            }
        });
        section(ui, "Colors and shape", |ui| look_editor(ui, &mut s.look, &mut s.custom_themes));
        if format!("{s:?}") != before {
            self.send(HubCmd::Settings(s));
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, snap: &Snapshot, mut s: Settings) {
        let before = format!("{s:?}");
        ui.label(RichText::new("Settings").font(crate::text::semibold(26.0)));
        ui.add_space(12.0);

        section(ui, "This PC", |ui| {
            let system = crate::receiver::system_pc_name();
            ui.label(RichText::new("Name shown on phones").strong());
            ui.label(RichText::new(format!("Leave empty to use this computer's name ({system}).")).small().color(muted()));
            ui.add_space(4.0);
            let edit = self.name_edit.get_or_insert_with(|| s.pc_name.clone());
            let mut save = false;
            ui.horizontal(|ui| {
                let field = ui.add(egui::TextEdit::singleline(edit).hint_text(system.as_str()).char_limit(40).desired_width(220.0));
                save |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let changed = edit.trim() != s.pc_name.trim();
                if ui.add_enabled(changed, egui::Button::new(RichText::new("Save").color(on_accent())).fill(accent())).clicked() {
                    save = true;
                }
                if !s.pc_name.is_empty() && ui.button("Use computer name").clicked() {
                    edit.clear();
                    save = true;
                }
            });
            if save {
                s.pc_name = edit.trim().to_string();
                *edit = s.pc_name.clone();
            }
            ui.label(RichText::new("Phones see the new name right away. To hide this PC from phones that aren't paired, turn off \"Let phones find this PC automatically\" further down.").small().color(muted()));
        });

        section(ui, "Sound", |ui| {
            ui.label(RichText::new("Latency mode").strong());
            ui.label(RichText::new("Applies the next time a phone starts streaming.").small().color(muted()));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for m in [LatencyMode::Low, LatencyMode::Balanced, LatencyMode::Stable] {
                    let (name, help) = mode_label(m);
                    let sel = s.latency_mode == m;
                    let b =
                        egui::Button::new(RichText::new(name).color(if sel { on_accent() } else { text() })).fill(if sel { accent() } else { surface_hi() });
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
                if snap.media_control {
                    "Music and videos on this PC pause, then resume 3 s after the phone goes quiet."
                } else {
                    "Unavailable: this PC's media players can't be reached."
                },
            );
            toggle_row(
                ui,
                &mut s.pause_phone_when_pc_plays,
                "Pause phone media while the PC plays",
                "When you start something on this PC, the phone's music or video pauses.",
            );
        });

        section(ui, "Notifications & calls", |ui| {
            toggle_row(ui, &mut s.notify_desktop, "Show phone notifications on this PC", "Messages and calls appear as desktop notifications.");
            toggle_row(ui, &mut s.notify_sound, "Chime in the headset", "A soft two-note chime for each new notification.");
            toggle_row(ui, &mut s.ring_on_calls, "Ring in the headset for calls", "Rings until you answer or decline on the phone (at most 45 s).");
            percent_slider(ui, &mut s.alert_volume, 0.0..=1.0, "Alert loudness", "How loud the chime and the call ring are in the headset.");
            let mut lb = s.low_battery_warn as f32;
            if percentless_slider(
                ui,
                &mut lb,
                0.0..=50.0,
                "Warn when a phone's battery is at",
                &if s.low_battery_warn == 0 { "off".to_string() } else { format!("{}%", s.low_battery_warn) },
            ) {
                s.low_battery_warn = (lb / 5.0).round() as u8 * 5;
            }
            toggle_row(ui, &mut s.notify_persistent, "Keep notifications on screen", "They stay until you close them, instead of fading after a few seconds.");
            toggle_row(ui, &mut s.quiet_hours, "Quiet hours", "No popups or chimes during these hours. Alerts still collect in the list.");
            if s.quiet_hours {
                ui.horizontal(|ui| {
                    ui.label("From");
                    time_picker(ui, "q-start", &mut s.quiet_start);
                    ui.label("to");
                    time_picker(ui, "q-end", &mut s.quiet_end);
                });
                toggle_row(ui, &mut s.quiet_allow_calls, "Let calls ring during quiet hours", "");
            }
            ui.add_space(6.0);
            ui.label(RichText::new("History").strong());
            let mut days = s.history_days as f32;
            if percentless_slider(
                ui,
                &mut days,
                0.0..=90.0,
                "Keep notifications for",
                &if s.history_days == 0 { "off".to_string() } else { format!("{} days", s.history_days) },
            ) {
                s.history_days = days.round() as u32;
            }
            let apps: Vec<String> = self.hub.state.lock().unwrap().seen_apps.iter().cloned().collect();
            if !apps.is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Apps shown on this PC").strong());
                ui.label(RichText::new("Turn an app off to keep its notifications on the phone only. Calls always come through.").small().color(muted()));
                ui.horizontal_wrapped(|ui| {
                    for app in apps {
                        let mut on = !s.blocked_apps.iter().any(|a| a.eq_ignore_ascii_case(&app));
                        if ui.checkbox(&mut on, &app).changed() {
                            s.blocked_apps.retain(|a| !a.eq_ignore_ascii_case(&app));
                            if !on {
                                s.blocked_apps.push(app);
                            }
                        }
                    }
                });
            }
        });

        section(ui, "Phone media", |ui| {
            toggle_row(
                ui,
                &mut s.media_keys,
                "Keyboard media keys control the phone",
                "Play/pause, next and previous keys (and the desktop's media controls) work the phone's player while it plays.",
            );
            toggle_row(
                ui,
                &mut s.global_hotkeys,
                "Shortcuts everywhere",
                "Ctrl+Alt+M mute · P play/pause · ←/→ previous/next · ↑/↓ louder/quieter · H open. Your desktop may ask to allow them, and lets you change the keys.",
            );
            if let Some(e) = &snap.hotkeys_error {
                ui.label(RichText::new(format!("Shortcuts: {e}")).color(WARN).small());
            }
        });

        section(ui, "Backup", |ui| {
            ui.label(
                RichText::new(
                    "One file with your settings, own themes, paired phones and this PC's identity (phones stay paired after a reinstall). Keep it private.",
                )
                .small()
                .color(muted()),
            );
            backup_buttons(ui);
        });

        section(ui, "Extras", |ui| {
            toggle_row(ui, &mut s.accept_files, "Accept files from phones", "Files shared to HeadsetBridge on the phone are saved in Downloads/HeadsetBridge.");
            toggle_row(
                ui,
                &mut s.clipboard_sync,
                "Clipboard sync",
                "Text you copy on this PC can be pasted on the phone, and text copied on the phone (with HeadsetBridge open) here.",
            );
        });

        section(ui, "PC sound to phones", |ui| {
            toggle_row(
                ui,
                &mut s.mute_pc_while_sending,
                "Silence this PC while a phone plays its sound",
                "The PC's speakers or headset go quiet; restored when sharing stops or the app quits.",
            );
            toggle_row(
                ui,
                &mut s.share_pc_on_connect,
                "Send PC sound automatically when a phone connects",
                "Off: PC sound stays off after connecting until you turn it on from the phone card, tray or phone.",
            );
        });

        section(ui, "New phones", |ui| {
            percent_slider(
                ui,
                &mut s.default_volume,
                0.0..=hb_core::audio::MAX_VOLUME,
                "Starting volume",
                "The volume a phone gets on this PC the first time it plays.",
            );
        });

        section(ui, "Startup", |ui| {
            let mut auto = self.autostart;
            toggle_row(ui, &mut auto, "Start at login", "Runs quietly in the background, ready for your phone.");
            if auto != self.autostart
                && let (Some(dir), Ok(exe)) = (crate::autostart::autostart_dir(), std::env::current_exe())
                && crate::autostart::set_enabled(&dir, &exe, auto).is_ok()
            {
                self.autostart = auto;
            }
            let tray = self.tray_ok.load(Ordering::Relaxed);
            toggle_row(
                ui,
                &mut s.close_to_tray,
                "Keep running when the window is closed",
                if tray {
                    "When on, the X hides HeadsetBridge to the tray (gone from the taskbar). Right-click the tray icon for all controls. When off, the X quits."
                } else {
                    "No tray available here: closing quits the app."
                },
            );
        });

        section(ui, "Updates", |ui| {
            let upd = self.update.lock().unwrap().clone();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("HeadsetBridge {}", crate::update::CURRENT)).strong());
                    let (line, col) = match &upd {
                        Upd::Idle => ("Not checked yet".to_string(), muted()),
                        Upd::Checking => ("Checking GitHub…".to_string(), muted()),
                        Upd::UpToDate => ("You have the latest version".to_string(), OK),
                        Upd::Available(r) => (format!("Version {} is available", r.version), accent()),
                        Upd::Downloading(v) => (format!("Downloading and verifying {v}…"), muted()),
                        Upd::Ready(v) => (format!("Version {v} is ready. Restart to update."), OK),
                        Upd::Failed(e) => (e.clone(), DANGER),
                    };
                    ui.label(RichText::new(line).small().color(col));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &upd {
                    Upd::Available(r) => {
                        if ui.add(egui::Button::new(RichText::new("Download").color(on_accent())).fill(accent())).clicked() {
                            self.run_update(Some(r.clone()));
                        }
                    }
                    Upd::Ready(_) => {
                        if ui.add(egui::Button::new(RichText::new("Restart to update").color(on_accent())).fill(accent())).clicked()
                            && let Err(e) = crate::update::apply_and_restart()
                        {
                            *self.update.lock().unwrap() = Upd::Failed(e);
                        }
                    }
                    Upd::Checking | Upd::Downloading(_) => {
                        ui.spinner();
                    }
                    _ => {
                        if ui.button("Check now").clicked() {
                            self.run_update(None);
                        }
                    }
                });
            });
            if let Upd::Available(r) = &upd
                && !r.notes.trim().is_empty()
            {
                ui.label(RichText::new(r.notes.trim()).small().color(muted()));
            }
            toggle_row(ui, &mut s.check_updates, "Check for updates", "Asks GitHub for the latest release at start and every 6 hours.");
            toggle_row(
                ui,
                &mut s.auto_download_updates,
                "Download updates automatically",
                "Gets and verifies a new version in the background. It installs only when you click \"Restart to update\".",
            );
        });

        section(ui, "Network", |ui| {
            toggle_row(ui, &mut s.discoverable, "Let phones find this PC automatically", "Announces this PC on your local network (mDNS).");
            ui.label(RichText::new(format!("Listening on UDP port {}", snap.port)).small().color(muted()));
        });

        ui.add_space(8.0);
        ui.label(RichText::new(format!("HeadsetBridge {} · free and open", env!("CARGO_PKG_VERSION"))).small().color(muted()));

        if format!("{s:?}") != before {
            self.send(HubCmd::Settings(s));
        }
    }
}

impl App {
    /// Appearance → App icon: own PNG or SVG, size, colour, preview, apply.
    fn icon_section(&mut self, ui: &mut egui::Ui) {
        let ver = crate::appicon::version();
        if self.icon_preview.as_ref().is_none_or(|(v, _)| *v != ver) {
            let px = crate::appicon::rgba(128);
            let t = ui.ctx().load_texture("icon-preview", egui::ColorImage::from_rgba_unmultiplied([128, 128], &px), egui::TextureOptions::LINEAR);
            self.icon_preview = Some((ver, t));
        }
        let tex = self.icon_preview.as_ref().map(|(_, t)| t.clone());
        let msg = self.icon_msg.clone();
        section(ui, "App icon", |ui| {
            let mut p = crate::appicon::prefs();
            let before = p.clone();
            ui.horizontal(|ui| {
                if let Some(t) = &tex {
                    egui::Frame::new().fill(crate::theme::surface_hi()).corner_radius(14.0).inner_margin(10.0).show(ui, |ui| {
                        ui.add(egui::Image::new(t).fit_to_exact_size(Vec2::splat(72.0)));
                    });
                    ui.add_space(10.0);
                    ui.add(egui::Image::new(t).fit_to_exact_size(Vec2::splat(p.size)));
                    ui.label(RichText::new("HeadsetBridge").size(16.0).strong());
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Choose PNG or SVG…").clicked() {
                    let (ctx, msg) = (ui.ctx().clone(), msg.clone());
                    std::thread::spawn(move || {
                        if let Some(f) = crate::pick::files("Choose an icon (PNG or SVG)").and_then(|v| v.into_iter().next()) {
                            *msg.lock().unwrap() = Some(match crate::appicon::set_custom(&f) {
                                Ok(()) => "Icon set. Apply to use it everywhere.".into(),
                                Err(e) => e,
                            });
                        }
                        ctx.request_repaint();
                    });
                }
                if ui.add_enabled(crate::appicon::has_custom(), egui::Button::new("Default icon")).clicked() {
                    crate::appicon::reset_custom();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Size in the sidebar");
                ui.add(egui::Slider::new(&mut p.size, 20.0..=56.0).step_by(2.0).suffix(" pt"));
            });
            ui.horizontal(|ui| {
                ui.label("Colour");
                for t in crate::appicon::Tint::ALL {
                    if ui.selectable_label(p.tint == t, t.label()).clicked() {
                        p.tint = t;
                    }
                }
            });
            let a = accent();
            if p.tint == crate::appicon::Tint::Accent {
                p.accent = [a.r(), a.g(), a.b()];
            }
            if p != before {
                crate::appicon::set_prefs(p);
            }
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new(RichText::new("Apply everywhere and restart").color(on_accent())).fill(accent()))
                    .on_hover_text("Window, tray and app menu use the new icon")
                    .clicked()
                {
                    #[cfg(not(windows))]
                    if let Some(icons) = crate::autostart::icons_dir() {
                        for size in [64, 128, 256] {
                            let _ = crate::autostart::install_icon(&icons, size, &crate::appicon::rgba(size));
                        }
                    }
                    if let Err(e) = crate::update::restart() {
                        *msg.lock().unwrap() = Some(e);
                    }
                }
            });
            if let Some(m) = msg.lock().unwrap().clone() {
                ui.label(RichText::new(m).small().color(muted()));
            }
            ui.label(RichText::new("PNG with a transparent background looks best; SVG stays sharp at every size.").small().color(muted()));
        });
    }
}

/// Who made the app and how to reach them (same as the phone apps).
mod developer {
    pub const NAME: &str = "MTR";
    pub const ROLE: &str = "Developer of HeadsetBridge";
    pub const WHATSAPP: &str = "9647502156167";
    pub const GITHUB: &str = "https://github.com/mtrakretech/headsetbridge";
}

impl App {
    fn about_page(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("About").font(crate::text::semibold(26.0)));
        ui.add_space(12.0);
        let tex = self.developer.get_or_insert_with(|| {
            let (w, h, px) = crate::clipboard::decode_png(include_bytes!("../assets/developer.png")).unwrap_or((1, 1, vec![0, 0, 0, 0]));
            ui.ctx().load_texture("developer", egui::ColorImage::from_rgba_unmultiplied([w, h], &px), egui::TextureOptions::LINEAR)
        });
        let tex = tex.clone();
        section(ui, "Developer", |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(&tex).fit_to_exact_size(Vec2::splat(88.0)).corner_radius(44.0));
                ui.add_space(14.0);
                ui.vertical(|ui| {
                    ui.add_space(14.0);
                    ui.label(RichText::new(developer::NAME).size(22.0).strong());
                    ui.label(RichText::new(developer::ROLE).color(muted()));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let wa = egui::Button::new(RichText::new("WhatsApp").color(egui::Color32::WHITE)).fill(egui::Color32::from_rgb(0x25, 0xD3, 0x66));
                        if ui.add(wa).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://wa.me/{}", developer::WHATSAPP)));
                        }
                        if ui.button("GitHub").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(developer::GITHUB));
                        }
                    });
                });
            });
        });
        let upd = self.update.lock().unwrap().clone();
        section(ui, "Updates", |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("HeadsetBridge {}", crate::update::CURRENT)).strong());
                    let (line, col) = match &upd {
                        Upd::Idle => ("Not checked yet".to_string(), muted()),
                        Upd::Checking => ("Checking GitHub…".to_string(), muted()),
                        Upd::UpToDate => ("You have the latest version".to_string(), OK),
                        Upd::Available(r) => (format!("Version {} is available", r.version), accent()),
                        Upd::Downloading(v) => (format!("Downloading and verifying {v}…"), muted()),
                        Upd::Ready(v) => (format!("Version {v} is ready. Restart to update."), OK),
                        Upd::Failed(e) => (e.clone(), DANGER),
                    };
                    ui.label(RichText::new(line).small().color(col));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match &upd {
                    Upd::Available(r) => {
                        if ui.add(egui::Button::new(RichText::new("Download").color(on_accent())).fill(accent())).clicked() {
                            self.run_update(Some(r.clone()));
                        }
                    }
                    Upd::Ready(_) => {
                        if ui.add(egui::Button::new(RichText::new("Restart to update").color(on_accent())).fill(accent())).clicked()
                            && let Err(e) = crate::update::apply_and_restart()
                        {
                            *self.update.lock().unwrap() = Upd::Failed(e);
                        }
                    }
                    Upd::Checking | Upd::Downloading(_) => {
                        ui.spinner();
                    }
                    _ => {
                        if ui.button("Check for updates").clicked() {
                            self.run_update(None);
                        }
                    }
                });
            });
            ui.label(RichText::new("Update options are in Settings → Updates.").small().color(muted()));
        });
        ui.add_space(8.0);
        ui.label(RichText::new(format!("HeadsetBridge {} · free and open · phone, PC and iPhone", env!("CARGO_PKG_VERSION"))).small().color(muted()));
    }
}

fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(13.0).strong().color(muted()));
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
        let fill = if selected { accent().gamma_multiply(0.22) } else { surface_hi().gamma_multiply(hover) };
        p.rect_filled(rect, CornerRadius::same(10), fill);
    }
    if selected {
        let bar = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, 10.0), egui::vec2(3.0, 20.0));
        p.rect_filled(bar, CornerRadius::same(2), accent());
    }
    let col = if selected { text() } else { theme::mix(muted(), text(), hover) };
    icons::paint(p, egui::Rect::from_center_size(rect.left_center() + egui::vec2(24.0, 0.0), Vec2::splat(20.0)), icon, col);
    p.text(rect.left_center() + egui::vec2(44.0, 0.0), egui::Align2::LEFT_CENTER, label, crate::text::medium(14.5), col);
    ui.add_space(2.0);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, primary: bool) -> egui::Response {
    let b = ui.add(egui::Button::new("").min_size(egui::vec2(34.0, 30.0)).fill(if primary { accent() } else { surface_hi() }));
    icons::paint(ui.painter(), egui::Rect::from_center_size(b.rect.center(), Vec2::splat(16.0)), icon, if primary { on_accent() } else { text() });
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
        ui.label(RichText::new(text).small().color(muted()));
    });
}

fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new().fill(color.gamma_multiply(0.16)).corner_radius(99).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.label(RichText::new(text).small().strong().color(color));
    });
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
    p.circle_filled(c, size / 2.0, accent().gamma_multiply(0.18));
    p.circle_stroke(c, size / 2.0, Stroke::new(1.0, accent().gamma_multiply(0.45)));
    let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
    p.text(c, egui::Align2::CENTER_CENTER, initial, egui::FontId::proportional(size * 0.42), accent());
}

/// A row with a title, help text and an animated switch on the right.
fn toggle_row(ui: &mut egui::Ui, on: &mut bool, title: &str, help: &str) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            toggle(ui, on);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(title).strong());
                ui.label(RichText::new(help).small().color(muted()));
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
    p.rect_filled(rect, CornerRadius::same(13), theme::mix(surface_hi(), accent(), t));
    let x = egui::lerp(rect.left() + 13.0..=rect.right() - 13.0, t);
    p.circle_filled(egui::pos2(x, rect.center().y), 10.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A labelled 0–N% slider for a setting.
fn percent_slider(ui: &mut egui::Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>, title: &str, help: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(title));
            ui.label(RichText::new(help).small().color(muted()));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(egui::Slider::new(v, range).show_value(false).trailing_fill(true));
            ui.label(RichText::new(format!("{:.0}%", *v * 100.0)).color(muted()));
        });
    });
}

/// Theme gallery plus full control over every color (with transparency) and shape.
fn look_editor(ui: &mut egui::Ui, look: &mut theme::Look, mine: &mut Vec<theme::Look>) {
    ui.label(RichText::new("Theme").strong());
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
        for p in theme::PRESETS {
            let l = theme::preset(p.0).unwrap();
            let selected = look.preset == p.0;
            if preset_tile(ui, &l, selected).clicked() {
                *look = l;
            }
        }
    });
    my_themes(ui, look, mine);
    let base = theme::preset(&look.preset).or_else(|| mine.iter().find(|m| m.preset == look.preset).cloned());
    let modified = base.as_ref().is_some_and(|b| b != look);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(if modified { format!("{} · customized", look.preset) } else { look.preset.clone() }).small().color(muted()));
        if modified && ui.small_button("Reset").on_hover_text("Back to the preset's colors").clicked() {
            *look = base.clone().unwrap();
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new("Colors").strong());
    ui.label(RichText::new("Click a swatch for the full picker, or type a hex code. The last two digits are opacity (#RRGGBBAA).").small().color(muted()));
    ui.add_space(4.0);
    egui::Grid::new("look_colors").num_columns(3).spacing([14.0, 10.0]).show(ui, |ui| {
        for (label, c) in [
            ("Accent", &mut look.accent),
            ("Second accent", &mut look.accent2),
            ("Background", &mut look.background),
            ("Cards", &mut look.surface),
            ("Text", &mut look.text),
        ] {
            ui.label(label);
            color_edit(ui, label, c);
            ui.label(RichText::new(format!("{:.0}% opaque", c[3] as f32 / 2.55)).small().color(muted()));
            ui.end_row();
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.label(RichText::new("Shape and depth").strong());
    let mut r = look.radius as f32;
    if percentless_slider(ui, &mut r, 0.0..=24.0, "Corner roundness", &format!("{} px", look.radius)) {
        look.radius = r.round() as u8;
    }
    let mut win = look.background[3] as f32;
    let label = format!("{:.0}%", win / 2.55);
    if percentless_slider(ui, &mut win, 60.0..=255.0, "Window opacity", &label) {
        look.background[3] = win.round() as u8;
    }
    let mut card = look.surface[3] as f32;
    let label = format!("{:.0}%", card / 2.55);
    if percentless_slider(ui, &mut card, 0.0..=255.0, "Card opacity", &label) {
        look.surface[3] = card.round() as u8;
    }
    toggle_row(ui, &mut look.gradients, "Gradients", "Blend the two accents on the logo and the big buttons.");
    ui.label(RichText::new("Window opacity needs a desktop with compositing (GNOME, KDE).").small().color(muted()));
}

/// The user's own themes: save the current look under a name, apply, rename by saving
/// again with the same name, delete.
fn my_themes(ui: &mut egui::Ui, look: &mut theme::Look, mine: &mut Vec<theme::Look>) {
    ui.add_space(10.0);
    ui.label(RichText::new("My themes").strong());
    if mine.is_empty() {
        ui.label(RichText::new("Change any color or shape below, then save it here as your own theme.").small().color(muted()));
    }
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(12.0, 12.0);
        for (i, l) in mine.iter().enumerate() {
            ui.vertical(|ui| {
                if preset_tile(ui, l, look.preset == l.preset && look == l).clicked() {
                    *look = l.clone();
                }
                if ui.small_button("Delete").clicked() {
                    remove = Some(i);
                }
            });
        }
    });
    if let Some(i) = remove {
        mine.remove(i);
    }
    let id = egui::Id::unique("my-theme-name");
    let mut name: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut name).hint_text("Theme name").desired_width(200.0));
        let clean = name.trim().to_string();
        let builtin = theme::PRESETS.iter().any(|p| p.0.eq_ignore_ascii_case(&clean));
        let exists = mine.iter().any(|m| m.preset == clean);
        let label = if exists { "Update theme" } else { "Save as theme" };
        if ui.add_enabled(!clean.is_empty() && !builtin, egui::Button::new(label)).clicked() {
            let mut l = look.clone();
            l.preset = clean.clone();
            match mine.iter_mut().find(|m| m.preset == clean) {
                Some(m) => *m = l.clone(),
                None => mine.push(l.clone()),
            }
            *look = l;
            name.clear();
        }
        if builtin {
            ui.label(RichText::new("That name is a built-in theme").small().color(muted()));
        }
    });
    ui.data_mut(|d| d.insert_temp(id, name));
    theme_files(ui, look, mine);
}

/// A backup file read on another thread (contents or the read error), waiting for the UI.
type BackupInbox = std::sync::Arc<std::sync::Mutex<Option<Result<String, String>>>>;

/// Back up to Downloads, or restore from a backup file (then the app restarts).
fn backup_buttons(ui: &mut egui::Ui) {
    let msg_id = egui::Id::unique("backup-msg");
    let inbox_id = egui::Id::unique("backup-inbox");
    let inbox: Option<BackupInbox> = ui.data(|d| d.get_temp(inbox_id));
    let inbox = inbox.unwrap_or_else(|| {
        let a = std::sync::Arc::new(std::sync::Mutex::new(None));
        ui.data_mut(|d| d.insert_temp(inbox_id, a.clone()));
        a
    });
    if let Some(r) = inbox.lock().unwrap().take() {
        let msg = match r.and_then(|text| crate::backup::restore(&text, &crate::settings::config_dir())) {
            Ok(_) => match crate::update::restart() {
                Ok(()) => String::new(),
                Err(e) => format!("Restored. {e}"),
            },
            Err(e) => e,
        };
        ui.data_mut(|d| d.insert_temp(msg_id, msg));
    }
    ui.horizontal(|ui| {
        if ui.button("Back up…").on_hover_text("Saves a backup file in Downloads").clicked() {
            let inbox_dir = crate::transfer::inbox_dir();
            let dir = inbox_dir.parent().unwrap_or(&inbox_dir);
            let name = format!("HeadsetBridge backup {}.json", chrono::Local::now().format("%Y-%m-%d"));
            let path = hb_core::files::free_path(dir, &name);
            let msg = match crate::backup::make(&crate::settings::config_dir()).and_then(|t| std::fs::write(&path, t).map_err(|e| e.to_string())) {
                Ok(()) => format!("Saved {}", path.display()),
                Err(e) => format!("Couldn't back up: {e}"),
            };
            ui.data_mut(|d| d.insert_temp(msg_id, msg));
        }
        if ui.button("Restore…").on_hover_text("Replaces this PC's settings and paired phones with a backup, then restarts").clicked() {
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                if let Some(p) = crate::pick::files("Restore a HeadsetBridge backup").and_then(|v| v.into_iter().next()) {
                    *inbox.lock().unwrap() = Some(std::fs::read_to_string(&p).map_err(|e| e.to_string()));
                    ctx.request_repaint();
                }
            });
        }
    });
    if let Some(m) = ui.data(|d| d.get_temp::<String>(msg_id)).filter(|m| !m.is_empty()) {
        ui.label(RichText::new(m).small().color(muted()));
    }
}

/// Theme files read on another thread (contents or the read error), waiting for the UI.
type ImportInbox = std::sync::Arc<std::sync::Mutex<Vec<Result<String, String>>>>;

/// Export the current theme to a file, or import theme files (to share them).
fn theme_files(ui: &mut egui::Ui, look: &theme::Look, mine: &mut Vec<theme::Look>) {
    let msg_id = egui::Id::unique("theme-file-msg");
    // Imports finish on another thread; they land here.
    let inbox_id = egui::Id::unique("theme-imports");
    let inbox: Option<ImportInbox> = ui.data(|d| d.get_temp(inbox_id));
    let inbox = inbox.unwrap_or_else(|| {
        let a = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        ui.data_mut(|d| d.insert_temp(inbox_id, a.clone()));
        a
    });
    for r in std::mem::take(&mut *inbox.lock().unwrap()) {
        let msg = match r.and_then(|text| theme::import_json(&text, mine)) {
            Ok(l) => {
                let m = format!("Imported \"{}\"", l.preset);
                mine.push(l);
                m
            }
            Err(e) => e,
        };
        ui.data_mut(|d| d.insert_temp(msg_id, msg));
    }
    ui.horizontal(|ui| {
        if ui.button("Export this theme…").on_hover_text("Saves it as a file in Downloads to share or back up").clicked() {
            // Downloads itself, not the HeadsetBridge folder inside it.
            let inbox = crate::transfer::inbox_dir();
            let dir = inbox.parent().unwrap_or(&inbox);
            let name = format!("HeadsetBridge theme - {}.json", hb_core::files::safe_name(&look.preset));
            let path = hb_core::files::free_path(dir, &name);
            let msg = match std::fs::write(&path, theme::export_json(look)) {
                Ok(()) => format!("Saved {}", path.display()),
                Err(e) => format!("Couldn't save: {e}"),
            };
            ui.data_mut(|d| d.insert_temp(msg_id, msg));
        }
        if ui.button("Import…").on_hover_text("Adds theme files to My themes").clicked() {
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                for p in crate::pick::files("Import HeadsetBridge themes").unwrap_or_default() {
                    inbox.lock().unwrap().push(std::fs::read_to_string(&p).map_err(|e| e.to_string()));
                }
                ctx.request_repaint();
            });
        }
    });
    if let Some(m) = ui.data(|d| d.get_temp::<String>(msg_id)) {
        ui.label(RichText::new(m).small().color(muted()));
    }
}

/// A small preview of a theme: its background, a card, both accents and text.
fn preset_tile(ui: &mut egui::Ui, l: &theme::Look, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(116.0, 86.0), Sense::click());
    let p = ui.painter();
    let r = CornerRadius::same(12);
    // Checkerboard under translucent themes, so transparency is visible.
    if l.background[3] < 255 || l.surface[3] < 255 {
        p.rect_filled(rect, r, Color32::from_gray(40));
        let s = 8.0;
        let (cols, rows) = ((rect.width() / s) as i32, (rect.height() / s) as i32);
        for y in 0..rows {
            for x in 0..cols {
                if (x + y) % 2 == 0 {
                    let cell = egui::Rect::from_min_size(rect.min + egui::vec2(x as f32 * s, y as f32 * s), egui::vec2(s, s)).intersect(rect.shrink(2.0));
                    p.rect_filled(cell, 0.0, Color32::from_gray(70));
                }
            }
        }
    }
    p.rect_filled(rect, r, theme::c32(l.background));
    let card = egui::Rect::from_min_size(rect.min + egui::vec2(10.0, 10.0), egui::vec2(rect.width() - 20.0, 44.0));
    p.rect_filled(card, CornerRadius::same(8), theme::c32(l.surface));
    let bar = egui::Rect::from_min_size(card.min + egui::vec2(10.0, 12.0), egui::vec2(46.0, 7.0));
    p.rect_filled(bar, CornerRadius::same(4), theme::c32(l.text));
    let bar2 = egui::Rect::from_min_size(card.min + egui::vec2(10.0, 25.0), egui::vec2(30.0, 6.0));
    p.rect_filled(bar2, CornerRadius::same(3), theme::mix(theme::c32(l.text), theme::c32(l.background), 0.5));
    p.circle_filled(egui::pos2(card.right() - 28.0, card.center().y), 8.0, theme::c32(l.accent));
    p.circle_filled(egui::pos2(card.right() - 13.0, card.center().y), 5.0, theme::c32(l.accent2));
    p.text(egui::pos2(rect.left() + 12.0, rect.bottom() - 15.0), egui::Align2::LEFT_CENTER, &l.preset, egui::FontId::proportional(12.5), theme::c32(l.text));
    let ring = if selected {
        Stroke::new(2.0, accent())
    } else if resp.hovered() {
        Stroke::new(1.0, muted())
    } else {
        Stroke::new(1.0, border())
    };
    p.rect_stroke(rect.expand(if selected { 2.0 } else { 0.0 }), CornerRadius::same(14), ring, egui::StrokeKind::Outside);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Swatch (full RGBA picker) plus a hex field that accepts #RRGGBB or #RRGGBBAA.
fn color_edit(ui: &mut egui::Ui, id: &str, c: &mut [u8; 4]) {
    ui.horizontal(|ui| {
        let mut col = theme::c32(*c);
        if egui::color_picker::color_edit_button_srgba(ui, &mut col, egui::color_picker::Alpha::BlendOrAdditive).changed() {
            *c = col.to_srgba_unmultiplied();
        }
        let key = egui::Id::unique(("hex", id));
        let shown = theme::to_hex(*c);
        let mut buf: String = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_else(|| shown.clone());
        let resp = ui.add_sized([104.0, 28.0], egui::TextEdit::singleline(&mut buf).font(egui::TextStyle::Monospace).text_color(text()));
        if resp.changed()
            && let Some(v) = theme::parse_hex(&buf)
        {
            *c = v;
        }
        if resp.has_focus() {
            ui.data_mut(|d| d.insert_temp(key, buf));
        } else {
            ui.data_mut(|d| d.remove::<String>(key));
        }
    });
}

/// A labelled slider with a custom value text.
/// A line of notification text; right-to-left text lines up on the right of the card.
fn note_body(ui: &mut egui::Ui, t: &str, rich: RichText) {
    if crate::text::reads_rtl(t) {
        ui.with_layout(Layout::top_down(Align::Max), |ui| ui.label(rich));
    } else {
        ui.label(rich);
    }
}

/// Interface size, 70–200 % in 5 % steps with tick marks. The zoom is applied when the drag
/// ends: zooming while dragging moves the slider under the pointer and the drag fights it.
fn size_slider(ui: &mut egui::Ui, current: f32) -> Option<f32> {
    let id = egui::Id::unique("ui-size-drag");
    let mut pct: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(current * 100.0);
    let mut out = None;
    ui.horizontal(|ui| {
        ui.label("Interface size");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(format!("{pct:.0}%")).color(muted()));
            ui.spacing_mut().slider_width = 320.0;
            let r = ui.add(egui::Slider::new(&mut pct, 70.0..=200.0).step_by(5.0).show_value(false).trailing_fill(true));
            // Ticks every 10 %, longer and labelled at 100/150/200.
            let rail = r.rect.shrink2(egui::vec2(r.rect.height() / 2.0, 0.0));
            let p = ui.painter();
            for k in (70..=200).step_by(10) {
                let x = rail.left() + rail.width() * (k as f32 - 70.0) / 130.0;
                let major = k % 50 == 0 || k == 70;
                let y = r.rect.bottom() + 1.0;
                p.line_segment([egui::pos2(x, y), egui::pos2(x, y + if major { 6.0 } else { 3.0 })], egui::Stroke::new(1.0, muted()));
                if major {
                    p.text(egui::pos2(x, y + 7.0), egui::Align2::CENTER_TOP, format!("{k}"), egui::FontId::proportional(10.0), muted());
                }
            }
            let done = r.drag_stopped() || (r.changed() && !r.dragged());
            if r.dragged() {
                ui.data_mut(|d| d.insert_temp(id, pct));
            } else {
                ui.data_mut(|d| d.remove::<f32>(id));
            }
            if done {
                out = Some((pct / 5.0).round() * 5.0 / 100.0);
            }
        });
    });
    ui.add_space(14.0);
    out
}

/// Hours and minutes (minutes after midnight), 24-hour.
fn time_picker(ui: &mut egui::Ui, id: &str, v: &mut u16) {
    let (mut h, mut m) = (*v / 60, *v % 60);
    ui.push_id(id, |ui| {
        ui.add(egui::DragValue::new(&mut h).range(0..=23).custom_formatter(|n, _| format!("{n:02}")));
        ui.label(":");
        ui.add(egui::DragValue::new(&mut m).range(0..=59).speed(0.5).custom_formatter(|n, _| format!("{n:02}")));
    });
    *v = h * 60 + m;
}

fn percentless_slider(ui: &mut egui::Ui, v: &mut f32, range: std::ops::RangeInclusive<f32>, title: &str, value: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).color(muted()));
            changed = ui.add(egui::Slider::new(v, range).show_value(false).trailing_fill(true)).changed();
        });
    });
    changed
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

/// Looks like a phone number: digits with optional +, spaces, dashes and brackets; 3–20 digits.
fn valid_number(s: &str) -> bool {
    let s = s.trim();
    let digits = s.chars().filter(char::is_ascii_digit).count();
    (3..=20).contains(&digits) && s.chars().all(|c| c.is_ascii_digit() || " +-()".contains(c)) && !s[1..].contains('+')
}

#[cfg(test)]
mod sms_tests {
    #[test]
    fn numbers() {
        assert!(super::valid_number("+964 750 123 4567"));
        assert!(super::valid_number("(0750) 123-4567"));
        assert!(super::valid_number("112"));
        assert!(!super::valid_number("12"));
        assert!(!super::valid_number("call me"));
        assert!(!super::valid_number("+1+2345"));
        assert!(!super::valid_number(""));
    }
}
