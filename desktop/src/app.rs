//! Phase-1 window: functional status, pairing prompt, per-phone volume and latency mode.
//! The polished design comes in Phase 4.

use crate::receiver::{Hub, HubCmd};
use crate::settings::Settings;
use eframe::egui;
use hb_core::audio::LatencyMode;

pub struct App {
    hub: Hub,
    settings: Settings,
    lan_ips: Vec<String>,
}

impl App {
    pub fn new(hub: Hub, settings: Settings) -> Self {
        Self { hub, settings, lan_ips: lan_ips() }
    }
}

fn lan_ips() -> Vec<String> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && i.ip().is_ipv4())
        .map(|i| format!("{} ({})", i.ip(), i.name))
        .collect()
}

fn mode_label(m: LatencyMode) -> &'static str {
    match m {
        LatencyMode::Low => "Low latency",
        LatencyMode::Balanced => "Balanced",
        LatencyMode::Stable => "Stable",
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let (port, error, pairing, mut phones) = {
            let s = self.hub.state.lock().unwrap();
            let mut phones: Vec<_> = s.phones.iter().map(|(fp, v)| (*fp, v.clone())).collect();
            phones.sort_by(|a, b| a.1.name.cmp(&b.1.name));
            (s.port, s.error.clone(), s.pairing.first().cloned(), phones)
        };

        egui::Frame::new().inner_margin(16.0).show(ui, |ui| {
            ui.heading("HeadsetBridge");
            if let Some(e) = error {
                ui.colored_label(egui::Color32::from_rgb(230, 90, 90), e);
            } else if port == 0 {
                ui.label("Starting…");
            } else {
                ui.label(format!("Listening on UDP {port}. On your phone, enter one of:"));
                for ip in &self.lan_ips {
                    ui.monospace(format!("  {ip}"));
                }
            }
            ui.add_space(8.0);

            let before = self.settings.latency_mode;
            egui::ComboBox::from_label("Latency mode (applies to new streams)")
                .selected_text(mode_label(self.settings.latency_mode))
                .show_ui(ui, |ui| {
                    for m in [LatencyMode::Low, LatencyMode::Balanced, LatencyMode::Stable] {
                        ui.selectable_value(&mut self.settings.latency_mode, m, mode_label(m));
                    }
                });
            if before != self.settings.latency_mode {
                let _ = self.hub.cmds.send(HubCmd::SetLatencyMode(self.settings.latency_mode));
            }
            ui.separator();

            if phones.is_empty() {
                ui.label("No phones yet. Open HeadsetBridge on your phone and connect to this PC.");
            }
            for (fp, view) in phones.iter_mut() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&view.name);
                        ui.label(if view.streaming { "● streaming" } else { "○ idle" });
                    });
                    if view.streaming {
                        let lat = view.last_latency_ms.map(|l| format!("{l:.0} ms")).unwrap_or_else(|| "—".into());
                        ui.label(format!("Buffer {} ms · last latency test {lat}", view.buffer_ms));
                    }
                    let mut v = view.volume;
                    if ui.add(egui::Slider::new(&mut v, 0.0..=1.5).text("Volume")).changed() {
                        let _ = self.hub.cmds.send(HubCmd::SetVolume(*fp, v));
                    }
                });
            }
        });

        if let Some(p) = pairing {
            egui::Modal::new(egui::Id::unique("pairing")).show(ui.ctx(), |ui| {
                ui.heading("Pair new phone?");
                ui.label(format!("{} wants to send its audio to this PC.", p.name));
                ui.label("Check that your phone shows the same code:");
                ui.label(egui::RichText::new(&p.code).size(32.0).monospace().strong());
                ui.horizontal(|ui| {
                    if ui.button("Approve").clicked() {
                        let _ = self.hub.cmds.send(HubCmd::Approve(p.fp, p.name.clone()));
                    }
                    if ui.button("Reject").clicked() {
                        let _ = self.hub.cmds.send(HubCmd::Reject(p.fp));
                    }
                });
            });
        }
    }
}
