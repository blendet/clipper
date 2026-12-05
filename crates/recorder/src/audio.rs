//! Audio capture with WASAPI, one thread per track:
//!  - Game & PC audio: everything playing, except the voice chat app (process loopback, exclude mode)
//!  - Voice chat: only Discord's process tree (process loopback, include mode)
//!  - Microphone: the default input device (follows device changes)
//! Each thread restarts itself after errors (device unplugged, Discord restarted, ...).

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat};

use crate::buffer::AUDIO_RATE;
use crate::engine::{Shared, Track};
use crate::winutil;

pub fn spawn(engine: Shared) {
    for t in Track::ALL {
        let e = engine.clone();
        std::thread::Builder::new().name(format!("audio-{t:?}")).spawn(move || track_thread(e, t)).unwrap();
    }
    std::thread::Builder::new().name("voice-watch".into()).spawn(move || voice_watch(engine)).unwrap();
}

/// Keeps track of the voice chat app's process, so its audio can be split off.
fn voice_watch(engine: Shared) {
    loop {
        if engine.shutdown.load(Ordering::SeqCst) {
            return;
        }
        let names = engine.cfg.read().unwrap().audio.voice_apps.clone();
        let pid = winutil::find_app_root_pid(&names).unwrap_or(0);
        let old = engine.voice_pid.swap(pid, Ordering::SeqCst);
        if old != pid {
            log::info!("voice chat app pid: {old} -> {pid}");
            engine.audio_gen.fetch_add(1, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

fn track_thread(engine: Shared, track: Track) {
    if wasapi::initialize_mta().is_err() {
        log::error!("COM init failed for {track:?}");
    }
    let mut last_err_log = Instant::now() - Duration::from_secs(60);
    loop {
        if engine.shutdown.load(Ordering::SeqCst) {
            return;
        }
        if !engine.is_on() || !engine.track_wanted(track) {
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        let gen = engine.audio_gen.load(Ordering::SeqCst);
        if let Err(e) = capture(&engine, track, gen) {
            // Avoid filling the log when e.g. no microphone is plugged in.
            if last_err_log.elapsed() > Duration::from_secs(30) {
                log::warn!("audio {track:?}: {e}");
                last_err_log = Instant::now();
            }
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && engine.audio_gen.load(Ordering::SeqCst) == gen {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn capture(engine: &Shared, track: Track, gen: u64) -> anyhow::Result<()> {
    let separate = engine.cfg.read().unwrap().audio.separate_voice_chat;
    let voice_pid = engine.voice_pid.load(Ordering::SeqCst);
    let mut client = match track {
        Track::Game => {
            // Exclude the voice app's tree; with no voice app, exclude ourselves (= capture everything).
            let exclude = if separate && voice_pid != 0 { voice_pid } else { std::process::id() };
            AudioClient::new_application_loopback_client(exclude, false)?
        }
        Track::Voice => {
            if voice_pid == 0 {
                // Discord not running: nothing to record, check again soon.
                wait_gen(engine, gen, Duration::from_secs(2));
                return Ok(());
            }
            AudioClient::new_application_loopback_client(voice_pid, true)?
        }
        Track::Mic => AudioClient::new_default_device_client(Direction::Capture)?,
    };

    let format = WaveFormat::new(32, 32, SampleType::Float, AUDIO_RATE as usize, 2, None);
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 1_000_000 };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;
    log::info!("audio {track:?} started");

    let mut raw = vec![0u8; AUDIO_RATE as usize * 8]; // 1 s of float stereo
    let mut pcm: Vec<i16> = Vec::with_capacity(AUDIO_RATE as usize * 2);
    let result = loop {
        if engine.audio_gen.load(Ordering::SeqCst) != gen || !engine.is_on() || engine.shutdown.load(Ordering::SeqCst) {
            break Ok(());
        }
        // Timeouts are normal: loopback delivers nothing while nothing is playing.
        let _ = event.wait_for_event(200);
        loop {
            let frames = match capture.get_next_packet_size() {
                Ok(Some(n)) => n,
                Ok(None) => 0,
                Err(e) => return Err(e.into()),
            };
            if frames == 0 {
                break;
            }
            let (got, info) = capture.read_from_device(&mut raw)?;
            if got == 0 {
                break;
            }
            let time = if info.timestamp > 0 && !info.flags.timestamp_error {
                info.timestamp as f64 / 10_000_000.0
            } else {
                winutil::now() - got as f64 / AUDIO_RATE as f64
            };
            pcm.clear();
            for s in raw[..got as usize * 8].chunks_exact(4) {
                let v = f32::from_le_bytes([s[0], s[1], s[2], s[3]]);
                pcm.push((v.clamp(-1.0, 1.0) * 32767.0) as i16);
            }
            engine.audio[track as usize].lock().unwrap().push(time, &pcm);
        }
    };
    let _ = client.stop_stream();
    log::info!("audio {track:?} stopped");
    result
}

fn wait_gen(engine: &Shared, gen: u64, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && engine.audio_gen.load(Ordering::SeqCst) == gen && !engine.shutdown.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
}
