//! HeadsetBridge desktop: receives phone audio and plays it through PipeWire (Linux) or
//! WASAPI (Windows).
// No console window behind the app on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod alerts;
mod app;
mod appicon;
#[cfg_attr(windows, path = "win/autostart.rs")]
mod autostart;
mod backup;
#[cfg(not(windows))]
mod chrome;
mod clipboard;
mod cliphist;
mod clippage;
mod discovery;
mod drift;
mod dsp;
mod hotkeys;
mod icons;
mod knock;
mod media;
#[cfg(target_os = "linux")]
mod mpris;
mod nic;
mod notes;
#[cfg_attr(windows, path = "win/pc_capture.rs")]
mod pc_capture;
mod pick;
#[cfg_attr(windows, path = "win/player.rs")]
mod player;
mod rate;
mod receiver;
mod record;
mod settings;
#[cfg_attr(windows, path = "win/single.rs")]
mod single;
mod text;
mod theme;
mod transfer;
#[cfg_attr(windows, path = "win/tray.rs")]
mod tray;
mod update;
mod wave;
mod window;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|a| a == "--headless");
    // Dev-only: trust every phone without asking (never in release builds).
    let auto_approve = cfg!(debug_assertions) && args.iter().any(|a| a == "--auto-approve");
    let minimized = args.iter().any(|a| a == "--minimized");
    // One copy per user. After an update the new binary waits for the old one to exit.
    let wait = if args.iter().any(|a| a == "--after-update") { std::time::Duration::from_secs(10) } else { std::time::Duration::ZERO };
    let knock = knock::Knock::from_args(&args);
    let instance = match single::claim(&single::socket_path(), wait, &knock) {
        Ok(single::Claim::First(l)) => Some(l),
        Ok(single::Claim::AlreadyRunning) => {
            eprintln!("HeadsetBridge is already running; passed the request on.");
            return;
        }
        Err(e) => {
            eprintln!("single-instance check failed: {e}");
            None
        }
    };
    update::cleanup_after_update();
    let settings = settings::Settings::load(&settings::config_dir().join("settings.json"));
    let settings_close_to_tray = settings.close_to_tray;
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime");

    if headless {
        rt.block_on(async {
            let hub = receiver::Hub::start(settings, auto_approve, Arc::new(|| {}));
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            eprintln!("HeadsetBridge listening on UDP {}", hub.state.lock().unwrap().port);
            let _ = tokio::signal::ctrl_c().await;
        });
        pc_capture::recover_stale_mute(&settings::config_dir());
        return;
    }

    let _guard = rt.enter();
    let win = Arc::new(window::Window::default());
    let repaint_win = win.clone();
    let hub = receiver::Hub::start(
        settings.clone(),
        auto_approve,
        Arc::new(move || {
            // Audio threads ask for redraws many times a second; skip them while minimized.
            repaint_win.repaint();
        }),
    );
    // App-menu launcher pointing at this binary, so HeadsetBridge shows up in Activities.
    // Development builds never take over the user's launcher or autostart entry.
    let claim_entries = std::env::var_os("HB_DEV_OWN_LAUNCHER").is_some()
        || (!cfg!(debug_assertions) && !std::env::current_exe().is_ok_and(|e| autostart::is_build_output(&e)));
    if claim_entries && let (Some(dir), Ok(exe)) = (autostart::applications_dir(), std::env::current_exe()) {
        let _ = autostart::install_launcher(&dir, &exe);
    }
    if claim_entries && let (Some(dir), Ok(exe)) = (autostart::autostart_dir(), std::env::current_exe()) {
        let _ = autostart::refresh(&dir, &exe);
    }
    if let Some(icons) = autostart::icons_dir() {
        for size in [64, 128, 256] {
            let _ = autostart::install_icon(&icons, size, &theme::icon_rgba(size));
        }
    }

    {
        let w = win.clone();
        hotkeys::spawn(hub.clone(), move || w.show());
    }
    {
        // Follow the system's light/dark mode (cheap: one small query every 3 s).
        let st = hub.state.clone();
        std::thread::Builder::new()
            .name("dark-mode".into())
            .spawn(move || {
                loop {
                    let d = theme::system_dark();
                    st.lock().unwrap().system_dark = d;
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
            })
            .expect("spawn dark-mode thread");
    }
    if let Some(l) = instance {
        let w = win.clone();
        let h = hub.clone();
        single::listen(l, move |k| match k {
            knock::Knock::Show => w.show(),
            knock::Knock::Send(paths) => h.send_files_to_best_phone(paths),
        });
    }

    #[cfg(target_os = "linux")]
    {
        let h = hub.clone();
        let st = hub.state.clone();
        mpris::spawn(h, move || st.lock().map(|s| s.settings.media_keys).unwrap_or(false));
    }
    let update = app::new_update_state();
    app::start_update_timer(update.clone(), win.clone(), hub.clone());
    let tray_ok = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    {
        // The Windows tray lives on this (UI) thread; eframe's loop pumps its messages.
        let tray = tray::Tray { hub: hub.clone(), window: win.clone(), update: update.clone() };
        tray_ok.store(tray::start(tray), Ordering::Relaxed);
    }
    #[cfg(target_os = "linux")]
    {
        let tray = tray::Tray { hub: hub.clone(), window: win.clone(), update: update.clone() };
        let ok = tray_ok.clone();
        rt.spawn(async move {
            use ksni::TrayMethods;
            // At login the tray host (GNOME's AppIndicator, KDE's panel) often starts after us;
            // assume it will come, so ksni registers as soon as it appears instead of failing.
            match tray.assume_sni_available(true).spawn().await {
                Ok(handle) => {
                    ok.store(true, Ordering::Relaxed);
                    // Refresh tooltip/menu state now and then.
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        if handle.update(|_| {}).await.is_none() {
                            break;
                        }
                    }
                }
                Err(e) => eprintln!("tray unavailable: {e}"),
            }
        });
    }

    // Kept to save the latest settings on exit (the hub writes them at most twice a second).
    let hub_state = hub.state.clone();
    let icon = eframe::egui::IconData { rgba: theme::icon_rgba(128), width: 128, height: 128 };
    // The system's own title bar (move, minimize, maximize, close behave like every other
    // app), a roomy first size that is centred on the screen. `app::fit_to_screen` shrinks
    // it on small screens and centres it where the platform doesn't do so by itself.
    let options = eframe::NativeOptions {
        centered: true,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([app::DEFAULT_SIZE.0, app::DEFAULT_SIZE.1])
            .with_min_inner_size([app::MIN_SIZE.0, app::MIN_SIZE.1])
            .with_title("HeadsetBridge")
            // Windows keeps its own title bar; elsewhere we draw a GNOME-style one (GNOME draws
            // a plain square frame for apps like this).
            .with_decorations(cfg!(windows))
            .with_transparent(true)
            .with_app_id("app.headsetbridge")
            .with_icon(icon),
        ..Default::default()
    };
    // Opens the window; when it was closed into the tray, waits until the tray (or a second
    // launch) asks for it and opens a fresh one. Anything else ends the app.
    // Started at login with "keep running" on: stay in the tray, no window, once the tray is up.
    let mut start_invisible = false;
    if minimized && settings_close_to_tray {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !tray_ok.load(Ordering::Relaxed) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if tray_ok.load(Ordering::Relaxed) {
            if cfg!(windows) {
                // Windows: the tray only answers while the window's message loop runs, so open
                // the window invisible instead of waiting without one.
                start_invisible = true;
            } else {
                win.hide();
            }
        }
    }
    let mut first = true;
    loop {
        if first && win.is_hidden() && !win.wait_for_show() {
            break;
        }
        let (hub, tray_ok, w, update) = (hub.clone(), tray_ok.clone(), win.clone(), update.clone());
        let start_min = first && minimized && !start_invisible;
        let mut opts = options.clone();
        // Open where the window was last (size and maximized everywhere; position where the
        // desktop allows apps to place windows: Windows and X11, not Wayland).
        if let Some(g) = hub_state.lock().ok().and_then(|s| s.settings.window) {
            let (w, h) = (g.w.max(app::MIN_SIZE.0), g.h.max(app::MIN_SIZE.1));
            opts.viewport = opts.viewport.with_inner_size([w, h]).with_maximized(g.maximized);
            if let (Some(x), Some(y)) = (g.x, g.y) {
                opts.viewport = opts.viewport.with_position([x, y]);
                opts.centered = false;
            }
        }
        if first && start_invisible {
            opts.viewport = opts.viewport.with_visible(false);
        }
        let result = eframe::run_native(
            "HeadsetBridge",
            opts,
            Box::new(move |cc| {
                w.attach(cc.egui_ctx.clone());
                if start_min {
                    cc.egui_ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(true));
                }
                Ok(Box::new(app::App::new(cc, hub, tray_ok, w, update)))
            }),
        );
        win.detach();
        first = false;
        if let Err(e) = result {
            eprintln!("window: {e}");
            break;
        }
        if !win.is_hidden() || !win.wait_for_show() {
            break;
        }
    }
    // The window is gone: stop background work without waiting on it for long, put the PC's
    // sound back if we muted it, and exit, so nothing keeps running after the X.
    drop(_guard);
    rt.shutdown_timeout(std::time::Duration::from_secs(1));
    let last = hub_state.lock().map(|s| s.settings.clone());
    if let Ok(s) = last {
        let _ = s.save(&settings::config_dir().join("settings.json"));
    }
    pc_capture::recover_stale_mute(&settings::config_dir());
    std::process::exit(0);
}
