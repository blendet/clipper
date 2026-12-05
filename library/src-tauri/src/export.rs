//! "Share to Discord": makes a single-audio-track MP4 with only the sounds you pick
//! (game / voice chat / mic) and, if asked, squeezes it under a file size limit.

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clipper_common::{Config, EXPORTS_DIR};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

#[derive(Deserialize)]
pub struct ExportOptions {
    pub game: bool,
    pub voice: bool,
    pub mic: bool,
    /// Size limit in MB (e.g. 10 for Discord free). None = keep original quality.
    pub target_mb: Option<f64>,
}

#[derive(Serialize)]
pub struct ExportResult {
    pub path: String,
    pub size: u64,
    pub note: String,
}

#[derive(Serialize, Clone)]
struct Progress {
    path: String,
    percent: f64,
}

#[derive(Serialize, Clone, Default)]
pub struct TrackInfo {
    /// Index among audio streams (0:a:N).
    pub index: usize,
    pub title: String,
}

/// Lists the audio tracks of a clip and their names.
pub fn tracks(cfg: &Config, path: &str) -> anyhow::Result<Vec<TrackInfo>> {
    let ffprobe = clipper_common::find_tool(cfg, "ffprobe");
    let out = Command::new(ffprobe)
        .args(["-v", "error", "-select_streams", "a", "-show_entries", "stream=index:stream_tags=title,handler_name", "-of", "json", path])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut list = Vec::new();
    for (i, s) in v["streams"].as_array().cloned().unwrap_or_default().iter().enumerate() {
        let tags = &s["tags"];
        let title = tags["title"].as_str().or(tags["handler_name"].as_str()).unwrap_or("").to_string();
        list.push(TrackInfo { index: i, title });
    }
    Ok(list)
}

fn find(tracks: &[TrackInfo], prefix: &str) -> Option<usize> {
    tracks.iter().find(|t| t.title.starts_with(prefix)).map(|t| t.index)
}

pub fn export(app: &AppHandle, cfg: &Config, path: &str, opt: &ExportOptions) -> anyhow::Result<ExportResult> {
    let src = Path::new(path);
    let duration = crate::clips::mp4_duration(src).unwrap_or(0.0);
    if duration <= 0.0 {
        anyhow::bail!("Could not read the clip length");
    }
    let tracks = tracks(cfg, path)?;

    // Which audio streams to keep.
    let mut picked: Vec<usize> = Vec::new();
    let everything = find(&tracks, "Everything");
    let game = find(&tracks, "Game");
    let voice = find(&tracks, "Voice");
    let mic = find(&tracks, "Microphone");
    let all_wanted = (game.is_none() || opt.game) && (voice.is_none() || opt.voice) && (mic.is_none() || opt.mic);
    if let (Some(e), true) = (everything, all_wanted) {
        picked.push(e);
    } else {
        for (want, t) in [(opt.game, game), (opt.voice, voice), (opt.mic, mic)] {
            if let (true, Some(i)) = (want, t) {
                picked.push(i);
            }
        }
        // A clip from elsewhere (no named tracks): keep its first audio track.
        if picked.is_empty() && game.is_none() && !tracks.is_empty() && (opt.game || opt.voice || opt.mic) {
            picked.push(0);
        }
    }

    let out_dir = cfg.clips_dir.join(EXPORTS_DIR);
    std::fs::create_dir_all(&out_dir)?;
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let suffix = match opt.target_mb {
        Some(mb) => format!("{mb:.0}MB"),
        None => "share".into(),
    };
    let out = unique(&out_dir.join(format!("{stem} ({suffix}).mp4")));

    let ffmpeg = clipper_common::find_tool(cfg, "ffmpeg");
    let mut note = String::new();
    let mut attempt_scale = 1.0;
    for attempt in 0..2 {
        let mut a: Vec<String> = vec!["-hide_banner", "-nostdin", "-loglevel", "error", "-y"].into_iter().map(String::from).collect();
        if opt.target_mb.is_some() {
            a.extend(["-hwaccel".into(), "auto".into()]);
        }
        a.extend(["-i".into(), path.into(), "-map".into(), "0:v:0".into()]);

        // Audio: one track, mixed from the chosen ones.
        let audio_kbps = if opt.target_mb.is_some_and(|mb| mb <= 25.0) { 96 } else { 160 };
        match picked.len() {
            0 => a.push("-an".into()),
            1 => a.extend(["-map".into(), format!("0:a:{}", picked[0])]),
            n => {
                let inputs: String = picked.iter().map(|i| format!("[0:a:{i}]")).collect();
                a.extend([
                    "-filter_complex".into(),
                    format!("{inputs}amix=inputs={n}:normalize=0:duration=first,alimiter=limit=0.97:level=false[mix]"),
                    "-map".into(),
                    "[mix]".into(),
                ]);
            }
        }
        if !picked.is_empty() {
            a.extend(["-c:a".into(), "aac".into(), "-b:a".into(), format!("{audio_kbps}k")]);
        }

        match opt.target_mb {
            None => a.extend(["-c:v".into(), "copy".into()]),
            Some(mb) => {
                // Bits available for video after audio, with a safety margin.
                let total_kbit = mb * 1_000_000.0 * 8.0 / 1000.0 * 0.94 * attempt_scale;
                let audio = if picked.is_empty() { 0.0 } else { audio_kbps as f64 };
                let video_kbps = (total_kbit / duration - audio).floor();
                let (height, fps) = match video_kbps as u32 {
                    6000.. => (0, 0),
                    3000..=5999 => (720, 60),
                    1500..=2999 => (720, 30),
                    500..=1499 => (480, 30),
                    _ => {
                        let max_secs = total_kbit / (500.0 + audio);
                        anyhow::bail!("This clip is too long for {mb:.0} MB. Trim it to about {:.0} seconds first (e.g. in CapCut), or pick a bigger size.", max_secs);
                    }
                };
                let mut filters = Vec::new();
                if height > 0 {
                    filters.push(format!("scale=-2:{height}:flags=lanczos"));
                    note = format!("Scaled to {height}p{fps} to fit {mb:.0} MB");
                }
                if fps > 0 {
                    filters.push(format!("fps={fps}"));
                }
                if !filters.is_empty() {
                    a.extend(["-vf".into(), filters.join(",")]);
                }
                let v = video_kbps as u32;
                a.extend([
                    "-c:v".into(), "h264_nvenc".into(),
                    "-preset".into(), "p6".into(),
                    "-tune".into(), "hq".into(),
                    "-multipass".into(), "fullres".into(),
                    "-rc".into(), "vbr".into(),
                    "-b:v".into(), format!("{v}k"),
                    "-maxrate".into(), format!("{}k", v * 13 / 10),
                    "-bufsize".into(), format!("{}k", v * 2),
                    "-spatial-aq".into(), "1".into(),
                    "-pix_fmt".into(), "yuv420p".into(),
                ]);
            }
        }
        a.extend(["-movflags".into(), "+faststart".into(), "-progress".into(), "pipe:1".into(), "-nostats".into()]);
        a.push(out.display().to_string());

        run_with_progress(app, &ffmpeg, &a, path, duration)?;

        let size = std::fs::metadata(&out)?.len();
        match opt.target_mb {
            Some(mb) if size as f64 > mb * 1_000_000.0 && attempt == 0 => {
                // Encoder overshot: try once more with less bitrate.
                attempt_scale = 0.8 * mb * 1_000_000.0 / size as f64;
                continue;
            }
            _ => return Ok(ExportResult { path: out.display().to_string(), size, note }),
        }
    }
    let size = std::fs::metadata(&out)?.len();
    Ok(ExportResult { path: out.display().to_string(), size, note })
}

fn run_with_progress(app: &AppHandle, ffmpeg: &Path, args: &[String], src: &str, duration: f64) -> anyhow::Result<()> {
    let mut child = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .spawn()
        .map_err(|e| anyhow::anyhow!("Could not run FFmpeg: {e}"))?;
    let stdout = child.stdout.take().unwrap();
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
            let percent = (us / 1e6 / duration * 100.0).clamp(0.0, 100.0);
            let _ = app.emit("export-progress", Progress { path: src.into(), percent });
        }
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("FFmpeg failed: {}", err.lines().last().unwrap_or("unknown error"));
    }
    Ok(())
}

fn unique(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
    for n in 2.. {
        let c = p.with_file_name(format!("{stem} {n}.mp4"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}
