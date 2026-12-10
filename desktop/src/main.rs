//! HeadsetBridge desktop: receives phone audio and plays it through PipeWire.
mod alerts;
mod app;
mod autostart;
mod discovery;
mod drift;
mod icons;
mod media;
mod notes;
mod pc_capture;
mod player;
mod receiver;
mod settings;
mod single;
mod theme;
mod text;
mod tray;
mod update;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|a| a == "--headless");
    // Dev-only: trust every phone without asking (never in release builds).
    let auto_approve = cfg!(debug_assertions) && args.iter().any(|a| a == "--auto-approve");
    let minimized = args.iter().any(|a| a == "--minimized");
    // One copy per user. After an update the new binary waits for the old one to exit.
    let wait = if args.iter().any(|a| a == "--after-update") { std::time::Duration::from_secs(10) } else { std::time::Duration::ZERO };
    let instance = match single::claim(&single::socket_path(), wait) {
        Ok(single::Claim::First(l)) => Some(l),
        Ok(single::Claim::AlreadyRunning) => {
            eprintln!("HeadsetBridge is already running; showing its window.");
            return;
        }
        Err(e) => {
            eprintln!("single-instance check failed: {e}");
            None
        }
    };
    let settings = settings::Settings::load(&settings::config_dir().join("settings.json"));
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
    let ctx_cell: Arc<OnceLock<eframe::egui::Context>> = Arc::new(OnceLock::new());
    let repaint_ctx = ctx_cell.clone();
    let hub = receiver::Hub::start(
        settings.clone(),
        auto_approve,
        Arc::new(move || {
            // Audio threads ask for redraws many times a second; skip them while minimized.
            if let Some(c) = repaint_ctx.get() {
                if !c.input(|i| i.viewport().minimized.unwrap_or(false)) {
                    c.request_repaint();
                }
            }
        }),
    );
    // App-menu launcher pointing at this binary, so HeadsetBridge shows up in Activities.
    if let (Some(dir), Ok(exe)) = (autostart::applications_dir(), std::env::current_exe()) {
        let _ = autostart::install_launcher(&dir, &exe);
    }
    if let (Some(dir), Ok(exe)) = (autostart::autostart_dir(), std::env::current_exe()) {
        let _ = autostart::refresh(&dir, &exe);
    }
    if let Some(icons) = autostart::icons_dir() {
        for size in [64, 128, 256] {
            let _ = autostart::install_icon(&icons, size, &theme::icon_rgba(size));
        }
    }

    if let Some(l) = instance {
        let ctx = ctx_cell.clone();
        single::listen(l, move || {
            if let Some(c) = ctx.get() {
                tray::show_window(c);
            }
        });
    }

    let quitting = Arc::new(AtomicBool::new(false));
    let tray_ok = Arc::new(AtomicBool::new(false));
    {
        let tray = tray::Tray { state: hub.state.clone(), cmds: hub.cmds.clone(), ctx: ctx_cell.clone(), quitting: quitting.clone() };
        let ok = tray_ok.clone();
        rt.spawn(async move {
            use ksni::TrayMethods;
            match tray.spawn().await {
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
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([920.0, 640.0])
            .with_min_inner_size([760.0, 520.0])
            .with_title("HeadsetBridge")
            .with_decorations(false)
            .with_transparent(true)
            .with_app_id("app.headsetbridge")
            .with_icon(icon),
        ..Default::default()
    };
    let result = eframe::run_native(
        "HeadsetBridge",
        options,
        Box::new(move |cc| {
            let _ = ctx_cell.set(cc.egui_ctx.clone());
            if minimized {
                cc.egui_ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(true));
            }
            Ok(Box::new(app::App::new(cc, hub, tray_ok, quitting)))
        }),
    );
    if let Err(e) = result {
        eprintln!("window: {e}");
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
