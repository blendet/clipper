use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::paths;

/// Everything the user can change. Stored as JSON in %APPDATA%\Clipper\config.json.
/// Every field has a default, so an older or hand-edited file still loads.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// The replay buffer on/off switch. Only the user changes this; it is saved
    /// to disk and restored on every start, so it never silently turns itself off.
    pub recording_enabled: bool,
    pub clips_dir: PathBuf,
    /// How many seconds the replay buffer keeps. Longest clip you can save.
    pub buffer_seconds: u32,
    /// Each hotkey saves a different length, e.g. Alt+F9 = 30 s, Alt+F10 = 60 s.
    pub hotkeys: Vec<HotkeyBinding>,
    pub video: VideoSettings,
    pub audio: AudioSettings,
    /// Play a short sound the moment the save hotkey is pressed.
    pub save_sound: bool,
    /// Show a Windows notification once a clip is written. Off by default: Windows
    /// holds notifications back while a game is fullscreen, so they arrive late.
    /// Errors are always shown.
    pub notify_on_save: bool,
    /// Clips older than this many days trigger a "you might want to clean up" reminder. 0 = never.
    pub old_clip_days: u32,
    pub start_with_windows: bool,
    /// Optional path to ffmpeg.exe (or its folder). Empty = look next to the app, then PATH.
    pub ffmpeg_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HotkeyBinding {
    /// e.g. "Alt+F10", "Ctrl+Shift+F9", "F8"
    pub keys: String,
    pub seconds: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VideoSettings {
    /// "wgc" = Windows Graphics Capture (default), "dda" = Desktop Duplication.
    pub capture: String,
    /// 0 = primary monitor, 1 = second monitor, ...
    pub monitor: u32,
    /// Output size. Games at another resolution (e.g. 1280x960 stretched) are scaled to this.
    pub width: u32,
    pub height: u32,
    /// "stretch" fills the frame (how stretched-res looks on your screen), "fit" adds black bars.
    pub fit: String,
    pub fps: u32,
    /// "high", "balanced" or "small".
    pub quality: String,
    /// "h264" (plays everywhere, incl. Discord) or "hevc" (smaller files).
    pub codec: String,
    pub capture_cursor: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AudioSettings {
    /// Put voice-chat apps on their own track, separate from game audio.
    pub separate_voice_chat: bool,
    /// Process names treated as voice chat.
    pub voice_apps: Vec<String>,
    pub record_mic: bool,
    /// Mic volume in the "everything" mix, 0-200 %.
    pub mic_volume: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            recording_enabled: true,
            clips_dir: paths::default_clips_dir(),
            buffer_seconds: 120,
            hotkeys: vec![
                HotkeyBinding { keys: "Alt+F9".into(), seconds: 30 },
                HotkeyBinding { keys: "Alt+F10".into(), seconds: 60 },
                HotkeyBinding { keys: "Alt+F11".into(), seconds: 120 },
            ],
            video: VideoSettings::default(),
            audio: AudioSettings::default(),
            save_sound: true,
            notify_on_save: false,
            old_clip_days: 30,
            start_with_windows: true,
            ffmpeg_path: None,
        }
    }
}

impl Default for HotkeyBinding {
    fn default() -> Self {
        Self { keys: "Alt+F10".into(), seconds: 60 }
    }
}

impl Default for VideoSettings {
    fn default() -> Self {
        Self {
            capture: "wgc".into(),
            monitor: 0,
            width: 1920,
            height: 1080,
            fit: "stretch".into(),
            fps: 60,
            quality: "balanced".into(),
            codec: "h264".into(),
            capture_cursor: true,
        }
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            separate_voice_chat: true,
            voice_apps: vec!["Discord.exe".into(), "DiscordPTB.exe".into(), "DiscordCanary.exe".into()],
            record_mic: true,
            mic_volume: 100,
        }
    }
}

impl VideoSettings {
    /// (constant-quality value, peak bitrate in Mbit/s) for the NVENC encoder.
    pub fn rate(&self) -> (u32, u32) {
        let (cq, peak) = match self.quality.as_str() {
            "high" => (19, 50),
            "small" => (27, 20),
            _ => (23, 35),
        };
        // Scale the peak with pixel rate relative to 1080p60.
        let scale = (self.width as f64 * self.height as f64 * self.fps as f64) / (1920.0 * 1080.0 * 60.0);
        (cq, ((peak as f64) * scale.clamp(0.3, 3.0)).round() as u32)
    }

    /// Settings that require restarting the capture process when changed.
    pub fn capture_key(&self) -> String {
        format!(
            "{}|{}|{}x{}|{}|{}|{}|{}|{}",
            self.capture, self.monitor, self.width, self.height, self.fit, self.fps, self.quality, self.codec, self.capture_cursor
        )
    }
}

impl Config {
    pub fn load() -> Config {
        let path = paths::config_file();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    cfg
                }
                Err(_) => {
                    // Keep the broken file for the user to look at, start from defaults.
                    let _ = std::fs::copy(&path, path.with_extension("json.bad"));
                    let cfg = Config::default();
                    let _ = cfg.save();
                    cfg
                }
            },
            Err(_) => {
                let cfg = Config::default();
                let _ = cfg.save();
                cfg
            }
        }
    }

    /// Atomic save: write a temp file then rename, so a crash never leaves half a file.
    pub fn save(&self) -> anyhow::Result<()> {
        let path = paths::config_file();
        std::fs::create_dir_all(paths::config_dir())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn sanitize(&mut self) {
        self.buffer_seconds = self.buffer_seconds.clamp(10, 1200);
        self.video.fps = self.video.fps.clamp(15, 240);
        self.video.width = self.video.width.clamp(320, 7680) & !1;
        self.video.height = self.video.height.clamp(240, 4320) & !1;
        self.audio.mic_volume = self.audio.mic_volume.min(200);
        for h in &mut self.hotkeys {
            h.seconds = h.seconds.clamp(5, self.buffer_seconds);
        }
        if self.clips_dir.as_os_str().is_empty() {
            self.clips_dir = paths::default_clips_dir();
        }
    }

    /// Rough RAM used by the replay buffer, in MB (video peak + 3 audio tracks).
    pub fn estimated_buffer_mb(&self) -> u32 {
        let (_, peak) = self.video.rate();
        // Typical gameplay averages ~60 % of the peak.
        let video = peak as f64 * 0.6 / 8.0 * self.buffer_seconds as f64;
        let audio = 48000.0 * 2.0 * 2.0 * 3.0 / 1_000_000.0 * self.buffer_seconds as f64;
        (video + audio).round() as u32
    }
}
