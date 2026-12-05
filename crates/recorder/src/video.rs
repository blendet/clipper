//! Video capture: runs FFmpeg with GPU capture (Windows Graphics Capture or Desktop
//! Duplication) feeding NVENC directly, so frames never leave the GPU until they are
//! compressed. The compressed stream comes back over a pipe as MPEG-TS and goes into
//! the RAM replay buffer. A watchdog restarts capture after crashes, sleep or driver resets.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clipper_common::Config;

use crate::buffer::VideoFrame;
use crate::engine::{Notice, Shared};
use crate::winutil;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
const STALL_SECONDS: u64 = 10;

pub fn spawn(engine: Shared) {
    let e = engine.clone();
    std::thread::Builder::new().name("video".into()).spawn(move || supervisor(e)).unwrap();
    std::thread::Builder::new().name("video-watchdog".into()).spawn(move || watchdog(engine)).unwrap();
}

/// Builds the FFmpeg command line for the current settings.
fn ffmpeg_args(cfg: &Config, backend: &str) -> Vec<String> {
    let v = &cfg.video;
    let (hmon, _, _) = winutil::monitor_handle(v.monitor);
    let (cq, peak) = v.rate();
    let source = if backend == "dda" {
        // Desktop Duplication: output index 0 = first monitor on the GPU.
        format!(
            "ddagrab=output_idx={}:framerate={}:draw_mouse={},scale_d3d11=width={}:height={}",
            v.monitor, v.fps, v.capture_cursor as u8, v.width, v.height
        )
    } else {
        // Windows Graphics Capture of the whole monitor. If the game switches
        // resolution (e.g. 1280x960 stretched) the frames are scaled to the output size.
        format!(
            "gfxcapture=hmonitor={}:max_framerate={}:capture_cursor={}:width={}:height={}:resize_mode={}",
            hmon,
            v.fps,
            v.capture_cursor as u8,
            v.width,
            v.height,
            if v.fit == "fit" { "scale_aspect" } else { "scale" }
        )
    };
    let encoder = if v.codec == "hevc" { "hevc_nvenc" } else { "h264_nvenc" };
    let mut a: Vec<String> = vec![
        "-hide_banner", "-nostdin", "-loglevel", "warning", "-f", "lavfi", "-i",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    a.push(source);
    let rest = [
        "-an".to_string(),
        "-c:v".into(), encoder.into(),
        "-preset".into(), "p4".into(),
        "-tune".into(), "hq".into(),
        "-rc".into(), "vbr".into(),
        "-cq".into(), cq.to_string(),
        "-b:v".into(), "0".into(),
        "-maxrate".into(), format!("{peak}M"),
        "-bufsize".into(), format!("{}M", peak * 2),
        "-spatial-aq".into(), "1".into(),
        "-bf".into(), "0".into(),
        // A keyframe every 2 s, so a clip can start within 2 s of the requested point.
        "-forced-idr".into(), "1".into(),
        "-force_key_frames".into(), "expr:gte(t,n_forced*2)".into(),
        // Repeat SPS/PPS on every keyframe so any cut point is decodable.
        "-bsf:v".into(), "dump_extra=freq=keyframe".into(),
        "-fps_mode".into(), "passthrough".into(),
        "-f".into(), "mpegts".into(),
        "-flush_packets".into(), "1".into(),
        "pipe:1".into(),
    ];
    a.extend(rest);
    a
}

fn supervisor(engine: Shared) {
    let mut force_dda = false;
    loop {
        if engine.shutdown.load(Ordering::SeqCst) {
            return;
        }
        if !engine.is_on() {
            engine.video_status.lock().unwrap().running = false;
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        let cfg = engine.config();
        let backend = if force_dda || cfg.video.capture == "dda" { "dda" } else { "wgc" };
        let gen = engine.video_gen.load(Ordering::SeqCst);
        let produced = run_once(&engine, &cfg, backend);
        let intentional = engine.video_gen.load(Ordering::SeqCst) != gen || !engine.is_on();

        if intentional {
            engine.video_status.lock().unwrap().consecutive_failures = 0;
            continue;
        }
        let fails = {
            let mut vs = engine.video_status.lock().unwrap();
            vs.running = false;
            if produced > 300 {
                vs.consecutive_failures = 0;
            }
            vs.consecutive_failures += 1;
            vs.consecutive_failures
        };
        log::warn!("capture stopped after {produced} frames (failure #{fails})");

        // Windows Graphics Capture not working at all: try Desktop Duplication instead.
        if backend == "wgc" && fails >= 3 && produced == 0 && !force_dda {
            log::warn!("switching to Desktop Duplication capture");
            force_dda = true;
        }
        if fails == 3 {
            let err = engine.video_status.lock().unwrap().last_error.clone();
            engine.notify(Notice {
                title: "Clipper: recording problem".into(),
                text: format!("Capture keeps stopping, still retrying. {}", short(&err)),
                error: true,
                open_library: None,
            });
        }
        let wait = match fails {
            0 | 1 => 500,
            2 => 2000,
            3..=5 => 5000,
            _ => 10000,
        };
        sleep_unless_changed(&engine, gen, wait);
    }
}

fn short(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > 160 { format!("{}...", s.chars().take(160).collect::<String>()) } else { s.to_string() }
}

fn sleep_unless_changed(engine: &Shared, gen: u64, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < until {
        if engine.video_gen.load(Ordering::SeqCst) != gen || engine.shutdown.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Runs one FFmpeg process until it exits or is killed. Returns frames received.
fn run_once(engine: &Shared, cfg: &Config, backend: &str) -> u64 {
    let ffmpeg = clipper_common::find_tool(cfg, "ffmpeg");
    let args = ffmpeg_args(cfg, backend);
    log::info!("starting capture ({backend}): {} {}", ffmpeg.display(), args.join(" "));

    let mut child = match Command::new(&ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("Could not start FFmpeg ({}): {e}", ffmpeg.display());
            log::error!("{msg}");
            engine.video_status.lock().unwrap().last_error = msg;
            return 0;
        }
    };
    if let Some(job) = &engine.job {
        job.add(&child);
    }
    let mut stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    *engine.child.lock().unwrap() = Some(child);

    {
        let mut vs = engine.video_status.lock().unwrap();
        vs.running = true;
        vs.backend = if backend == "dda" { "Desktop Duplication".into() } else { "Windows Graphics Capture".into() };
        // Desktop Duplication repeats frames, so silence means it's stuck. Windows Graphics
        // Capture only sends a frame when the screen changes, so silence is normal there.
        vs.constant_rate = backend == "dda";
        vs.started = Some(Instant::now());
        vs.last_frame = None;
    }

    // FFmpeg warnings/errors go to the log; the last one is shown if capture fails.
    let e2 = engine.clone();
    let err_thread = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            if line.is_empty() {
                continue;
            }
            log::warn!("ffmpeg: {line}");
            e2.video_status.lock().unwrap().last_error = line;
        }
    });

    // New capture session: the old buffer cannot be joined to the new stream.
    engine.video.lock().unwrap().clear();
    let mut parser = TsParser::default();
    let mut buf = vec![0u8; 256 * 1024];
    let mut frames = 0u64;
    loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let arrival = winutil::now();
        for frame in parser.feed(&buf[..n], arrival) {
            frames += 1;
            let mut ring = engine.video.lock().unwrap();
            if ring.psi.is_empty() {
                ring.psi = parser.psi();
            }
            ring.push(frame);
        }
        if frames > 0 {
            engine.video_status.lock().unwrap().last_frame = Some(Instant::now());
        }
    }

    let mut guard = engine.child.lock().unwrap();
    if let Some(mut c) = guard.take() {
        let _ = c.kill();
        let status = c.wait();
        log::info!("ffmpeg exited: {status:?}");
    }
    drop(guard);
    let _ = err_thread.join();
    engine.video_status.lock().unwrap().running = false;
    frames
}

/// Restarts capture if frames stop arriving (driver reset, sleep, game took exclusive control).
fn watchdog(engine: Shared) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if engine.shutdown.load(Ordering::SeqCst) {
            engine.kill_capture();
            return;
        }
        let stalled = {
            let vs = engine.video_status.lock().unwrap();
            vs.running
                && vs.constant_rate
                && vs.last_frame.or(vs.started).map(|t| t.elapsed() > Duration::from_secs(STALL_SECONDS)).unwrap_or(false)
        };
        if stalled && engine.is_on() {
            log::warn!("no frames for {STALL_SECONDS} s, restarting capture");
            engine.video_status.lock().unwrap().last_error = "Capture stalled, restarted".into();
            engine.kill_capture();
        }
    }
}

/// Minimal MPEG-TS reader: groups the video packets of each frame and reads its timestamp.
#[derive(Default)]
pub struct TsParser {
    pending: Vec<u8>,
    pmt_pid: Option<u16>,
    video_pid: Option<u16>,
    pat: Vec<u8>,
    pmt: Vec<u8>,
    cur: Option<(i64, bool, f64, Vec<u8>)>, // (pts, key, arrival, packets)
    last_raw_pts: Option<i64>,
    wrap: i64,
    /// Smallest (arrival - pts) seen: maps stream time onto the QPC clock.
    offset: Option<f64>,
}

impl TsParser {
    pub fn psi(&self) -> Vec<u8> {
        [self.pat.as_slice(), self.pmt.as_slice()].concat()
    }

    pub fn feed(&mut self, data: &[u8], arrival: f64) -> Vec<VideoFrame> {
        self.pending.extend_from_slice(data);
        let mut out = Vec::new();
        let mut i = 0;
        while i + 188 <= self.pending.len() {
            if self.pending[i] != 0x47 {
                i += 1; // resync
                continue;
            }
            let pkt: [u8; 188] = self.pending[i..i + 188].try_into().unwrap();
            self.packet(&pkt, arrival, &mut out);
            i += 188;
        }
        self.pending.drain(..i);
        out
    }

    fn packet(&mut self, p: &[u8; 188], arrival: f64, out: &mut Vec<VideoFrame>) {
        let pid = (((p[1] & 0x1f) as u16) << 8) | p[2] as u16;
        let pusi = p[1] & 0x40 != 0;
        let afc = (p[3] >> 4) & 3;
        let mut off = 4usize;
        let mut rai = false;
        if afc & 2 != 0 {
            let len = p[4] as usize;
            if len > 0 {
                rai = p[5] & 0x40 != 0;
            }
            off = 5 + len;
        }
        if afc & 1 == 0 || off >= 188 {
            if Some(pid) == self.video_pid {
                if let Some(c) = self.cur.as_mut() {
                    c.3.extend_from_slice(p);
                }
            }
            return;
        }
        let payload = &p[off..];

        if pid == 0 {
            if pusi && self.pat.is_empty() {
                self.pat = p.to_vec();
                // pointer field, then the PAT section: programs start at byte 8.
                let s = &payload[1 + payload[0] as usize..];
                if s.len() > 12 {
                    let sec_len = (((s[1] & 0x0f) as usize) << 8) | s[2] as usize;
                    let mut j = 8;
                    while j + 4 <= (3 + sec_len).saturating_sub(4).min(s.len()) {
                        let prog = ((s[j] as u16) << 8) | s[j + 1] as u16;
                        let ppid = (((s[j + 2] & 0x1f) as u16) << 8) | s[j + 3] as u16;
                        if prog != 0 {
                            self.pmt_pid = Some(ppid);
                            break;
                        }
                        j += 4;
                    }
                }
            }
            return;
        }
        if Some(pid) == self.pmt_pid {
            if pusi && self.pmt.is_empty() {
                self.pmt = p.to_vec();
                let s = &payload[1 + payload[0] as usize..];
                if s.len() > 12 {
                    let sec_len = (((s[1] & 0x0f) as usize) << 8) | s[2] as usize;
                    let end = (3 + sec_len).saturating_sub(4).min(s.len());
                    let pinfo = (((s[10] & 0x0f) as usize) << 8) | s[11] as usize;
                    let mut j = 12 + pinfo;
                    while j + 5 <= end {
                        let st = s[j];
                        let epid = (((s[j + 1] & 0x1f) as u16) << 8) | s[j + 2] as u16;
                        let es_len = (((s[j + 3] & 0x0f) as usize) << 8) | s[j + 4] as usize;
                        if matches!(st, 0x1b | 0x24) {
                            self.video_pid = Some(epid);
                            break;
                        }
                        j += 5 + es_len;
                    }
                }
            }
            return;
        }
        if Some(pid) != self.video_pid {
            return;
        }

        if pusi {
            if let Some((pts, key, arr, data)) = self.cur.take() {
                out.push(self.finish(pts, key, arr, data));
            }
            let pts = parse_pts(payload).unwrap_or_else(|| self.last_raw_pts.unwrap_or(0));
            let key = rai || has_idr(payload);
            self.cur = Some((pts, key, arrival, p.to_vec()));
        } else if let Some(c) = self.cur.as_mut() {
            c.3.extend_from_slice(p);
            if !c.1 && has_idr(payload) {
                c.1 = true;
            }
        }
    }

    fn finish(&mut self, raw_pts: i64, key: bool, arrival: f64, data: Vec<u8>) -> VideoFrame {
        // PTS is 33 bits and wraps every ~26.5 hours.
        if let Some(last) = self.last_raw_pts {
            if raw_pts < last - (1i64 << 32) {
                self.wrap += 1i64 << 33;
            }
        }
        self.last_raw_pts = Some(raw_pts);
        let pts = (raw_pts + self.wrap) as f64 / 90_000.0;
        let off = arrival - pts;
        let offset = match self.offset {
            Some(o) if o <= off => o,
            _ => off,
        };
        self.offset = Some(offset);
        VideoFrame { time: pts + offset, key, data: Arc::new(data) }
    }
}

fn parse_pts(pes: &[u8]) -> Option<i64> {
    if pes.len() < 14 || pes[0] != 0 || pes[1] != 0 || pes[2] != 1 {
        return None;
    }
    if pes[7] & 0x80 == 0 {
        return None;
    }
    let b = &pes[9..14];
    Some(
        (((b[0] as i64) >> 1) & 0x07) << 30
            | (b[1] as i64) << 22
            | ((b[2] as i64) >> 1) << 15
            | (b[3] as i64) << 7
            | (b[4] as i64) >> 1,
    )
}

/// True if the bytes contain an H.264 IDR slice or an HEVC IRAP NAL unit.
fn has_idr(d: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < d.len() {
        if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
            let h = d[i + 3];
            if h & 0x1f == 5 {
                return true; // H.264 IDR
            }
            let hevc = (h >> 1) & 0x3f;
            if h & 0x80 == 0 && (16..=21).contains(&hevc) && d.get(i + 4).is_some_and(|b| *b == 1) {
                return true; // HEVC IDR/CRA
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses a real FFmpeg MPEG-TS file if CLIPPER_TEST_TS points at one.
    #[test]
    fn parse_real_ts() {
        let Ok(path) = std::env::var("CLIPPER_TEST_TS") else { return };
        let data = std::fs::read(path).unwrap();
        let mut p = TsParser::default();
        let mut frames = Vec::new();
        // Simulate the stream arriving in real time over ~4 s.
        let n = data.len().div_ceil(7000);
        for (i, chunk) in data.chunks(7000).enumerate() {
            frames.extend(p.feed(chunk, 1000.0 + i as f64 * 4.0 / n as f64));
        }
        assert!(frames.len() > 100, "frames: {}", frames.len());
        assert!(frames[0].key);
        let keys = frames.iter().filter(|f| f.key).count();
        assert!(keys >= 2, "keys: {keys}");
        assert!(!p.psi().is_empty());
        let span = frames.last().unwrap().time - frames[0].time;
        assert!(span > 3.0 && span < 5.0, "span {span}");
    }
}
