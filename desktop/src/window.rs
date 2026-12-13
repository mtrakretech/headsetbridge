//! The main window can be closed while the app keeps running in the tray, then reopened.
//! Wayland doesn't let an app hide its own window, so "hide to tray" closes the window for
//! real (it leaves the taskbar/dock) and `main` opens a fresh one when the user asks for it.

use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};

/// What the X button does.
#[derive(Debug, PartialEq, Eq)]
pub enum CloseAction {
    /// Close the window but keep the app (and the tray icon) running.
    HideToTray,
    Quit,
}

/// Hiding needs the setting on and a working tray, or the app could not be reached again.
pub fn close_action(keep_running: bool, tray_ok: bool, quitting: bool) -> CloseAction {
    if keep_running && tray_ok && !quitting {
        CloseAction::HideToTray
    } else {
        CloseAction::Quit
    }
}

/// The open window, if any, and requests to open it again.
#[derive(Default)]
pub struct Window {
    ctx: Mutex<Option<egui::Context>>,
    wanted: Mutex<bool>,
    wake: Condvar,
    hidden: AtomicBool,
    pub quitting: AtomicBool,
}

impl Window {
    pub fn attach(&self, c: egui::Context) {
        *self.ctx.lock().unwrap() = Some(c);
        self.hidden.store(false, Ordering::Relaxed);
    }

    /// The window is closing into the tray (not quitting).
    pub fn hide(&self) {
        self.hidden.store(true, Ordering::Relaxed);
    }

    pub fn detach(&self) {
        *self.ctx.lock().unwrap() = None;
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden.load(Ordering::Relaxed)
    }

    /// Redraw if there's a window and it isn't minimized.
    pub fn repaint(&self) {
        if let Some(c) = &*self.ctx.lock().unwrap() {
            if !c.input(|i| i.viewport().minimized.unwrap_or(false)) {
                c.request_repaint();
            }
        }
    }

    /// Bring the window to the front, or ask `main` to open it again.
    pub fn show(&self) {
        match &*self.ctx.lock().unwrap() {
            // Windows hides the window in place (it stays open), so bring it back the same way.
            Some(c) if !self.is_hidden() || cfg!(windows) => {
                self.hidden.store(false, Ordering::Relaxed);
                c.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                c.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                c.send_viewport_cmd(egui::ViewportCommand::Focus);
                c.request_repaint();
            }
            _ => {
                *self.wanted.lock().unwrap() = true;
                self.wake.notify_all();
            }
        }
    }

    /// Quit the whole app, window open or not.
    pub fn quit(&self) {
        self.quitting.store(true, Ordering::Relaxed);
        if let Some(c) = &*self.ctx.lock().unwrap() {
            c.send_viewport_cmd(egui::ViewportCommand::Close);
            // A hidden window doesn't redraw by itself; wake it so the Close is handled.
            c.request_repaint();
        }
        self.wake.notify_all();
    }

    /// Blocks until someone asks for the window (true) or the app quits (false).
    pub fn wait_for_show(&self) -> bool {
        let mut w = self.wanted.lock().unwrap();
        loop {
            if self.quitting.load(Ordering::Relaxed) {
                return false;
            }
            if *w {
                *w = false;
                return true;
            }
            w = self.wake.wait(w).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn x_hides_only_with_setting_and_tray() {
        assert_eq!(close_action(true, true, false), CloseAction::HideToTray);
        assert_eq!(close_action(false, true, false), CloseAction::Quit);
        assert_eq!(close_action(true, false, false), CloseAction::Quit);
        assert_eq!(close_action(true, true, true), CloseAction::Quit);
    }

    #[test]
    fn show_while_closed_reopens() {
        let w = Arc::new(Window::default());
        let w2 = w.clone();
        let t = std::thread::spawn(move || w2.wait_for_show());
        std::thread::sleep(std::time::Duration::from_millis(50));
        w.show();
        assert!(t.join().unwrap());
    }

    #[test]
    fn quit_while_closed_ends_wait() {
        let w = Arc::new(Window::default());
        let w2 = w.clone();
        let t = std::thread::spawn(move || w2.wait_for_show());
        std::thread::sleep(std::time::Duration::from_millis(50));
        w.quit();
        assert!(!t.join().unwrap());
    }
}
