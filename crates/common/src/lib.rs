//! Shared between the always-on recorder and the clip library app:
//! settings, file locations, game names, the favourites database and autostart.

pub mod config;
pub mod db;
pub mod games;
pub mod hotkeys;
pub mod paths;
pub mod status;

pub use config::*;

use std::path::{Path, PathBuf};

/// Name of the per-user mutex the recorder holds while it runs.
pub const RECORDER_MUTEX: &str = "Local\\ClipperRecorderSingleInstance";

/// Folder (inside the clips folder) where exports for Discord are written.
pub const EXPORTS_DIR: &str = "_exports";

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Clipper";

/// Adds or removes the recorder from "start with Windows".
pub fn set_autostart(enabled: bool, recorder_exe: &Path) -> anyhow::Result<()> {
    use winreg::enums::*;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(RUN_KEY)?;
    if enabled {
        key.set_value(RUN_VALUE, &format!("\"{}\" --autostart", recorder_exe.display()))?;
    } else {
        let _ = key.delete_value(RUN_VALUE);
    }
    Ok(())
}

pub fn autostart_enabled() -> bool {
    use winreg::enums::*;
    winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        .is_ok()
}

/// Finds ffmpeg/ffprobe: configured path, next to our exe, then PATH.
pub fn find_tool(cfg: &Config, name: &str) -> PathBuf {
    let exe = format!("{name}.exe");
    if let Some(p) = cfg.ffmpeg_path.as_ref().filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        // Allow pointing at either ffmpeg.exe or its folder.
        let dir = if p.is_dir() { p } else { p.parent().map(Path::to_path_buf).unwrap_or_default() };
        let candidate = dir.join(&exe);
        if candidate.exists() {
            return candidate;
        }
    }
    if let Ok(me) = std::env::current_exe() {
        if let Some(dir) = me.parent() {
            for c in [dir.join(&exe), dir.join("ffmpeg").join(&exe)] {
                if c.exists() {
                    return c;
                }
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let c = dir.join(&exe);
            if c.exists() {
                return resolve_scoop_shim(&c, name).unwrap_or(c);
            }
        }
    }
    PathBuf::from(exe)
}

/// Scoop installs a small launcher ("shim") that starts the real exe as a second
/// process. Read the real path from `<name>.shim` so we run ffmpeg directly.
fn resolve_scoop_shim(found: &Path, name: &str) -> Option<PathBuf> {
    let shim = found.with_file_name(format!("{name}.shim"));
    let text = std::fs::read_to_string(shim).ok()?;
    let line = text.lines().find(|l| l.trim_start().starts_with("path"))?;
    let real = PathBuf::from(line.split_once('=')?.1.trim().trim_matches('"'));
    real.exists().then_some(real)
}

/// Sibling executable in the same folder as the running exe.
pub fn sibling_exe(name: &str) -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let p = me.parent()?.join(format!("{name}.exe"));
    p.exists().then_some(p)
}
