//! Shared state between the tray thread, the capture threads and clip saving.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use clipper_common::{status::RecorderStatus, Config};

use crate::buffer::{AudioRing, VideoRing};
use crate::winutil::KillJob;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Track {
    Game = 0,
    Voice = 1,
    Mic = 2,
}

impl Track {
    pub const ALL: [Track; 3] = [Track::Game, Track::Voice, Track::Mic];
    pub fn label(self, separate_voice: bool) -> &'static str {
        match self {
            Track::Game if separate_voice => "Game & PC audio",
            Track::Game => "Game & PC audio (incl. voice chat)",
            Track::Voice => "Voice chat",
            Track::Mic => "Microphone",
        }
    }
}

pub struct Notice {
    pub title: String,
    pub text: String,
    pub error: bool,
    /// Clicking the notification opens the library with this argument.
    pub open_library: Option<String>,
}

#[derive(Default)]
pub struct VideoStatus {
    pub running: bool,
    pub backend: String,
    pub last_error: String,
    pub last_frame: Option<Instant>,
    pub consecutive_failures: u32,
    /// True when the capture sends frames continuously (so a pause means it is stuck).
    pub constant_rate: bool,
    pub started: Option<Instant>,
}

pub struct Engine {
    pub cfg: RwLock<Config>,
    pub enabled: AtomicBool,
    pub shutdown: AtomicBool,
    pub video: Mutex<VideoRing>,
    pub audio: [Mutex<AudioRing>; 3],
    /// Bumped to make the capture process restart with new settings.
    pub video_gen: AtomicU64,
    /// Bumped to make audio capture restart (settings changed, voice app appeared...).
    pub audio_gen: AtomicU64,
    /// Root process id of the voice chat app (Discord), 0 if not running.
    pub voice_pid: AtomicU32,
    pub video_status: Mutex<VideoStatus>,
    pub child: Mutex<Option<std::process::Child>>,
    pub job: Option<KillJob>,
    pub notices: Mutex<Vec<Notice>>,
    /// The tray window, so worker threads can wake it up.
    pub hwnd: AtomicIsize,
    pub last_clip: Mutex<Option<String>>,
    pub fps: AtomicU32,
    /// Hotkeys that failed to register, shown in the library's Settings.
    pub hotkey_errors: Mutex<Vec<String>>,
}

pub type Shared = Arc<Engine>;

impl Engine {
    pub fn new(cfg: Config) -> Shared {
        let secs = cfg.buffer_seconds as f64;
        Arc::new(Engine {
            enabled: AtomicBool::new(cfg.recording_enabled),
            fps: AtomicU32::new(cfg.video.fps),
            cfg: RwLock::new(cfg),
            shutdown: AtomicBool::new(false),
            video: Mutex::new(VideoRing::new(secs)),
            audio: [Mutex::new(AudioRing::new(secs)), Mutex::new(AudioRing::new(secs)), Mutex::new(AudioRing::new(secs))],
            video_gen: AtomicU64::new(0),
            audio_gen: AtomicU64::new(0),
            voice_pid: AtomicU32::new(0),
            video_status: Mutex::new(VideoStatus::default()),
            child: Mutex::new(None),
            job: KillJob::new(),
            notices: Mutex::new(Vec::new()),
            hwnd: AtomicIsize::new(0),
            last_clip: Mutex::new(None),
            hotkey_errors: Mutex::new(Vec::new()),
        })
    }

    pub fn config(&self) -> Config {
        self.cfg.read().unwrap().clone()
    }

    pub fn is_on(&self) -> bool {
        self.enabled.load(Ordering::SeqCst) && !self.shutdown.load(Ordering::SeqCst)
    }

    /// Which audio tracks are recorded with the current settings.
    pub fn track_wanted(&self, t: Track) -> bool {
        let c = self.cfg.read().unwrap();
        match t {
            Track::Game => true,
            Track::Voice => c.audio.separate_voice_chat,
            Track::Mic => c.audio.record_mic,
        }
    }

    pub fn kill_capture(&self) {
        if let Some(child) = self.child.lock().unwrap().as_mut() {
            let _ = child.kill();
        }
    }

    pub fn clear_buffers(&self) {
        self.video.lock().unwrap().clear();
        for a in &self.audio {
            a.lock().unwrap().clear();
        }
    }

    /// Turns the replay buffer on or off and remembers the choice on disk.
    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
        {
            let mut c = self.cfg.write().unwrap();
            c.recording_enabled = on;
            if let Err(e) = c.save() {
                log::error!("could not save settings: {e}");
            }
        }
        if !on {
            self.kill_capture();
            self.audio_gen.fetch_add(1, Ordering::SeqCst);
            self.clear_buffers();
        }
        log::info!("recording {}", if on { "enabled" } else { "disabled" });
    }

    /// Applies settings changed in the library. Only restarts what actually changed.
    pub fn apply_config(&self, new: Config) {
        let old = self.config();
        if old == new {
            return;
        }
        log::info!("settings changed, applying");
        let secs = new.buffer_seconds as f64;
        self.video.lock().unwrap().max_seconds = secs;
        for a in &self.audio {
            a.lock().unwrap().max_seconds = secs;
        }
        self.fps.store(new.video.fps, Ordering::SeqCst);
        let restart_video = old.video.capture_key() != new.video.capture_key() || old.ffmpeg_path != new.ffmpeg_path;
        let restart_audio = old.audio != new.audio;
        let enabled_changed = old.recording_enabled != new.recording_enabled;
        *self.cfg.write().unwrap() = new.clone();
        if enabled_changed {
            self.set_enabled(new.recording_enabled);
        }
        if restart_video {
            self.video_gen.fetch_add(1, Ordering::SeqCst);
            self.kill_capture();
        }
        if restart_audio {
            for t in Track::ALL {
                if !self.track_wanted(t) {
                    self.audio[t as usize].lock().unwrap().clear();
                }
            }
            self.audio_gen.fetch_add(1, Ordering::SeqCst);
        }
    }

    pub fn notify(&self, n: Notice) {
        self.notices.lock().unwrap().push(n);
        crate::tray::wake(self);
    }

    pub fn status(&self) -> RecorderStatus {
        let vs = self.video_status.lock().unwrap();
        let cfg = self.cfg.read().unwrap();
        let on = self.is_on();
        let fresh = if vs.constant_rate {
            vs.last_frame.map(|t| t.elapsed().as_secs_f64() < 5.0).unwrap_or(false)
        } else {
            // Frames only arrive when the screen changes; any frame means capture works.
            vs.last_frame.is_some()
        };
        let state = if !on {
            "off"
        } else if vs.running && fresh {
            "recording"
        } else if vs.consecutive_failures >= 3 {
            "error"
        } else {
            "starting"
        };
        let mut tracks = vec![Track::Game.label(cfg.audio.separate_voice_chat).to_string()];
        if cfg.audio.separate_voice_chat {
            tracks.push(Track::Voice.label(true).into());
        }
        if cfg.audio.record_mic {
            tracks.push(Track::Mic.label(true).into());
        }
        RecorderStatus {
            state: state.into(),
            message: if state == "error" || (state == "starting" && !vs.last_error.is_empty()) { vs.last_error.clone() } else { String::new() },
            buffered_seconds: self.video.lock().unwrap().seconds(),
            capture_backend: vs.backend.clone(),
            audio_tracks: tracks,
            pid: std::process::id(),
            last_clip: self.last_clip.lock().unwrap().clone(),
            hotkey_errors: self.hotkey_errors.lock().unwrap().clone(),
        }
    }
}
