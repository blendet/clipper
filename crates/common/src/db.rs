//! Small SQLite database for things the file system does not store:
//! favourites and cached clip durations. The clip files themselves are the source of truth.

use rusqlite::{params, Connection};
use std::collections::HashSet;

use crate::paths;

pub fn open() -> anyhow::Result<Connection> {
    std::fs::create_dir_all(paths::data_dir())?;
    let conn = Connection::open(paths::db_file())?;
    conn.busy_timeout(std::time::Duration::from_secs(3))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS clips (
            path      TEXT PRIMARY KEY,
            favorite  INTEGER NOT NULL DEFAULT 0,
            duration  REAL,
            size      INTEGER,
            mtime     INTEGER
         );",
    )?;
    Ok(conn)
}

/// Lower-cased paths of favourite clips (used by the old-clip reminder to skip them).
pub fn favorite_paths() -> HashSet<String> {
    let Ok(conn) = open() else { return HashSet::new() };
    let Ok(mut stmt) = conn.prepare("SELECT path FROM clips WHERE favorite = 1") else { return HashSet::new() };
    stmt.query_map(params![], |r| r.get::<_, String>(0))
        .map(|rows| rows.flatten().map(|p| p.to_lowercase()).collect())
        .unwrap_or_default()
}
