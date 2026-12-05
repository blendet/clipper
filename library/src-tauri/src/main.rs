//! Clipper library: browse clips per game, play them, share them to Discord, change settings.
//! Runs only while its window is open; closing it ends the process (the recorder keeps going).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clips;
mod export;
mod hotkey;
mod trim;

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clipper_common::{status::RecorderStatus, Config};
use serde::Serialize;
use tauri::{Emitter, Manager, State};
use tokio::sync::Semaphore;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DETACHED_PROCESS: u32 = 0x0000_0008;

struct AppState {
    thumbs: Arc<Semaphore>,
    launch_args: Mutex<Vec<String>>,
}

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct Overview {
    config: Config,
    status: Option<RecorderStatus>,
    recorder_running: bool,
    recorder_found: bool,
    ffmpeg_found: bool,
    estimated_buffer_mb: u32,
    autostart: bool,
}

fn recorder_running() -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    let name: Vec<u16> = clipper_common::RECORDER_MUTEX.encode_utf16().chain(Some(0)).collect();
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

#[tauri::command]
fn overview() -> Overview {
    let config = Config::load();
    let ffmpeg = clipper_common::find_tool(&config, "ffmpeg");
    Overview {
        estimated_buffer_mb: config.estimated_buffer_mb(),
        ffmpeg_found: ffmpeg.is_absolute() && ffmpeg.exists(),
        recorder_found: clipper_common::sibling_exe("clipper-recorder").is_some(),
        autostart: clipper_common::autostart_enabled(),
        status: RecorderStatus::read(),
        recorder_running: recorder_running(),
        config,
    }
}

#[tauri::command]
fn launch_args(state: State<AppState>) -> Vec<String> {
    std::mem::take(&mut *state.launch_args.lock().unwrap())
}

#[tauri::command]
async fn list_clips(app: tauri::AppHandle) -> CmdResult<Vec<clips::Clip>> {
    let cfg = Config::load();
    allow_dir(&app, &cfg.clips_dir);
    tauri::async_runtime::spawn_blocking(move || clips::list(&cfg)).await.map_err(err)?.map_err(err)
}

/// Makes (or returns the cached) thumbnail for a clip.
#[tauri::command]
async fn thumbnail(path: String, state: State<'_, AppState>) -> CmdResult<String> {
    let out = clips::thumb_path(&path).ok_or("clip not found")?;
    if out.exists() {
        return Ok(out.display().to_string());
    }
    let _permit = state.thumbs.clone().acquire_owned().await.map_err(err)?;
    let cfg = Config::load();
    let out2 = out.clone();
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<()> {
        std::fs::create_dir_all(clipper_common::paths::thumbs_dir()).map_err(err)?;
        let ffmpeg = clipper_common::find_tool(&cfg, "ffmpeg");
        let duration = clips::mp4_duration(Path::new(&path)).unwrap_or(0.0);
        let at = if duration > 4.0 { duration * 0.4 } else { 0.0 };
        let status = std::process::Command::new(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-y", "-ss", &format!("{at:.2}"), "-i", &path])
            .args(["-frames:v", "1", "-vf", "scale=480:-2", "-q:v", "4"])
            .arg(&out2)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(err)?;
        if status.success() && out2.exists() {
            Ok(())
        } else {
            Err("thumbnail failed".into())
        }
    })
    .await
    .map_err(err)??;
    Ok(out.display().to_string())
}

/// Game folder name -> icon PNG path, for games whose icon the recorder has saved.
#[tauri::command]
fn game_icons() -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    if let Ok(entries) = std::fs::read_dir(clipper_common::paths::icons_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("png") {
                if let Some(stem) = p.file_stem() {
                    map.insert(stem.to_string_lossy().to_string(), p.display().to_string());
                }
            }
        }
    }
    map
}

#[tauri::command]
fn set_favorite(path: String, favorite: bool) -> CmdResult<()> {
    clips::set_favorite(&path, favorite).map_err(err)
}

/// Moves clips to the Recycle Bin (never deletes permanently).
#[tauri::command]
fn delete_clips(paths: Vec<String>) -> CmdResult<()> {
    trash::delete_all(&paths).map_err(err)?;
    clips::forget(&paths);
    Ok(())
}

#[tauri::command]
fn rename_clip(path: String, name: String) -> CmdResult<String> {
    let clean = clipper_common::games::sanitize_folder(&name);
    if clean.is_empty() {
        return Err("Name can't be empty".into());
    }
    let old = PathBuf::from(&path);
    let new = old.with_file_name(format!("{clean}.mp4"));
    if new.exists() && new != old {
        return Err("A clip with that name already exists".into());
    }
    std::fs::rename(&old, &new).map_err(err)?;
    let new_s = new.display().to_string();
    clips::renamed(&path, &new_s).map_err(err)?;
    Ok(new_s)
}

#[tauri::command]
fn reveal(path: String) {
    let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{path}\"")).spawn();
}

#[tauri::command]
fn open_path(path: String) {
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

#[tauri::command]
fn open_clips_folder() {
    let cfg = Config::load();
    let _ = std::fs::create_dir_all(&cfg.clips_dir);
    let _ = std::process::Command::new("explorer").arg(&cfg.clips_dir).spawn();
}

/// Puts the file on the clipboard like Explorer's "Copy", so Ctrl+V in Discord uploads it.
#[tauri::command]
fn copy_file(path: String) -> CmdResult<()> {
    let _clip = clipboard_win::Clipboard::new_attempts(10).map_err(|e| format!("Clipboard busy: {e}"))?;
    clipboard_win::raw::set_file_list(&[path.as_str()]).map_err(|e| format!("Could not copy: {e}"))
}

#[tauri::command]
async fn clip_tracks(path: String) -> CmdResult<Vec<export::TrackInfo>> {
    let cfg = Config::load();
    tauri::async_runtime::spawn_blocking(move || export::tracks(&cfg, &path)).await.map_err(err)?.map_err(err)
}

#[tauri::command]
async fn export_clip(app: tauri::AppHandle, path: String, options: export::ExportOptions) -> CmdResult<export::ExportResult> {
    let cfg = Config::load();
    tauri::async_runtime::spawn_blocking(move || export::export(&app, &cfg, &path, &options)).await.map_err(err)?.map_err(err)
}

/// Waits for the user to press a key combination for a save hotkey (see hotkey.rs).
#[tauri::command]
async fn capture_hotkey() -> CmdResult<hotkey::Captured> {
    // Whatever the recorder holds right now counts as ours, not "taken by another program".
    let own: Vec<String> = Config::load().hotkeys.into_iter().map(|h| h.keys).collect();
    tauri::async_runtime::spawn_blocking(move || hotkey::capture(&own, 15_000)).await.map_err(err)
}

#[tauri::command]
fn cancel_hotkey_capture() {
    hotkey::cancel();
}

/// Keeps [start, end] of a clip. Returns the trimmed clip's path.
#[tauri::command]
async fn trim_clip(path: String, start: f64, end: f64, replace: bool) -> CmdResult<String> {
    let cfg = Config::load();
    tauri::async_runtime::spawn_blocking(move || trim::trim(&cfg, &path, start, end, replace)).await.map_err(err)?.map_err(|e| format!("{e:#}"))
}

/// Frame strip for the trim timeline.
#[tauri::command]
async fn trim_strip(path: String) -> CmdResult<String> {
    let cfg = Config::load();
    tauri::async_runtime::spawn_blocking(move || trim::strip(&cfg, &path)).await.map_err(err)?.map_err(err)
}

#[tauri::command]
fn save_config(config: Config) -> CmdResult<Config> {
    let mut cfg = config;
    cfg.sanitize();
    cfg.save().map_err(err)?;
    if let Some(rec) = clipper_common::sibling_exe("clipper-recorder") {
        clipper_common::set_autostart(cfg.start_with_windows, &rec).map_err(err)?;
    }
    Ok(cfg)
}

#[tauri::command]
fn default_clips_dir() -> String {
    clipper_common::paths::default_clips_dir().display().to_string()
}

#[tauri::command]
fn start_recorder() -> CmdResult<()> {
    let exe = clipper_common::sibling_exe("clipper-recorder").ok_or("clipper-recorder.exe not found next to the library")?;
    std::process::Command::new(exe).creation_flags(DETACHED_PROCESS).spawn().map_err(err)?;
    Ok(())
}

fn allow_dir(app: &tauri::AppHandle, dir: &Path) {
    let _ = app.asset_protocol_scope().allow_directory(dir, true);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // Opened again (tray click, notification): focus the window and pass the arguments on.
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
            let _ = app.emit("launch-args", argv.into_iter().skip(1).collect::<Vec<_>>());
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { thumbs: Arc::new(Semaphore::new(3)), launch_args: Mutex::new(args) })
        .setup(|app| {
            let cfg = Config::load();
            allow_dir(app.handle(), &cfg.clips_dir);
            allow_dir(app.handle(), &clipper_common::paths::thumbs_dir());
            allow_dir(app.handle(), &clipper_common::paths::icons_dir());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            overview,
            launch_args,
            list_clips,
            game_icons,
            thumbnail,
            set_favorite,
            delete_clips,
            rename_clip,
            reveal,
            open_path,
            open_clips_folder,
            copy_file,
            clip_tracks,
            export_clip,
            capture_hotkey,
            cancel_hotkey_capture,
            trim_clip,
            trim_strip,
            save_config,
            default_clips_dir,
            start_recorder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Clipper");
}
