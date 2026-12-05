//! Saving a clip: cut the last N seconds out of the replay buffer and write an MP4.
//! The video is copied as-is (no re-encode), so saving takes about a second.
//! Audio tracks in the file: 1 = everything mixed (what players like Discord play),
//! then game, voice chat and microphone separately for editing.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clipper_common::games;

use crate::buffer::AUDIO_RATE;
use crate::engine::{Notice, Shared, Track};
use crate::winutil;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Called from the hotkey: remembers which game is in front right now, then saves in the background.
pub fn save_clip_async(engine: Shared, seconds: u32) {
    let pressed = winutil::now();
    let (exe, title) = winutil::foreground_app();
    let game = games::game_name(exe.as_deref(), &title);
    log::info!("save requested: {seconds} s, game '{game}' (exe {exe:?}, title '{title}')");
    // Instant feedback: the chime plays on the key press, not when the file is done.
    // (Notifications are no good for this: Windows holds them back during fullscreen games.)
    if engine.is_on() && engine.config().save_sound {
        winutil::play_save_sound();
    }
    std::thread::Builder::new()
        .name("save".into())
        .spawn(move || {
            let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            match save_clip(&engine, seconds, pressed, &game) {
                Ok(path) => {
                    log::info!("saved {}", path.display());
                    // Grab the game's icon for the library sidebar (once per game).
                    crate::icons::ensure_game_icon(&games::sanitize_folder(&game), exe.as_deref());
                    *engine.last_clip.lock().unwrap() = Some(path.display().to_string());
                    if engine.config().notify_on_save {
                        engine.notify(Notice {
                            title: format!("Clip saved: {game}"),
                            text: format!("{}", path.file_name().unwrap_or_default().to_string_lossy()),
                            error: false,
                            open_library: Some(format!("--game={game}")),
                        });
                    }
                }
                Err(e) => {
                    log::error!("save failed: {e:#}");
                    engine.notify(Notice {
                        title: "Clip not saved".into(),
                        text: format!("{e}"),
                        error: true,
                        open_library: None,
                    });
                }
            }
        })
        .unwrap();
}

fn save_clip(engine: &Shared, seconds: u32, pressed: f64, game: &str) -> anyhow::Result<PathBuf> {
    if !engine.is_on() {
        anyhow::bail!("Recording is turned off. Turn it on from the tray icon.");
    }
    // Let the last frames finish encoding.
    std::thread::sleep(Duration::from_millis(350));
    let cfg = engine.config();
    let fps = engine.fps.load(std::sync::atomic::Ordering::SeqCst).max(1) as f64;

    // 1. Video: from the last keyframe at or before (pressed - seconds) up to the key press.
    let (psi, frames, v_start, v_end) = {
        let ring = engine.video.lock().unwrap();
        let target = pressed - seconds as f64;
        let end_idx = ring.frames.iter().rposition(|f| f.time <= pressed + 0.05);
        let Some(end_idx) = end_idx else { anyhow::bail!("Nothing recorded yet. Give it a few seconds after starting.") };
        let start_idx = ring
            .frames
            .iter()
            .take(end_idx + 1)
            .rposition(|f| f.key && f.time <= target)
            .or_else(|| ring.frames.iter().position(|f| f.key))
            .filter(|&i| i < end_idx);
        let Some(start_idx) = start_idx else { anyhow::bail!("Not enough video in the buffer yet.") };
        let frames: Vec<Arc<Vec<u8>>> = ring.frames.range(start_idx..=end_idx).map(|f| f.data.clone()).collect();
        let v_start = ring.frames[start_idx].time;
        let v_end = ring.frames[end_idx].time + 1.0 / fps;
        (ring.psi.clone(), frames, v_start, v_end)
    };
    if frames.len() < 2 {
        anyhow::bail!("Not enough video in the buffer yet.");
    }
    // The screen only sends frames when it changes, so if the picture was still just
    // before the key press, keep the audio running up to the press (the last frame holds).
    let a_end = v_end.max(pressed).min(v_start + seconds as f64 + 3.0);
    let duration = a_end - v_start;

    // 2. Audio for exactly the same time span.
    let mut tracks: Vec<Track> = vec![Track::Game];
    if cfg.audio.separate_voice_chat {
        tracks.push(Track::Voice);
    }
    if cfg.audio.record_mic {
        tracks.push(Track::Mic);
    }
    let n_audio = (duration * AUDIO_RATE as f64).round() as usize;
    let audio: Vec<Vec<i16>> = tracks
        .iter()
        .map(|t| engine.audio[*t as usize].lock().unwrap().extract(v_start, n_audio))
        .collect();

    // 3. Write temp files and let FFmpeg put them in an MP4.
    let tmp = clipper_common::paths::temp_dir().join(format!("clip-{}", std::process::id() as u64 * 1_000_000 + (pressed * 1000.0) as u64 % 1_000_000));
    std::fs::create_dir_all(&tmp)?;
    let result = (|| -> anyhow::Result<PathBuf> {
        let ts_path = tmp.join("video.ts");
        {
            let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&ts_path)?);
            f.write_all(&psi)?;
            for fr in &frames {
                f.write_all(fr)?;
            }
            f.flush()?;
        }
        drop(frames);
        let mut wavs = Vec::new();
        for (i, samples) in audio.iter().enumerate() {
            let p = tmp.join(format!("a{i}.wav"));
            std::fs::write(&p, winutil::wav_bytes(samples, AUDIO_RATE, 2))?;
            wavs.push(p);
        }
        drop(audio);

        let folder = cfg.clips_dir.join(games::sanitize_folder(game));
        std::fs::create_dir_all(&folder)?;
        let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M-%S");
        let mut out = folder.join(format!("{game} {stamp}.mp4"));
        let mut n = 2;
        while out.exists() {
            out = folder.join(format!("{game} {stamp} ({n}).mp4"));
            n += 1;
        }
        let part = out.with_extension("mp4.part");
        mux(&cfg, &ts_path, &wavs, &tracks, &part)?;
        std::fs::rename(&part, &out)?;
        Ok(out)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

fn mux(cfg: &clipper_common::Config, ts: &Path, wavs: &[PathBuf], tracks: &[Track], out: &Path) -> anyhow::Result<()> {
    let ffmpeg = clipper_common::find_tool(cfg, "ffmpeg");
    let sep = cfg.audio.separate_voice_chat;
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-nostdin".into(), "-loglevel".into(), "error".into(), "-y".into()];
    a.extend(["-i".into(), ts.display().to_string()]);
    for w in wavs {
        a.extend(["-i".into(), w.display().to_string()]);
    }
    let mut titles: Vec<String> = Vec::new();
    a.extend(["-map".into(), "0:v".into()]);
    if wavs.len() >= 2 {
        // Track 1: everything mixed together (mic volume adjustable).
        let mut filter = String::new();
        let mut labels = String::new();
        for (i, t) in tracks.iter().enumerate() {
            if *t == Track::Mic && cfg.audio.mic_volume != 100 {
                filter.push_str(&format!("[{}:a]volume={:.2}[m{i}];", i + 1, cfg.audio.mic_volume as f64 / 100.0));
                labels.push_str(&format!("[m{i}]"));
            } else {
                labels.push_str(&format!("[{}:a]", i + 1));
            }
        }
        filter.push_str(&format!(
            "{labels}amix=inputs={}:normalize=0:duration=first:dropout_transition=0,alimiter=limit=0.97:level=false[mix]",
            wavs.len()
        ));
        a.extend(["-filter_complex".into(), filter, "-map".into(), "[mix]".into()]);
        titles.push("Everything".into());
    }
    for (i, t) in tracks.iter().enumerate() {
        a.extend(["-map".into(), format!("{}:a", i + 1)]);
        titles.push(t.label(sep).into());
    }
    // "fast" AAC coder: several times quicker than the default and inaudible at 160k.
    a.extend(["-c:v".into(), "copy".into(), "-c:a".into(), "aac".into(), "-aac_coder".into(), "fast".into(), "-b:a".into(), "160k".into()]);
    for (i, t) in titles.iter().enumerate() {
        a.extend([format!("-metadata:s:a:{i}"), format!("title={t}")]);
        a.extend([format!("-metadata:s:a:{i}"), format!("handler_name={t}")]);
        a.extend([format!("-disposition:a:{i}"), if i == 0 { "default".into() } else { "0".into() }]);
    }
    a.extend(["-avoid_negative_ts".into(), "make_zero".into(), "-movflags".into(), "+faststart".into()]);
    a.extend(["-f".into(), "mp4".into(), out.display().to_string()]);

    let output = Command::new(&ffmpeg)
        .args(&a)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // Normal priority: at below-normal a busy game starved it and saves took 3+ s.
        // It only runs for about a second.
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| anyhow::anyhow!("could not run FFmpeg: {e}"))?;
    if !output.status.success() || !out.exists() {
        let err = String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_file(out);
        anyhow::bail!("FFmpeg failed: {}", err.lines().last().unwrap_or("unknown error"));
    }
    Ok(())
}
