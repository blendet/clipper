//! Reading the clips folder: one sub-folder per game, MP4 files inside.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use clipper_common::{db, Config, EXPORTS_DIR};
use rusqlite::params;
use serde::Serialize;

#[derive(Serialize, Clone)]
pub struct Clip {
    pub path: String,
    pub name: String,
    pub game: String,
    /// Unix milliseconds.
    pub created: i64,
    pub size: u64,
    pub duration: f64,
    pub favorite: bool,
}

fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn is_mp4(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
}

pub fn list(cfg: &Config) -> anyhow::Result<Vec<Clip>> {
    let conn = db::open()?;
    // path -> (favorite, duration, size, mtime)
    let mut known: HashMap<String, (bool, Option<f64>, i64, i64)> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT path, favorite, duration, IFNULL(size,0), IFNULL(mtime,0) FROM clips")?;
        let rows = stmt.query_map(params![], |r| {
            Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? != 0, r.get::<_, Option<f64>>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))
        })?;
        for row in rows.flatten() {
            known.insert(row.0, row.1);
        }
    }

    let mut files: Vec<(PathBuf, String)> = Vec::new();
    // A folder we could not read (drive unplugged, offline share) must not count as empty,
    // or its favourites would be forgotten below.
    let mut complete = true;
    match std::fs::read_dir(&cfg.clips_dir) {
        Ok(entries) => {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if e.file_name() == EXPORTS_DIR {
                        continue;
                    }
                    let game = e.file_name().to_string_lossy().to_string();
                    match std::fs::read_dir(&p) {
                        Ok(inner) => {
                            for f in inner.flatten() {
                                if is_mp4(&f.path()) {
                                    files.push((f.path(), game.clone()));
                                }
                            }
                        }
                        Err(_) => complete = false,
                    }
                } else if is_mp4(&p) {
                    files.push((p, "Other".into()));
                }
            }
        }
        // Not created yet, or on a drive that is unplugged: show nothing, forget nothing.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => complete = false,
        Err(e) => anyhow::bail!("Could not open the clips folder {}: {e}", cfg.clips_dir.display()),
    }

    let mut clips = Vec::with_capacity(files.len());
    let tx = conn.unchecked_transaction()?;
    for (path, game) in files {
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let key = path.display().to_string();
        let size = meta.len();
        let mtime = mtime_ms(&meta);
        let (favorite, duration) = match known.remove(&key) {
            Some((fav, Some(d), s, m)) if s == size as i64 && m == mtime => (fav, d),
            Some((fav, ..)) => {
                let d = mp4_duration(&path).unwrap_or(0.0);
                tx.execute("UPDATE clips SET duration=?2, size=?3, mtime=?4 WHERE path=?1", params![key, d, size as i64, mtime])?;
                (fav, d)
            }
            None => {
                let d = mp4_duration(&path).unwrap_or(0.0);
                tx.execute(
                    "INSERT OR REPLACE INTO clips (path, favorite, duration, size, mtime) VALUES (?1, 0, ?2, ?3, ?4)",
                    params![key, d, size as i64, mtime],
                )?;
                (false, d)
            }
        };
        clips.push(Clip {
            name: path.file_stem().unwrap_or_default().to_string_lossy().to_string(),
            path: key,
            game,
            created: mtime,
            size,
            duration,
            favorite,
        });
    }
    // Forget files that were deleted outside the app.
    if complete {
        for gone in known.keys() {
            tx.execute("DELETE FROM clips WHERE path=?1", params![gone])?;
        }
    }
    tx.commit()?;
    clips.sort_by(|a, b| b.created.cmp(&a.created));
    Ok(clips)
}

pub fn set_favorite(path: &str, fav: bool) -> anyhow::Result<()> {
    let conn = db::open()?;
    conn.execute(
        "INSERT INTO clips (path, favorite) VALUES (?1, ?2) ON CONFLICT(path) DO UPDATE SET favorite=?2",
        params![path, fav as i64],
    )?;
    Ok(())
}

pub fn renamed(old: &str, new: &str) -> anyhow::Result<()> {
    let conn = db::open()?;
    conn.execute("UPDATE clips SET path=?2 WHERE path=?1", params![old, new])?;
    Ok(())
}

pub fn forget(paths: &[String]) {
    if let Ok(conn) = db::open() {
        for p in paths {
            let _ = conn.execute("DELETE FROM clips WHERE path=?1", params![p]);
        }
    }
}

/// Reads the duration from the MP4 header (moov/mvhd) without decoding anything.
pub fn mp4_duration(path: &Path) -> Option<f64> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let moov = find_box(&mut f, 0, len, b"moov")?;
    let mvhd = find_box(&mut f, moov.0, moov.1, b"mvhd")?;
    f.seek(SeekFrom::Start(mvhd.0)).ok()?;
    let mut head = [0u8; 32];
    f.read_exact(&mut head).ok()?;
    let (timescale, duration) = if head[0] == 1 {
        (u32::from_be_bytes(head[20..24].try_into().ok()?) as f64, u64::from_be_bytes(head[24..32].try_into().ok()?) as f64)
    } else {
        (u32::from_be_bytes(head[12..16].try_into().ok()?) as f64, u32::from_be_bytes(head[16..20].try_into().ok()?) as f64)
    };
    (timescale > 0.0).then(|| duration / timescale)
}

/// Finds a child box; returns (payload start, payload end).
fn find_box(f: &mut std::fs::File, start: u64, end: u64, name: &[u8; 4]) -> Option<(u64, u64)> {
    let mut pos = start;
    while pos + 8 <= end {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes(h[0..4].try_into().ok()?) as u64;
        let mut header = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = u64::from_be_bytes(h[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = end - pos;
        }
        if size < header {
            return None;
        }
        if &h[4..8] == name {
            return Some((pos + header, pos + size));
        }
        pos += size;
    }
    None
}

/// Cached thumbnail file name for a clip (changes if the clip changes).
pub fn thumb_path(path: &str) -> Option<PathBuf> {
    let meta = std::fs::metadata(path).ok()?;
    let mut h: u64 = 0xcbf29ce484222325;
    for b in path.to_lowercase().bytes().chain(mtime_ms(&meta).to_le_bytes()).chain(meta.len().to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    Some(clipper_common::paths::thumbs_dir().join(format!("{h:016x}.jpg")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_folder_keeps_favorites() {
        let home = std::env::temp_dir().join(format!("clipper-test-{}", std::process::id()));
        std::env::set_var("CLIPPER_HOME", &home);
        let clips_dir = home.join("clips");
        let cfg = Config { clips_dir: clips_dir.clone(), ..Config::default() };
        let fav = clips_dir.join("Game").join("a.mp4").display().to_string();
        set_favorite(&fav, true).unwrap();

        // Folder missing (drive unplugged): empty list, favourite kept.
        assert!(list(&cfg).unwrap().is_empty());
        assert_eq!(db::favorite_paths().len(), 1);

        // Folder readable and the file really gone: forgotten.
        std::fs::create_dir_all(&clips_dir).unwrap();
        list(&cfg).unwrap();
        assert!(db::favorite_paths().is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }
}
