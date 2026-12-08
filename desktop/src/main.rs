//! HeadsetBridge desktop: receives phone audio and plays it through PipeWire.
mod app;
mod drift;
mod player;
mod receiver;
mod settings;

use std::sync::{Arc, OnceLock};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|a| a == "--headless");
    let auto_approve = args.iter().any(|a| a == "--auto-approve");
    let settings = settings::Settings::load(&settings::config_dir().join("settings.json"));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime");

    if headless {
        rt.block_on(async {
            let hub = receiver::Hub::start(settings, auto_approve, Arc::new(|| {}));
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            eprintln!("HeadsetBridge listening on UDP {}", hub.state.lock().unwrap().port);
            let _ = tokio::signal::ctrl_c().await;
        });
        return;
    }

    let _guard = rt.enter();
    let ctx_cell: Arc<OnceLock<eframe::egui::Context>> = Arc::new(OnceLock::new());
    let repaint_ctx = ctx_cell.clone();
    let hub = receiver::Hub::start(
        settings.clone(),
        auto_approve,
        Arc::new(move || {
            if let Some(c) = repaint_ctx.get() {
                c.request_repaint();
            }
        }),
    );
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([440.0, 560.0]).with_title("HeadsetBridge").with_app_id("app.headsetbridge"),
        ..Default::default()
    };
    let result = eframe::run_native(
        "HeadsetBridge",
        options,
        Box::new(move |cc| {
            let _ = ctx_cell.set(cc.egui_ctx.clone());
            Ok(Box::new(app::App::new(hub, settings)))
        }),
    );
    if let Err(e) = result {
        eprintln!("window: {e}");
    }
}
