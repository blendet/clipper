use std::path::PathBuf;

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// CLIPPER_HOME (for testing) keeps settings and data in one separate folder.
fn home_override() -> Option<PathBuf> {
    std::env::var_os("CLIPPER_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// %APPDATA%\Clipper: settings live here.
pub fn config_dir() -> PathBuf {
    home_override().map(|h| h.join("config")).unwrap_or_else(|| env_dir("APPDATA").join("Clipper"))
}

/// %LOCALAPPDATA%\Clipper: logs, status, database, thumbnails, temp files.
pub fn data_dir() -> PathBuf {
    home_override().map(|h| h.join("data")).unwrap_or_else(|| env_dir("LOCALAPPDATA").join("Clipper"))
}

pub fn config_file() -> PathBuf {
    config_dir().join("config.json")
}

pub fn status_file() -> PathBuf {
    data_dir().join("status.json")
}

pub fn state_file() -> PathBuf {
    data_dir().join("state.json")
}

pub fn db_file() -> PathBuf {
    data_dir().join("library.db")
}

pub fn thumbs_dir() -> PathBuf {
    data_dir().join("thumbs")
}

/// Game icons, one PNG per game folder name, taken from the game's .exe.
pub fn icons_dir() -> PathBuf {
    data_dir().join("icons")
}

pub fn game_icon(game_folder: &str) -> PathBuf {
    icons_dir().join(format!("{game_folder}.png"))
}

pub fn temp_dir() -> PathBuf {
    data_dir().join("tmp")
}

pub fn log_file(name: &str) -> PathBuf {
    data_dir().join(format!("{name}.log"))
}

/// The user's Videos folder (follows OneDrive / moved folders), plus "Clipper".
pub fn default_clips_dir() -> PathBuf {
    use winreg::enums::*;
    let videos = winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders")
        .and_then(|k| k.get_value::<String, _>("My Video"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| env_dir("USERPROFILE").join("Videos"));
    videos.join("Clipper")
}
