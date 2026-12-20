//! System-wide shortcuts (off unless turned on): control the phone without opening the app.
//! Linux uses the desktop's GlobalShortcuts portal (the desktop asks once and lets the user
//! change the keys); Windows registers Ctrl+Alt keys directly.

use crate::receiver::{Hub, HubCmd};
use hb_core::proto::MediaCmd;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    ToggleMute,
    PlayPause,
    Next,
    Previous,
    VolumeUp,
    VolumeDown,
    ShowWindow,
}

/// (id, what it does, suggested keys)
pub const ACTIONS: [(Action, &str, &str, &str); 7] = [
    (Action::ToggleMute, "mute", "Mute or unmute the phone on this PC", "CTRL+ALT+m"),
    (Action::PlayPause, "play-pause", "Play or pause the phone", "CTRL+ALT+p"),
    (Action::Next, "next", "Next track on the phone", "CTRL+ALT+Right"),
    (Action::Previous, "previous", "Previous track on the phone", "CTRL+ALT+Left"),
    (Action::VolumeUp, "volume-up", "Phone louder on this PC", "CTRL+ALT+Up"),
    (Action::VolumeDown, "volume-down", "Phone quieter on this PC", "CTRL+ALT+Down"),
    (Action::ShowWindow, "show", "Open HeadsetBridge", "CTRL+ALT+h"),
];

#[cfg_attr(windows, allow(dead_code))]
pub fn action_for(id: &str) -> Option<Action> {
    ACTIONS.iter().find(|a| a.1 == id).map(|a| a.0)
}

/// How much one volume press changes (of 0–4).
const STEP: f32 = 0.1;

/// Does `a` to the phone that is playing, else the first connected one.
pub fn act(hub: &Hub, show: &dyn Fn(), a: Action) {
    if a == Action::ShowWindow {
        return show();
    }
    let target = {
        let st = hub.state.lock().unwrap();
        if !st.settings.global_hotkeys {
            return;
        }
        let mut on: Vec<_> = st.phones.iter().filter(|(_, v)| v.online).collect();
        on.sort_by_key(|(_, v)| (!v.playing(), v.name.clone()));
        on.first().map(|(fp, v)| (**fp, v.muted, v.volume))
    };
    let Some((fp, muted, volume)) = target else { return };
    let cmd = match a {
        Action::ToggleMute => HubCmd::SetMute(fp, !muted),
        Action::PlayPause => HubCmd::PhoneMedia(fp, MediaCmd::PlayPause),
        Action::Next => HubCmd::PhoneMedia(fp, MediaCmd::Next),
        Action::Previous => HubCmd::PhoneMedia(fp, MediaCmd::Previous),
        Action::VolumeUp => HubCmd::SetVolume(fp, step(volume, true)),
        Action::VolumeDown => HubCmd::SetVolume(fp, step(volume, false)),
        Action::ShowWindow => unreachable!(),
    };
    let _ = hub.cmds.send(cmd);
}

fn step(v: f32, up: bool) -> f32 {
    let n = ((v / STEP).round() + if up { 1.0 } else { -1.0 }) * STEP;
    n.clamp(0.0, hb_core::audio::MAX_VOLUME)
}

/// Registers the shortcuts once (when turned on) and runs them for the app's lifetime.
pub fn spawn(hub: Hub, show: impl Fn() + Send + Sync + 'static) {
    std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || {
            // Wait until the user turns them on: registering makes the desktop ask.
            while !hub.state.lock().unwrap().settings.global_hotkeys {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            if let Err(e) = run(&hub, &show) {
                eprintln!("global shortcuts: {e}");
                hub.state.lock().unwrap().hotkeys_error = Some(e);
            }
        })
        .expect("spawn hotkeys thread");
}

#[cfg(target_os = "linux")]
fn run(hub: &Hub, show: &dyn Fn()) -> Result<(), String> {
    use std::collections::HashMap;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
    const DEST: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const IFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
    let e = |e: zbus::Error| e.to_string();
    let conn = zbus::blocking::Connection::session().map_err(e)?;
    let sender = conn.unique_name().ok_or("no bus name")?.trim_start_matches(':').replace('.', "_");
    // Each portal request answers on its own Request object; listen there before asking.
    let request = |token: &str| -> Result<zbus::blocking::Proxy<'static>, String> {
        let path = format!("{PATH}/request/{sender}/{token}");
        zbus::blocking::Proxy::new(&conn, DEST, path, "org.freedesktop.portal.Request").map_err(e)
    };
    let answer = |step: &str, mut sig: zbus::blocking::proxy::SignalIterator<'_>| -> Result<HashMap<String, OwnedValue>, String> {
        let m = sig.next().ok_or("no answer from the desktop")?;
        let (code, res): (u32, HashMap<String, OwnedValue>) = m.body().deserialize().map_err(e)?;
        if code == 1 {
            return Err("not allowed (you can turn this off and on again to be asked again)".into());
        }
        if code != 0 {
            return Err(format!("the desktop refused ({step}, code {code})"));
        }
        Ok(res)
    };

    // 1. A session.
    let token = format!("hbs{}", std::process::id());
    let req = request(&token)?;
    let sig = req.receive_signal("Response").map_err(e)?;
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("handle_token", Value::from(token.as_str()));
    opts.insert("session_handle_token", Value::from("headsetbridge"));
    conn.call_method(Some(DEST), PATH, Some(IFACE), "CreateSession", &(opts,)).map_err(e)?;
    let res = answer("session", sig)?;
    let session: String = res.get("session_handle").and_then(|v| String::try_from(v.clone()).ok()).ok_or("no session")?;
    let session = OwnedObjectPath::try_from(session).map_err(|e| e.to_string())?;

    // 2. The shortcuts (the desktop shows them to the user, who can change the keys).
    let token = format!("hbb{}", std::process::id());
    let req = request(&token)?;
    let sig = req.receive_signal("Response").map_err(e)?;
    let list: Vec<(&str, HashMap<&str, Value>)> = ACTIONS
        .iter()
        .map(|(_, id, desc, keys)| {
            let mut m = HashMap::new();
            m.insert("description", Value::from(*desc));
            m.insert("preferred_trigger", Value::from(*keys));
            (*id, m)
        })
        .collect();
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("handle_token", Value::from(token.as_str()));
    conn.call_method(Some(DEST), PATH, Some(IFACE), "BindShortcuts", &(&session, list, "", opts)).map_err(e)?;
    answer("bind", sig)?;

    // 3. Presses.
    let portal = zbus::blocking::Proxy::new(&conn, DEST, PATH, IFACE).map_err(e)?;
    for m in portal.receive_signal("Activated").map_err(e)? {
        let Ok((s, id, _ts, _)) = m.body().deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>() else { continue };
        if s == session
            && let Some(a) = action_for(&id)
        {
            act(hub, show, a);
        }
    }
    Ok(())
}

#[cfg(windows)]
fn run(hub: &Hub, show: &dyn Fn()) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, VIRTUAL_KEY, VK_DOWN, VK_LEFT, VK_RIGHT, VK_UP};
    use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
    let keys: [VIRTUAL_KEY; 7] = [VIRTUAL_KEY(b'M' as u16), VIRTUAL_KEY(b'P' as u16), VK_RIGHT, VK_LEFT, VK_UP, VK_DOWN, VIRTUAL_KEY(b'H' as u16)];
    let mut taken = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        // SAFETY: registers a hotkey for this thread's message queue (no window).
        if unsafe { RegisterHotKey(None, i as i32 + 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, k.0 as u32) }.is_err() {
            taken.push(ACTIONS[i].3);
        }
    }
    if taken.len() == keys.len() {
        return Err("none of the shortcuts could be registered".into());
    }
    if !taken.is_empty() {
        hub.state.lock().unwrap().hotkeys_error = Some(format!("in use by another app: {}", taken.join(", ")));
    }
    let mut msg = MSG::default();
    // SAFETY: a plain message loop on this thread.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if msg.message == WM_HOTKEY
            && let Some(a) = ACTIONS.get(msg.wParam.0.wrapping_sub(1))
        {
            act(hub, show, a.0);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_found() {
        for (a, id, _, _) in ACTIONS {
            assert_eq!(action_for(id), Some(a));
        }
        assert_eq!(action_for("nope"), None);
    }

    #[test]
    fn volume_steps_stay_in_range() {
        assert!((step(1.0, true) - 1.1).abs() < 1e-4);
        assert!((step(0.05, false) - 0.0).abs() < 1e-4);
        assert_eq!(step(hb_core::audio::MAX_VOLUME, true), hb_core::audio::MAX_VOLUME);
    }
}
