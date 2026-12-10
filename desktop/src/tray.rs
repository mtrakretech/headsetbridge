//! System tray (StatusNotifierItem): show window, mute all phones, quit.
//! On GNOME this needs the AppIndicator extension (Ubuntu ships it); without a tray host
//! `spawn` fails and closing the window quits the app as usual.

use crate::receiver::{HubCmd, HubState};
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::mpsc;

pub struct Tray {
    pub state: Arc<Mutex<HubState>>,
    pub cmds: mpsc::UnboundedSender<HubCmd>,
    pub ctx: Arc<OnceLock<egui::Context>>,
    pub quitting: Arc<AtomicBool>,
}

impl Tray {
    fn show_window(&self) {
        if let Some(c) = self.ctx.get() {
            show_window(c);
        }
    }

    fn all_muted(&self) -> bool {
        let st = self.state.lock().unwrap();
        !st.phones.is_empty() && st.phones.values().all(|p| p.muted)
    }
}

/// Brings the main window back (from the tray, or when the app is launched again).
pub fn show_window(c: &egui::Context) {
    c.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    c.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    c.send_viewport_cmd(egui::ViewportCommand::Focus);
    c.request_repaint();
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
        let data = rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        vec![ksni::Icon { width: size, height: size, data }]
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        let st = self.state.lock().unwrap();
        let playing = st.phones.values().filter(|p| p.playing()).count();
        let text = match playing {
            0 => "Waiting for phone audio".to_string(),
            1 => "Playing phone audio".to_string(),
            n => format!("Playing audio from {n} phones"),
        };
        ksni::ToolTip { title: "HeadsetBridge".into(), description: text, ..Default::default() }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.show_window();
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem { label: "Show HeadsetBridge".into(), activate: Box::new(|t: &mut Self| t.show_window()), ..Default::default() }.into(),
            CheckmarkItem {
                label: "Mute all phones".into(),
                checked: self.all_muted(),
                activate: Box::new(|t: &mut Self| {
                    let mute = !t.all_muted();
                    let fps: Vec<_> = t.state.lock().unwrap().phones.keys().copied().collect();
                    for fp in fps {
                        let _ = t.cmds.send(HubCmd::SetMute(fp, mute));
                    }
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Stop everything".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.cmds.send(HubCmd::StopAll);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|t: &mut Self| {
                    t.quitting.store(true, Ordering::Relaxed);
                    if let Some(c) = t.ctx.get() {
                        c.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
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
        ]
    }
}
