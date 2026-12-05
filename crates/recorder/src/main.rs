//! Clipper recorder: the small always-on part. Starts with Windows, sits in the tray,
//! keeps the last few minutes of gameplay in RAM and saves a clip when you press a hotkey.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod buffer;
mod engine;
mod hotkeys;
mod icons;
mod logger;
mod oldclips;
mod save;
mod tray;
mod video;
mod winutil;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::CreateMutexW;

fn main() {
    logger::init();

    // Only one recorder at a time.
    let name = winutil::wide(clipper_common::RECORDER_MUTEX);
    let _mutex = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) };
    let save_arg = std::env::args().skip_while(|a| a != "--save").nth(1).and_then(|s| s.parse::<u32>().ok());
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // `clipper-recorder --save 60` tells the running recorder to save a clip.
        if let Some(secs) = save_arg {
            log::info!("forwarding save request ({secs} s) to running recorder");
            tray::send_save(secs);
            return;
        }
        log::info!("recorder already running, exiting");
        // Second launch (e.g. double-clicked again): open the library instead.
        if std::env::args().all(|a| a != "--autostart") {
            if let Some(exe) = clipper_common::sibling_exe("clipper-library") {
                let _ = std::process::Command::new(exe).spawn();
            }
        }
        return;
    }

    std::panic::set_hook(Box::new(|info| {
        log::error!("panic: {info}");
    }));

    let cfg = clipper_common::Config::load();
    log::info!("Clipper recorder {} starting, clips in {}", env!("CARGO_PKG_VERSION"), cfg.clips_dir.display());
    let _ = std::fs::remove_dir_all(clipper_common::paths::temp_dir());
    tray::apply_autostart(&cfg);

    let engine = engine::Engine::new(cfg);
    video::spawn(engine.clone());
    audio::spawn(engine.clone());

    if let Err(e) = tray::run(engine.clone()) {
        log::error!("tray failed: {e}");
    }
    engine.shutdown.store(true, std::sync::atomic::Ordering::SeqCst);
    engine.kill_capture();
    let mut st = engine.status();
    st.state = "off".into();
    st.message = "Recorder is not running".into();
    st.write();
    log::info!("recorder stopped");
}
