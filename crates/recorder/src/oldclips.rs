//! "You have old clips" reminder. Never deletes anything: it only tells you.

use std::time::{Duration, SystemTime};

use clipper_common::{status::RecorderState, Config, EXPORTS_DIR};

/// Count and total size of clips older than the configured age (favourites excluded).
pub fn find(cfg: &Config) -> (u32, u64) {
    if cfg.old_clip_days == 0 {
        return (0, 0);
    }
    let cutoff = SystemTime::now() - Duration::from_secs(cfg.old_clip_days as u64 * 86_400);
    let favs = clipper_common::db::favorite_paths();
    let (mut count, mut bytes) = (0u32, 0u64);
    let Ok(games) = std::fs::read_dir(&cfg.clips_dir) else { return (0, 0) };
    for g in games.flatten() {
        if !g.path().is_dir() || g.file_name() == EXPORTS_DIR {
            continue;
        }
        let Ok(files) = std::fs::read_dir(g.path()) else { continue };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("mp4")) != Some(true) {
                continue;
            }
            let Ok(meta) = f.metadata() else { continue };
            let old = meta.modified().map(|m| m < cutoff).unwrap_or(false);
            if old && !favs.contains(&p.display().to_string().to_lowercase()) {
                count += 1;
                bytes += meta.len();
            }
        }
    }
    (count, bytes)
}

/// Returns reminder text if one is due (at most once a week).
pub fn check(cfg: &Config) -> Option<String> {
    let mut state = RecorderState::load();
    let now = chrono::Utc::now().timestamp();
    if now - state.last_old_clip_notice < 7 * 86_400 {
        return None;
    }
    let (count, bytes) = find(cfg);
    if count == 0 {
        return None;
    }
    state.last_old_clip_notice = now;
    state.save();
    Some(format!(
        "{count} clip{} older than {} days ({:.1} GB). Click to review them in the library.",
        if count == 1 { " is" } else { "s are" },
        cfg.old_clip_days,
        bytes as f64 / 1e9
    ))
}
