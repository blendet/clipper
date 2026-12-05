//! Simple trimming: keep the part of a clip between two times.
//!
//! The video is re-encoded on the GPU (NVENC) so the cut lands on the exact frame you
//! picked; a stream copy could only cut at keyframes, up to 2 s off. At CQ 19 the
//! re-encode looks the same as the original. Every audio track is kept, with its name.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{bail, Context};
use clipper_common::Config;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Trims `path` to [start, end] seconds. With `replace`, the original goes to the Recycle Bin
/// and the trimmed clip takes its name (so favourites stay); otherwise a "(trimmed)" copy is made.
/// Returns the path of the trimmed clip.
pub fn trim(cfg: &Config, path: &str, start: f64, end: f64, replace: bool) -> anyhow::Result<String> {
    let src = Path::new(path);
    if !src.exists() {
        bail!("The clip is no longer there.");
    }
    if !(end - start >= 0.5) || start < 0.0 {
        bail!("Pick at least half a second to keep.");
    }
    let stem = src.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let folder = src.parent().context("clip has no folder")?;
    let part = folder.join(format!(".{stem}.trimming"));

    let ffmpeg = clipper_common::find_tool(cfg, "ffmpeg");
    let gpu = encode(&ffmpeg, src, start, end, &part, &["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-rc", "vbr", "-cq", "19", "-b:v", "0"]);
    if let Err(e) = gpu {
        log::warn!("NVENC trim failed, using the CPU: {e:#}");
        encode(&ffmpeg, src, start, end, &part, &["-c:v", "libx264", "-preset", "veryfast", "-crf", "18"])?;
    }
    // Keep the recording date, so the clip stays where it was in the library.
    if let Ok(modified) = std::fs::metadata(src).and_then(|m| m.modified()) {
        if let Ok(f) = std::fs::File::options().write(true).open(&part) {
            let _ = f.set_modified(modified);
        }
    }

    if replace {
        match trash::delete(src) {
            Ok(()) => {
                std::fs::rename(&part, src).context("could not put the trimmed clip in place")?;
                return Ok(path.to_string());
            }
            Err(e) => {
                // Never lose the original: fall back to keeping both.
                log::warn!("could not move original to Recycle Bin: {e}");
            }
        }
    }
    let out = unique(folder, &format!("{stem} (trimmed)"));
    std::fs::rename(&part, &out).context("could not save the trimmed clip")?;
    Ok(out.display().to_string())
}

fn encode(ffmpeg: &Path, src: &Path, start: f64, end: f64, out: &Path, video: &[&str]) -> anyhow::Result<()> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"])
        .args(["-ss", &format!("{start:.3}"), "-i"])
        .arg(src)
        .args(["-t", &format!("{:.3}", end - start)])
        .args(["-map", "0:v:0", "-map", "0:a?", "-map_metadata", "0"])
        .args(video)
        .args(["-pix_fmt", "yuv420p", "-c:a", "aac", "-aac_coder", "fast", "-b:a", "160k"])
        .args(["-movflags", "+faststart", "-f", "mp4"])
        .arg(out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    let output = cmd.output().context("could not run FFmpeg")?;
    if !output.status.success() || !out.exists() {
        let _ = std::fs::remove_file(out);
        let err = String::from_utf8_lossy(&output.stderr);
        bail!("FFmpeg failed: {}", err.lines().last().unwrap_or("unknown error"));
    }
    Ok(())
}

fn unique(folder: &Path, base: &str) -> PathBuf {
    let mut p = folder.join(format!("{base}.mp4"));
    let mut n = 2;
    while p.exists() {
        p = folder.join(format!("{base} {n}.mp4"));
        n += 1;
    }
    p
}

/// A strip of small frames across the whole clip, for the trim timeline. Cached next to the thumbnails.
pub fn strip(cfg: &Config, path: &str) -> anyhow::Result<String> {
    const TILES: u32 = 12;
    let thumb = crate::clips::thumb_path(path).context("clip not found")?;
    let out = thumb.with_file_name(format!("{}-strip.jpg", thumb.file_stem().unwrap_or_default().to_string_lossy()));
    if out.exists() {
        return Ok(out.display().to_string());
    }
    std::fs::create_dir_all(clipper_common::paths::thumbs_dir())?;
    let duration = crate::clips::mp4_duration(Path::new(path)).unwrap_or(30.0).max(1.0);
    let ffmpeg = clipper_common::find_tool(cfg, "ffmpeg");
    // Keyframes only (one every 2 s): decoding a minute of 1080p this way takes well under a second.
    let status = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-skip_frame", "nokey", "-i", path])
        .args(["-vf", &format!("fps={:.4},scale=160:90,tile={TILES}x1", TILES as f64 / duration)])
        .args(["-frames:v", "1", "-q:v", "5"])
        .arg(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .context("could not run FFmpeg")?;
    if !status.success() || !out.exists() {
        bail!("could not make the timeline preview");
    }
    Ok(out.display().to_string())
}
