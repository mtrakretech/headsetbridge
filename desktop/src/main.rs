//! HeadsetBridge desktop: receives phone audio and plays it through PipeWire.
mod drift;
mod player;
mod receiver;
mod settings;

use std::sync::Arc;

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
    } else {
        eprintln!("GUI arrives in Task 9; run with --headless for now");
    }
}
