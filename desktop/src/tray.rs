//! System tray (StatusNotifierItem). Left-click opens the window; right-click has every
//! everyday control, so the app can live in the tray with no window or taskbar entry.
//! On GNOME this needs the AppIndicator extension (Ubuntu ships it); without a tray host
//! `spawn` fails and closing the window quits the app as usual.

use crate::app::{Upd, UpdState};
use crate::receiver::{Hub, HubCmd};
use crate::window::Window;
use hb_core::identity::Fingerprint;
use std::sync::Arc;

pub struct Tray {
    pub hub: Hub,
    pub window: Arc<Window>,
    pub update: UpdState,
}

/// Volume choices in the tray, as fractions (1.0 = 100%).
pub const VOLUME_PRESETS: [f32; 6] = [0.5, 1.0, 1.5, 2.0, 3.0, 4.0];

/// The preset closest to `v`, so the menu always shows one as selected.
pub fn nearest_preset(v: f32) -> usize {
    VOLUME_PRESETS.iter().enumerate().min_by(|a, b| (a.1 - v).abs().total_cmp(&(b.1 - v).abs())).map(|(i, _)| i).unwrap_or(1)
}

impl Tray {
    fn all_muted(&self) -> bool {
        let st = self.hub.state.lock().unwrap();
        !st.phones.is_empty() && st.phones.values().all(|p| p.muted)
    }

    fn send(&self, c: HubCmd) {
        let _ = self.hub.cmds.send(c);
    }

    /// Change one setting and save it.
    fn set(&self, f: impl FnOnce(&mut crate::settings::Settings)) {
        let mut s = self.hub.state.lock().unwrap().settings.clone();
        f(&mut s);
        self.send(HubCmd::Settings(s));
    }

    fn phone_menu(&self, row: Row) -> ksni::MenuItem<Self> {
        use ksni::menu::*;
        let Row { fp, name, muted, sharing, volume, finding, recording } = row;
        let presets = RadioGroup {
            selected: nearest_preset(volume),
            select: Box::new(move |t: &mut Self, i| t.send(HubCmd::SetVolume(fp, VOLUME_PRESETS[i]))),
            options: VOLUME_PRESETS.iter().map(|v| RadioItem { label: format!("Volume {}%", (v * 100.0).round()), ..Default::default() }).collect(),
        };
        SubMenu {
            label: name,
            submenu: vec![
                CheckmarkItem {
                    label: "Mute".into(),
                    checked: muted,
                    activate: Box::new(move |t: &mut Self| t.send(HubCmd::SetMute(fp, !muted))),
                    ..Default::default()
                }
                .into(),
                CheckmarkItem {
                    label: "Send PC sound to this phone".into(),
                    checked: sharing,
                    activate: Box::new(move |t: &mut Self| t.send(HubCmd::PcToPhone(fp, !sharing))),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                presets.into(),
            ]
            .into_iter()
            .chain(recording.map(|on| {
                StandardItem {
                    label: if on { "Stop recording".into() } else { "Record to file".into() },
                    activate: Box::new(move |t: &mut Self| t.send(HubCmd::Record(fp, !on))),
                    ..Default::default()
                }
                .into()
            }))
            .chain(finding.map(|on| {
                StandardItem {
                    label: if on { "Stop ringing".into() } else { "Find phone".into() },
                    activate: Box::new(move |t: &mut Self| t.send(HubCmd::FindPhone(fp, !on))),
                    ..Default::default()
                }
                .into()
            }))
            .collect(),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "app.headsetbridge".into()
    }
    fn title(&self) -> String {
        "HeadsetBridge".into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let size = 32;
        // ksni wants ARGB32 in network byte order.
        let rgba = crate::theme::icon_rgba(size as u32);
        let data = rgba.as_chunks::<4>().0.iter().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        vec![ksni::Icon { width: size, height: size, data }]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let st = self.hub.state.lock().unwrap();
        let playing = st.phones.values().filter(|p| p.playing()).count();
        let mut text = match playing {
            0 => "Waiting for phone audio".to_string(),
            1 => "Playing phone audio".to_string(),
            n => format!("Playing audio from {n} phones"),
        };
        for v in st.phones.values().filter(|v| v.online) {
            if let Some((pct, charging)) = v.battery {
                text.push_str(&format!("\n{} · battery {pct}%{}", v.name, if charging { " (charging)" } else { "" }));
            }
        }
        ksni::ToolTip { title: "HeadsetBridge".into(), description: text, ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.window.show();
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let (phones, settings) = {
            let st = self.hub.state.lock().unwrap();
            let mut p: Vec<_> = st
                .phones
                .iter()
                .filter(|(_, v)| v.online)
                .map(|(fp, v)| Row {
                    fp: *fp,
                    name: v.name.clone(),
                    muted: v.muted,
                    sharing: v.receiving_pc,
                    volume: v.volume,
                    finding: (v.features >= 1).then_some(v.finding),
                    recording: (v.playing() || v.recording).then_some(v.recording),
                })
                .collect();
            p.sort_by(|a, b| a.name.cmp(&b.name));
            (p, st.settings.clone())
        };
        let mut m: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: "Open HeadsetBridge".into(),
                activate: Box::new(|t: &mut Self| {
                    t.hub.state.lock().unwrap().mini = false;
                    t.window.show();
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Mini player".into(),
                activate: Box::new(|t: &mut Self| {
                    t.hub.state.lock().unwrap().mini = true;
                    t.window.show();
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
        ];
        if phones.is_empty() {
            m.push(StandardItem { label: "No phones connected".into(), enabled: false, ..Default::default() }.into());
        }
        for row in phones {
            m.push(self.phone_menu(row));
        }
        m.push(MenuItem::Separator);
        m.push(
            CheckmarkItem {
                label: "Mute all phones".into(),
                checked: self.all_muted(),
                activate: Box::new(|t: &mut Self| {
                    let mute = !t.all_muted();
                    let fps: Vec<_> = t.hub.state.lock().unwrap().phones.keys().copied().collect();
                    for fp in fps {
                        t.send(HubCmd::SetMute(fp, mute));
                    }
                }),
                ..Default::default()
            }
            .into(),
        );
        m.push(StandardItem { label: "Stop everything".into(), activate: Box::new(|t: &mut Self| t.send(HubCmd::StopAll)), ..Default::default() }.into());
        m.push(MenuItem::Separator);
        m.push(
            CheckmarkItem {
                label: "Visible to phones".into(),
                checked: settings.discoverable,
                activate: Box::new(move |t: &mut Self| t.set(|s| s.discoverable = !s.discoverable)),
                ..Default::default()
            }
            .into(),
        );
        m.push(
            CheckmarkItem {
                label: "Notification sound".into(),
                checked: settings.notify_sound,
                activate: Box::new(move |t: &mut Self| t.set(|s| s.notify_sound = !s.notify_sound)),
                ..Default::default()
            }
            .into(),
        );
        m.push(
            CheckmarkItem {
                label: "Show phone notifications".into(),
                checked: settings.notify_desktop,
                activate: Box::new(move |t: &mut Self| t.set(|s| s.notify_desktop = !s.notify_desktop)),
                ..Default::default()
            }
            .into(),
        );
        m.push(MenuItem::Separator);
        let upd = self.update.lock().unwrap().clone();
        m.push(match upd {
            Upd::Ready(v) => StandardItem {
                label: format!("Restart to update to {v}"),
                activate: Box::new(|t: &mut Self| {
                    if let Err(e) = crate::update::apply_and_restart() {
                        *t.update.lock().unwrap() = Upd::Failed(e);
                    }
                }),
                ..Default::default()
            }
            .into(),
            Upd::Available(r) => StandardItem {
                label: format!("Download update {}", r.version),
                activate: Box::new(move |t: &mut Self| crate::app::run_update(&t.update, &t.window, &t.hub, Some(r.clone()))),
                ..Default::default()
            }
            .into(),
            Upd::Checking | Upd::Downloading(_) => StandardItem { label: "Updating…".into(), enabled: false, ..Default::default() }.into(),
            _ => StandardItem {
                label: "Check for updates".into(),
                activate: Box::new(|t: &mut Self| crate::app::run_update(&t.update, &t.window, &t.hub, None)),
                ..Default::default()
            }
            .into(),
        });
        m.push(MenuItem::Separator);
        m.push(
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| {
                    t.window.quit();
                    std::thread::spawn(|| {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                        // Unmute the PC if we muted it for "PC sound on phone".
                        crate::pc_capture::recover_stale_mute(&crate::settings::config_dir());
                        std::process::exit(0);
                    });
                }),
                ..Default::default()
            }
            .into(),
        );
        m
    }
}

/// One connected phone's line in the tray menu.
struct Row {
    fp: Fingerprint,
    name: String,
    muted: bool,
    sharing: bool,
    volume: f32,
    /// `None` when the phone app can't ring.
    finding: Option<bool>,
    /// `None` when there is nothing to record.
    recording: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_snaps_to_nearest_preset() {
        assert_eq!(nearest_preset(1.0), 1);
        assert_eq!(nearest_preset(0.1), 0);
        assert_eq!(nearest_preset(2.4), 3);
        assert_eq!(nearest_preset(9.0), 5);
    }
}
