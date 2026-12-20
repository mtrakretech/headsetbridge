//! Windows tray (notification area). Left-click opens the window; right-click has the same
//! controls as on Linux. The menu is rebuilt when the pointer moves over the icon, so it
//! always shows the phones connected right now.

use crate::app::{Upd, UpdState};
use crate::receiver::{Hub, HubCmd};
use crate::window::Window;
use hb_core::identity::Fingerprint;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub struct Tray {
    pub hub: Hub,
    pub window: Arc<Window>,
    pub update: UpdState,
}

/// Volume choices in the tray, as fractions (1.0 = 100%).
pub const VOLUME_PRESETS: [f32; 6] = [0.5, 1.0, 1.5, 2.0, 3.0, 4.0];

thread_local! {
    static ICON: RefCell<Option<(TrayIcon, Instant)>> = const { RefCell::new(None) };
}

/// Creates the tray icon on the calling (UI) thread. Returns false if Windows refused.
pub fn start(t: Tray) -> bool {
    let rgba = crate::theme::icon_rgba(32);
    let Ok(icon) = tray_icon::Icon::from_rgba(rgba, 32, 32) else { return false };
    let Ok(tray) = TrayIconBuilder::new().with_tooltip("HeadsetBridge").with_icon(icon).with_menu(Box::new(build_menu(&t))).build() else {
        return false;
    };
    ICON.with(|c| *c.borrow_mut() = Some((tray, Instant::now())));
    let t = Arc::new(t);
    let t2 = t.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| match e {
        TrayIconEvent::Click { button: MouseButton::Left, .. } | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => t2.window.show(),
        TrayIconEvent::Enter { .. } | TrayIconEvent::Move { .. } => refresh(&t2),
        _ => {}
    }));
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| act(&t, e.id.as_ref())));
    true
}

fn refresh(t: &Tray) {
    ICON.with(|c| {
        if let Some((icon, last)) = c.borrow_mut().as_mut()
            && last.elapsed() > Duration::from_millis(700)
        {
            *last = Instant::now();
            icon.set_menu(Some(Box::new(build_menu(t))));
        }
    });
}

fn build_menu(t: &Tray) -> Menu {
    let m = Menu::new();
    let (phones, settings) = {
        let st = t.hub.state.lock().unwrap();
        let mut p: Vec<_> = st
            .phones
            .iter()
            .filter(|(_, v)| v.online)
            .map(|(fp, v)| {
                let rec = (v.playing() || v.recording).then_some(v.recording);
                let find = (v.features >= 1).then_some(v.finding);
                (*fp, v.name.clone(), v.muted, v.receiving_pc, v.volume, rec, find)
            })
            .collect();
        p.sort_by(|a, b| a.1.cmp(&b.1));
        (p, st.settings.clone())
    };
    let _ = m.append(&MenuItem::with_id("open", "Open HeadsetBridge", true, None));
    let _ = m.append(&MenuItem::with_id("mini", "Mini player", true, None));
    let _ = m.append(&PredefinedMenuItem::separator());
    if phones.is_empty() {
        let _ = m.append(&MenuItem::new("No phones connected", false, None));
    }
    for (fp, name, muted, sharing, vol, rec, find) in &phones {
        let h = fp.to_hex();
        let sub = Submenu::new(name, true);
        let _ = sub.append(&CheckMenuItem::with_id(format!("mute:{h}"), "Mute", true, *muted, None));
        let _ = sub.append(&CheckMenuItem::with_id(format!("share:{h}"), "Send PC sound to this phone", true, *sharing, None));
        let _ = sub.append(&PredefinedMenuItem::separator());
        for (i, v) in VOLUME_PRESETS.iter().enumerate() {
            let on = (v - vol).abs() < 0.05;
            let _ = sub.append(&CheckMenuItem::with_id(format!("vol:{h}:{i}"), format!("Volume {}%", (v * 100.0).round()), true, on, None));
        }
        if let Some(on) = rec {
            let _ = sub.append(&MenuItem::with_id(format!("rec:{h}"), if *on { "Stop recording" } else { "Record to file" }, true, None));
        }
        if let Some(on) = find {
            let _ = sub.append(&MenuItem::with_id(format!("find:{h}"), if *on { "Stop ringing" } else { "Find phone" }, true, None));
        }
        let _ = m.append(&sub);
    }
    let _ = m.append(&PredefinedMenuItem::separator());
    let all_muted = !phones.is_empty() && phones.iter().all(|p| p.2);
    let _ = m.append(&CheckMenuItem::with_id("muteall", "Mute all phones", true, all_muted, None));
    let _ = m.append(&MenuItem::with_id("stop", "Stop everything", true, None));
    let _ = m.append(&PredefinedMenuItem::separator());
    let _ = m.append(&CheckMenuItem::with_id("vis", "Visible to phones", true, settings.discoverable, None));
    let _ = m.append(&CheckMenuItem::with_id("sound", "Notification sound", true, settings.notify_sound, None));
    let _ = m.append(&CheckMenuItem::with_id("notif", "Show phone notifications", true, settings.notify_desktop, None));
    let _ = m.append(&PredefinedMenuItem::separator());
    let upd = t.update.lock().unwrap().clone();
    let item = match upd {
        Upd::Ready(v) => MenuItem::with_id("restart", format!("Restart to update to {v}"), true, None),
        Upd::Available(r) => MenuItem::with_id("download", format!("Download update {}", r.version), true, None),
        Upd::Checking | Upd::Downloading(_) => MenuItem::new("Updating…", false, None),
        _ => MenuItem::with_id("check", "Check for updates", true, None),
    };
    let _ = m.append(&item);
    let _ = m.append(&PredefinedMenuItem::separator());
    let _ = m.append(&MenuItem::with_id("quit", "Quit", true, None));
    m
}

fn set(t: &Tray, f: impl FnOnce(&mut crate::settings::Settings)) {
    let mut s = t.hub.state.lock().unwrap().settings.clone();
    f(&mut s);
    let _ = t.hub.cmds.send(HubCmd::Settings(s));
}

fn act(t: &Tray, id: &str) {
    let send = |c: HubCmd| {
        let _ = t.hub.cmds.send(c);
    };
    let phone = |h: &str| Fingerprint::from_hex(h).ok();
    let view = |fp: &Fingerprint| t.hub.state.lock().unwrap().phones.get(fp).map(|p| (p.muted, p.receiving_pc));
    match id {
        "open" => {
            t.hub.state.lock().unwrap().mini = false;
            t.window.show();
        }
        "mini" => {
            t.hub.state.lock().unwrap().mini = true;
            t.window.show();
        }
        "stop" => send(HubCmd::StopAll),
        "muteall" => {
            let st = t.hub.state.lock().unwrap();
            let mute = !(!st.phones.is_empty() && st.phones.values().all(|p| p.muted));
            let fps: Vec<_> = st.phones.keys().copied().collect();
            drop(st);
            for fp in fps {
                send(HubCmd::SetMute(fp, mute));
            }
        }
        "vis" => set(t, |s| s.discoverable = !s.discoverable),
        "sound" => set(t, |s| s.notify_sound = !s.notify_sound),
        "notif" => set(t, |s| s.notify_desktop = !s.notify_desktop),
        "check" => crate::app::run_update(&t.update, &t.window, &t.hub, None),
        "download" => {
            if let Upd::Available(r) = t.update.lock().unwrap().clone() {
                crate::app::run_update(&t.update, &t.window, &t.hub, Some(r));
            }
        }
        "restart" => {
            if let Err(e) = crate::update::apply_and_restart() {
                *t.update.lock().unwrap() = Upd::Failed(e);
            }
        }
        "quit" => {
            t.window.quit();
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(800));
                std::process::exit(0);
            });
        }
        _ => {
            let parts: Vec<&str> = id.split(':').collect();
            match parts.as_slice() {
                ["mute", h] => {
                    if let Some(fp) = phone(h) {
                        let m = view(&fp).is_some_and(|v| v.0);
                        send(HubCmd::SetMute(fp, !m));
                    }
                }
                ["share", h] => {
                    if let Some(fp) = phone(h) {
                        let on = view(&fp).is_some_and(|v| v.1);
                        send(HubCmd::PcToPhone(fp, !on));
                    }
                }
                ["vol", h, i] => {
                    if let (Some(fp), Ok(i)) = (phone(h), i.parse::<usize>())
                        && let Some(v) = VOLUME_PRESETS.get(i)
                    {
                        send(HubCmd::SetVolume(fp, *v));
                    }
                }
                ["rec", h] => {
                    if let Some(fp) = phone(h) {
                        let on = t.hub.state.lock().unwrap().phones.get(&fp).is_some_and(|v| v.recording);
                        send(HubCmd::Record(fp, !on));
                    }
                }
                ["find", h] => {
                    if let Some(fp) = phone(h) {
                        let on = t.hub.state.lock().unwrap().phones.get(&fp).is_some_and(|v| v.finding);
                        send(HubCmd::FindPhone(fp, !on));
                    }
                }
                _ => {}
            }
        }
    }
    refresh(t);
}
