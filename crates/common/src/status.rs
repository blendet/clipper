use serde::{Deserialize, Serialize};

use crate::paths;

/// Written by the recorder whenever its state changes, read by the library.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecorderStatus {
    /// "recording", "off", "starting" or "error"
    pub state: String,
    pub message: String,
    /// Seconds currently held in the replay buffer.
    pub buffered_seconds: f64,
    pub capture_backend: String,
    pub audio_tracks: Vec<String>,
    pub pid: u32,
    pub last_clip: Option<String>,
    /// Hotkeys that could not be registered, e.g. "F8: used by another program".
    pub hotkey_errors: Vec<String>,
}

impl RecorderStatus {
    pub fn write(&self) {
        let path = paths::status_file();
        let _ = std::fs::create_dir_all(paths::data_dir());
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_string(self).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn read() -> Option<RecorderStatus> {
        serde_json::from_str(&std::fs::read_to_string(paths::status_file()).ok()?).ok()
    }
}

/// Small bits of state the recorder remembers between runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecorderState {
    /// Unix seconds of the last "old clips" reminder.
    pub last_old_clip_notice: i64,
}

impl RecorderState {
    pub fn load() -> Self {
        std::fs::read_to_string(paths::state_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(paths::data_dir());
        let _ = std::fs::write(paths::state_file(), serde_json::to_string(self).unwrap_or_default());
    }
}
