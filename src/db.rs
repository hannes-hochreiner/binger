use crate::models::{Episode, Progress, Season, Show};
use rusqlite::{params, Connection, OptionalExtension};

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS shows (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            dir_path TEXT NOT NULL UNIQUE,
            overview TEXT,
            poster_path TEXT
        );
        CREATE TABLE IF NOT EXISTS episodes (
            id INTEGER PRIMARY KEY,
            show_id INTEGER NOT NULL REFERENCES shows(id),
            season INTEGER NOT NULL,
            episode INTEGER NOT NULL,
            part INTEGER NOT NULL DEFAULT 1,
            display_season INTEGER NOT NULL,
            display_episode INTEGER NOT NULL,
            title TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            duration_seconds REAL,
            excluded INTEGER NOT NULL DEFAULT 0,
            overview TEXT,
            still_path TEXT,
            UNIQUE(show_id, season, episode, part)
        );
        CREATE TABLE IF NOT EXISTS progress (
            episode_id INTEGER PRIMARY KEY REFERENCES episodes(id),
            position_seconds REAL NOT NULL DEFAULT 0,
            watched INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS seasons (
            show_id INTEGER NOT NULL REFERENCES shows(id),
            season_number INTEGER NOT NULL,
            name TEXT,
            overview TEXT,
            poster_path TEXT,
            PRIMARY KEY (show_id, season_number)
        );",
    )?;
    migrate_episodes_add_part_column(conn)?;
    migrate_episodes_add_display_columns(conn)?;
    migrate_add_metadata_columns(conn)
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    Ok(cols.any(|c| c.map(|c| c == column).unwrap_or(false)))
}

/// Databases created before season/episode artwork and descriptions existed
/// just need the extra nullable columns backfilled with NULL — a plain
/// `ALTER TABLE` per column, no table rebuild. The `seasons` table itself is
/// handled by the `CREATE TABLE IF NOT EXISTS` above.
fn migrate_add_metadata_columns(conn: &Connection) -> rusqlite::Result<()> {
    if !table_has_column(conn, "shows", "overview")? {
        conn.execute_batch(
            "ALTER TABLE shows ADD COLUMN overview TEXT;
             ALTER TABLE shows ADD COLUMN poster_path TEXT;",
        )?;
    }
    if !table_has_column(conn, "episodes", "overview")? {
        conn.execute_batch(
            "ALTER TABLE episodes ADD COLUMN overview TEXT;
             ALTER TABLE episodes ADD COLUMN still_path TEXT;",
        )?;
    }
    Ok(())
}

fn episodes_has_part_column(conn: &Connection) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare("PRAGMA table_info(episodes)")?;
    let mut cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    Ok(cols.any(|c| c.map(|c| c == "part").unwrap_or(false)))
}

/// Databases created before the `part` column existed have
/// `UNIQUE(show_id, season, episode)` baked into the table definition.
/// SQLite can't ALTER a UNIQUE constraint, so upgrade by recreating the
/// table, preserving `id` (which `progress.episode_id` references).
fn migrate_episodes_add_part_column(conn: &Connection) -> rusqlite::Result<()> {
    if episodes_has_part_column(conn)? {
        return Ok(());
    }
    // `progress.episode_id` has a FOREIGN KEY REFERENCES episodes(id), and
    // this connection runs with `PRAGMA foreign_keys = ON`, so SQLite
    // refuses to DROP TABLE episodes while progress rows still reference
    // it. Follow SQLite's documented procedure for schema changes on a
    // table that is the target of foreign keys: turn enforcement off for
    // the duration of the rebuild (the pragma can't be toggled while a
    // transaction is active, so this happens before the transaction
    // starts), do the rebuild inside a `rusqlite::Transaction` rather than
    // literal BEGIN/COMMIT strings so a partial failure (e.g. `episodes_new`
    // already existing from an aborted earlier attempt) rolls back
    // automatically via `Drop` instead of leaving this connection stuck in
    // a phantom open transaction, then restore enforcement no matter how
    // the rebuild attempt turned out.
    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;

    let rebuild_result = (|| -> rusqlite::Result<()> {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(
            "CREATE TABLE episodes_new (
                id INTEGER PRIMARY KEY,
                show_id INTEGER NOT NULL REFERENCES shows(id),
                season INTEGER NOT NULL,
                episode INTEGER NOT NULL,
                part INTEGER NOT NULL DEFAULT 1,
                display_season INTEGER NOT NULL,
                display_episode INTEGER NOT NULL,
                title TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                duration_seconds REAL,
                excluded INTEGER NOT NULL DEFAULT 0,
                UNIQUE(show_id, season, episode, part)
            );
            INSERT INTO episodes_new
                (id, show_id, season, episode, part, display_season, display_episode,
                 title, file_path, duration_seconds, excluded)
            SELECT id, show_id, season, episode, 1, season, episode,
                   title, file_path, duration_seconds, excluded
            FROM episodes;
            DROP TABLE episodes;
            ALTER TABLE episodes_new RENAME TO episodes;",
        )?;
        tx.commit()
    })();

    // Restore enforcement regardless of whether the rebuild above
    // succeeded or failed — this must not be skipped by an early `?`.
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;

    rebuild_result
}

fn episodes_has_display_columns(conn: &Connection) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare("PRAGMA table_info(episodes)")?;
    let mut cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    Ok(cols.any(|c| c.map(|c| c == "display_season").unwrap_or(false)))
}

/// Databases created before `display_season`/`display_episode` existed just
/// need the columns backfilled from `season`/`episode` — unlike the `part`
/// migration, this doesn't touch the `UNIQUE` constraint, so a plain
/// `ALTER TABLE` suffices without a full table rebuild.
fn migrate_episodes_add_display_columns(conn: &Connection) -> rusqlite::Result<()> {
    if episodes_has_display_columns(conn)? {
        return Ok(());
    }
    conn.execute_batch(
        "ALTER TABLE episodes ADD COLUMN display_season INTEGER;
         ALTER TABLE episodes ADD COLUMN display_episode INTEGER;
         UPDATE episodes SET display_season = season, display_episode = episode;",
    )
}

pub fn upsert_show(conn: &Connection, name: &str, dir_path: &str) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO shows (name, dir_path) VALUES (?1, ?2)
         ON CONFLICT(dir_path) DO UPDATE SET name = excluded.name",
        params![name, dir_path],
    )?;
    conn.query_row(
        "SELECT id FROM shows WHERE dir_path = ?1",
        params![dir_path],
        |row| row.get(0),
    )
}

fn row_to_show(row: &rusqlite::Row) -> rusqlite::Result<Show> {
    Ok(Show {
        id: row.get(0)?,
        name: row.get(1)?,
        dir_path: row.get(2)?,
        overview: row.get(3)?,
        poster_path: row.get(4)?,
    })
}

const SHOW_COLUMNS: &str = "id, name, dir_path, overview, poster_path";

pub fn list_shows(conn: &Connection) -> rusqlite::Result<Vec<Show>> {
    let mut stmt = conn.prepare(&format!("SELECT {SHOW_COLUMNS} FROM shows ORDER BY name"))?;
    let rows = stmt.query_map([], row_to_show)?;
    rows.collect()
}

pub fn get_show(conn: &Connection, id: i64) -> rusqlite::Result<Option<Show>> {
    conn.query_row(
        &format!("SELECT {SHOW_COLUMNS} FROM shows WHERE id = ?1"),
        params![id],
        row_to_show,
    )
    .optional()
}

pub fn upsert_show_metadata(
    conn: &Connection,
    show_id: i64,
    overview: Option<&str>,
    poster_path: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE shows SET overview = ?2, poster_path = ?3 WHERE id = ?1",
        params![show_id, overview, poster_path],
    )?;
    Ok(())
}

/// True when the show has no `overview` yet — the scan uses this to skip the
/// TMDB series-details call on rescans, mirroring the title guard.
pub fn show_needs_metadata(conn: &Connection, show_id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT overview IS NULL FROM shows WHERE id = ?1",
        params![show_id],
        |row| row.get::<_, i64>(0).map(|v| v != 0),
    )
}

pub fn upsert_season(
    conn: &Connection,
    show_id: i64,
    season_number: i64,
    name: Option<&str>,
    overview: Option<&str>,
    poster_path: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO seasons (show_id, season_number, name, overview, poster_path)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(show_id, season_number) DO UPDATE SET
            name = excluded.name,
            overview = excluded.overview,
            poster_path = excluded.poster_path",
        params![show_id, season_number, name, overview, poster_path],
    )?;
    Ok(())
}

pub fn list_seasons(conn: &Connection, show_id: i64) -> rusqlite::Result<Vec<Season>> {
    let mut stmt = conn.prepare(
        "SELECT show_id, season_number, name, overview, poster_path
         FROM seasons WHERE show_id = ?1 ORDER BY season_number",
    )?;
    let rows = stmt.query_map(params![show_id], |row| {
        Ok(Season {
            show_id: row.get(0)?,
            season_number: row.get(1)?,
            name: row.get(2)?,
            overview: row.get(3)?,
            poster_path: row.get(4)?,
        })
    })?;
    rows.collect()
}

/// Test-only convenience wrapper: production scanning always goes through
/// `upsert_episode_with_display`, which resolves the real display season and
/// episode; tests that don't care about that distinction can default it to
/// the sort season/episode via this helper.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn upsert_episode(
    conn: &Connection,
    show_id: i64,
    season: i64,
    episode: i64,
    part: i64,
    title: &str,
    file_path: &str,
    duration_seconds: Option<f64>,
) -> rusqlite::Result<i64> {
    upsert_episode_with_display(
        conn,
        show_id,
        season,
        episode,
        part,
        season,
        episode,
        title,
        file_path,
        duration_seconds,
    )
}

// `display_season`/`display_episode` bring this to 10 parameters; a
// params-struct refactor is out of scope for this change, so silence the
// lint rather than reshape the API.
#[allow(clippy::too_many_arguments)]
pub fn upsert_episode_with_display(
    conn: &Connection,
    show_id: i64,
    season: i64,
    episode: i64,
    part: i64,
    display_season: i64,
    display_episode: i64,
    title: &str,
    file_path: &str,
    duration_seconds: Option<f64>,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO episodes
            (show_id, season, episode, part, display_season, display_episode, title, file_path, duration_seconds)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(show_id, season, episode, part) DO UPDATE SET
            display_season = excluded.display_season,
            display_episode = excluded.display_episode,
            title = excluded.title,
            file_path = excluded.file_path,
            duration_seconds = excluded.duration_seconds",
        params![
            show_id,
            season,
            episode,
            part,
            display_season,
            display_episode,
            title,
            file_path,
            duration_seconds
        ],
    )?;
    conn.query_row(
        "SELECT id FROM episodes WHERE show_id = ?1 AND season = ?2 AND episode = ?3 AND part = ?4",
        params![show_id, season, episode, part],
        |row| row.get(0),
    )
}

/// Looks up a previously stored title for the real (target) episode
/// identified by `display_season`/`display_episode`, independent of which
/// local slot or part it was scanned into.
pub fn get_episode_title(
    conn: &Connection,
    show_id: i64,
    display_season: i64,
    display_episode: i64,
) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT title FROM episodes
         WHERE show_id = ?1 AND display_season = ?2 AND display_episode = ?3
         LIMIT 1",
        params![show_id, display_season, display_episode],
        |row| row.get(0),
    )
    .optional()
}

fn row_to_episode(row: &rusqlite::Row) -> rusqlite::Result<Episode> {
    Ok(Episode {
        id: row.get(0)?,
        show_id: row.get(1)?,
        season: row.get(2)?,
        episode: row.get(3)?,
        part: row.get(4)?,
        display_season: row.get(5)?,
        display_episode: row.get(6)?,
        title: row.get(7)?,
        file_path: row.get(8)?,
        duration_seconds: row.get(9)?,
        excluded: row.get::<_, i64>(10)? != 0,
        overview: row.get(11)?,
        still_path: row.get(12)?,
    })
}

const EPISODE_COLUMNS: &str = "id, show_id, season, episode, part, display_season, \
    display_episode, title, file_path, duration_seconds, excluded, overview, still_path";

pub fn set_episode_metadata(
    conn: &Connection,
    episode_id: i64,
    overview: Option<&str>,
    still_path: Option<&str>,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE episodes SET overview = ?2, still_path = ?3 WHERE id = ?1",
        params![episode_id, overview, still_path],
    )?;
    Ok(())
}

/// True when the episode slot either doesn't exist yet or has no `overview` —
/// lets a rescan skip the TMDB season fetch for episodes already enriched,
/// the same way `get_episode_title` guards titles. Keyed by the sort
/// `(season, episode, part)` slot, since that's what scanning has in hand
/// before the row is upserted.
pub fn episode_slot_needs_metadata(
    conn: &Connection,
    show_id: i64,
    season: i64,
    episode: i64,
    part: i64,
) -> rusqlite::Result<bool> {
    let overview: Option<Option<String>> = conn
        .query_row(
            "SELECT overview FROM episodes
             WHERE show_id = ?1 AND season = ?2 AND episode = ?3 AND part = ?4",
            params![show_id, season, episode, part],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match overview {
        None => true,
        Some(ov) => ov.is_none(),
    })
}

pub fn list_episodes(conn: &Connection, show_id: i64) -> rusqlite::Result<Vec<Episode>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EPISODE_COLUMNS} FROM episodes WHERE show_id = ?1 ORDER BY season, episode, part"
    ))?;
    let rows = stmt.query_map(params![show_id], row_to_episode)?;
    rows.collect()
}

pub fn get_episode(conn: &Connection, id: i64) -> rusqlite::Result<Option<Episode>> {
    conn.query_row(
        &format!("SELECT {EPISODE_COLUMNS} FROM episodes WHERE id = ?1"),
        params![id],
        row_to_episode,
    )
    .optional()
}

pub fn delete_episodes_not_in(
    conn: &Connection,
    show_id: i64,
    keep_file_paths: &[String],
) -> rusqlite::Result<usize> {
    let existing = list_episodes(conn, show_id)?;
    let mut removed = 0;
    for episode in existing {
        if !keep_file_paths.contains(&episode.file_path) {
            conn.execute(
                "DELETE FROM progress WHERE episode_id = ?1",
                params![episode.id],
            )?;
            conn.execute("DELETE FROM episodes WHERE id = ?1", params![episode.id])?;
            removed += 1;
        }
    }
    Ok(removed)
}

pub fn set_excluded(conn: &Connection, episode_id: i64, excluded: bool) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE episodes SET excluded = ?1 WHERE id = ?2",
        params![excluded as i64, episode_id],
    )?;
    Ok(())
}

pub fn get_progress(conn: &Connection, episode_id: i64) -> rusqlite::Result<Option<Progress>> {
    conn.query_row(
        "SELECT episode_id, position_seconds, watched FROM progress WHERE episode_id = ?1",
        params![episode_id],
        |row| {
            Ok(Progress {
                episode_id: row.get(0)?,
                position_seconds: row.get(1)?,
                watched: row.get::<_, i64>(2)? != 0,
            })
        },
    )
    .optional()
}

pub fn upsert_progress(
    conn: &Connection,
    episode_id: i64,
    position_seconds: f64,
    watched: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO progress (episode_id, position_seconds, watched, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'))
         ON CONFLICT(episode_id) DO UPDATE SET
            position_seconds = excluded.position_seconds,
            watched = excluded.watched,
            updated_at = excluded.updated_at",
        params![episode_id, position_seconds, watched as i64],
    )?;
    Ok(())
}

pub fn set_watched(conn: &Connection, episode_id: i64, watched: bool) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO progress (episode_id, position_seconds, watched, updated_at)
         VALUES (?1, 0, ?2, datetime('now'))
         ON CONFLICT(episode_id) DO UPDATE SET
            position_seconds = excluded.position_seconds,
            watched = excluded.watched,
            updated_at = excluded.updated_at",
        params![episode_id, watched as i64],
    )?;
    Ok(())
}

pub fn reset_show_progress(conn: &Connection, show_id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE progress SET position_seconds = 0, watched = 0, updated_at = datetime('now')
         WHERE episode_id IN (SELECT id FROM episodes WHERE show_id = ?1)",
        params![show_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn upsert_show_is_idempotent_on_dir_path() {
        let conn = conn();
        let id1 = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let id2 = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        assert_eq!(id1, id2);
        assert_eq!(list_shows(&conn).unwrap().len(), 1);
    }

    #[test]
    fn upsert_show_updates_name_on_conflict() {
        let conn = conn();
        upsert_show(&conn, "Old Name", "/tv/show").unwrap();
        upsert_show(&conn, "New Name", "/tv/show").unwrap();
        assert_eq!(list_shows(&conn).unwrap()[0].name, "New Name");
    }

    #[test]
    fn get_show_returns_none_for_unknown_id() {
        let conn = conn();
        assert!(get_show(&conn, 999).unwrap().is_none());
    }

    #[test]
    fn get_show_returns_matching_show() {
        let conn = conn();
        let id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let show = get_show(&conn, id).unwrap().unwrap();
        assert_eq!(show.name, "Breaking Bad");
        assert_eq!(show.dir_path, "/tv/Breaking Bad");
    }

    #[test]
    fn upsert_episode_is_idempotent_and_updates_fields() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id1 = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();
        let ep_id2 = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        assert_eq!(ep_id1, ep_id2);
        let episodes = list_episodes(&conn, show_id).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].duration_seconds, Some(2700.0));
    }

    #[test]
    fn get_episode_returns_matching_episode() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        let episode = get_episode(&conn, ep_id).unwrap().unwrap();
        assert_eq!(episode.title, "Pilot");
        assert_eq!(episode.duration_seconds, Some(2700.0));
        assert!(get_episode(&conn, 999).unwrap().is_none());
    }

    #[test]
    fn delete_episodes_not_in_removes_missing_files() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();
        upsert_episode(
            &conn,
            show_id,
            1,
            2,
            1,
            "Cat's in the Bag",
            "/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v",
            None,
        )
        .unwrap();

        let removed = delete_episodes_not_in(
            &conn,
            show_id,
            &["/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v".to_string()],
        )
        .unwrap();

        assert_eq!(removed, 1);
        let episodes = list_episodes(&conn, show_id).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].episode, 2);
    }

    #[test]
    fn set_excluded_toggles_flag() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        set_excluded(&conn, ep, true).unwrap();
        assert!(list_episodes(&conn, show_id).unwrap()[0].excluded);

        set_excluded(&conn, ep, false).unwrap();
        assert!(!list_episodes(&conn, show_id).unwrap()[0].excluded);
    }

    #[test]
    fn get_progress_returns_none_when_unset() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();
        assert!(get_progress(&conn, ep).unwrap().is_none());
    }

    #[test]
    fn progress_upsert_overwrites_previous_value() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();

        upsert_progress(&conn, ep, 100.0, false).unwrap();
        upsert_progress(&conn, ep, 2690.0, true).unwrap();

        let progress = get_progress(&conn, ep).unwrap().unwrap();
        assert_eq!(progress.position_seconds, 2690.0);
        assert!(progress.watched);
    }

    #[test]
    fn set_watched_creates_progress_row_when_missing() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        assert!(get_progress(&conn, ep).unwrap().is_none());

        set_watched(&conn, ep, true).unwrap();

        let progress = get_progress(&conn, ep).unwrap().unwrap();
        assert!(progress.watched);
        assert_eq!(progress.position_seconds, 0.0);
    }

    #[test]
    fn set_watched_resets_position_seconds() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        upsert_progress(&conn, ep, 754.0, false).unwrap();

        set_watched(&conn, ep, true).unwrap();
        let progress = get_progress(&conn, ep).unwrap().unwrap();
        assert!(progress.watched);
        assert_eq!(
            progress.position_seconds, 0.0,
            "marking watched via the toggle should reset the resume position"
        );

        upsert_progress(&conn, ep, 900.0, true).unwrap();
        set_watched(&conn, ep, false).unwrap();
        let progress = get_progress(&conn, ep).unwrap().unwrap();
        assert!(!progress.watched);
        assert_eq!(
            progress.position_seconds, 0.0,
            "marking unwatched via the toggle should reset the resume position"
        );
    }

    #[test]
    fn reset_show_progress_only_resets_the_target_show() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep1 = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        let ep2 = upsert_episode(
            &conn,
            show_id,
            1,
            2,
            1,
            "Cat's in the Bag",
            "/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v",
            Some(2600.0),
        )
        .unwrap();
        upsert_progress(&conn, ep1, 2700.0, true).unwrap();
        upsert_progress(&conn, ep2, 400.0, false).unwrap();

        let other_show_id = upsert_show(&conn, "Better Call Saul", "/tv/Better Call Saul").unwrap();
        let other_ep = upsert_episode(
            &conn,
            other_show_id,
            1,
            1,
            1,
            "Uno",
            "/tv/Better Call Saul/S01E01 - Uno.m4v",
            Some(2800.0),
        )
        .unwrap();
        upsert_progress(&conn, other_ep, 2800.0, true).unwrap();

        reset_show_progress(&conn, show_id).unwrap();

        let p1 = get_progress(&conn, ep1).unwrap().unwrap();
        assert!(!p1.watched);
        assert_eq!(p1.position_seconds, 0.0);

        let p2 = get_progress(&conn, ep2).unwrap().unwrap();
        assert!(!p2.watched);
        assert_eq!(p2.position_seconds, 0.0);

        let other = get_progress(&conn, other_ep).unwrap().unwrap();
        assert!(
            other.watched,
            "resetting one show must not affect another show's progress"
        );
        assert_eq!(other.position_seconds, 2800.0);
    }

    #[test]
    fn delete_episodes_not_in_removes_progress_too() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep1 = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();
        upsert_episode(
            &conn,
            show_id,
            1,
            2,
            1,
            "Cat's in the Bag",
            "/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v",
            None,
        )
        .unwrap();
        upsert_progress(&conn, ep1, 120.0, false).unwrap();

        delete_episodes_not_in(
            &conn,
            show_id,
            &["/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v".to_string()],
        )
        .unwrap();

        assert!(get_progress(&conn, ep1).unwrap().is_none());
    }

    #[test]
    fn upsert_episode_allows_multiple_parts_for_the_same_season_episode() {
        let conn = conn();
        let show_id = upsert_show(&conn, "NCIS", "/tv/NCIS").unwrap();
        let part1 = upsert_episode(
            &conn,
            show_id,
            20,
            10,
            1,
            "Crossover",
            "/tv/NCIS/NCIS.S20.E10.part1.m4v",
            None,
        )
        .unwrap();
        let part2 = upsert_episode(
            &conn,
            show_id,
            20,
            10,
            2,
            "Crossover",
            "/tv/NCIS/NCIS.S20.E10.part2.m4v",
            None,
        )
        .unwrap();

        assert_ne!(part1, part2, "each part must be its own episode row");
        let episodes = list_episodes(&conn, show_id).unwrap();
        assert_eq!(episodes.len(), 2);
    }

    #[test]
    fn list_episodes_orders_by_season_episode_then_part() {
        let conn = conn();
        let show_id = upsert_show(&conn, "NCIS", "/tv/NCIS").unwrap();
        // Insert out of part order to prove ORDER BY, not insertion order, wins.
        upsert_episode(
            &conn,
            show_id,
            20,
            10,
            2,
            "Crossover",
            "/tv/NCIS/part2.m4v",
            None,
        )
        .unwrap();
        upsert_episode(
            &conn,
            show_id,
            20,
            10,
            1,
            "Crossover",
            "/tv/NCIS/part1.m4v",
            None,
        )
        .unwrap();
        upsert_episode(
            &conn,
            show_id,
            20,
            10,
            3,
            "Crossover",
            "/tv/NCIS/part3.m4v",
            None,
        )
        .unwrap();

        let episodes = list_episodes(&conn, show_id).unwrap();
        let parts: Vec<i64> = episodes.iter().map(|e| e.part).collect();
        assert_eq!(parts, vec![1, 2, 3]);
    }

    #[test]
    fn upsert_episode_with_display_stores_display_season_and_episode_distinct_from_sort_keys() {
        let conn = conn();
        let show_id = upsert_show(&conn, "NCIS LA", "/tv/NCIS LA").unwrap();
        let ep_id = upsert_episode_with_display(
            &conn,
            show_id,
            3,
            21,
            1,
            2,
            21,
            "Pa Make Loa (Touch of Death) (I)",
            "/tv/NCIS LA/NCIS LA.S03.E21.part1.m4v",
            None,
        )
        .unwrap();

        let episode = get_episode(&conn, ep_id).unwrap().unwrap();
        assert_eq!(episode.season, 3);
        assert_eq!(episode.episode, 21);
        assert_eq!(episode.display_season, 2);
        assert_eq!(episode.display_episode, 21);
    }

    #[test]
    fn upsert_episode_defaults_display_season_and_episode_to_sort_keys() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        let episode = get_episode(&conn, ep_id).unwrap().unwrap();
        assert_eq!(episode.display_season, 1);
        assert_eq!(episode.display_episode, 1);
    }

    #[test]
    fn get_episode_title_matches_by_display_season_and_episode_not_sort_keys() {
        let conn = conn();
        let show_id = upsert_show(&conn, "NCIS LA", "/tv/NCIS LA").unwrap();
        // Two parts share the same local (season, episode) slot but resolve
        // to different real target episodes, so each must get its own title.
        upsert_episode_with_display(
            &conn,
            show_id,
            3,
            21,
            1,
            2,
            21,
            "Pa Make Loa (Touch of Death) (I)",
            "/tv/NCIS LA/NCIS LA.S03.E21.part1.m4v",
            None,
        )
        .unwrap();
        upsert_episode_with_display(
            &conn,
            show_id,
            3,
            21,
            2,
            3,
            21,
            "Touch of Death (II)",
            "/tv/NCIS LA/NCIS LA.S03.E21.part2.m4v",
            None,
        )
        .unwrap();

        assert_eq!(
            get_episode_title(&conn, show_id, 2, 21).unwrap(),
            Some("Pa Make Loa (Touch of Death) (I)".to_string())
        );
        assert_eq!(
            get_episode_title(&conn, show_id, 3, 21).unwrap(),
            Some("Touch of Death (II)".to_string())
        );
        assert_eq!(get_episode_title(&conn, show_id, 9, 9).unwrap(), None);
    }

    #[test]
    fn migrate_backfills_display_columns_for_a_pre_display_database() {
        let conn = Connection::open_in_memory().unwrap();
        // Recreate the schema as it existed after the `part` column landed
        // but before `display_season`/`display_episode` existed.
        conn.execute_batch(
            "CREATE TABLE shows (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                dir_path TEXT NOT NULL UNIQUE
            );
            CREATE TABLE episodes (
                id INTEGER PRIMARY KEY,
                show_id INTEGER NOT NULL REFERENCES shows(id),
                season INTEGER NOT NULL,
                episode INTEGER NOT NULL,
                part INTEGER NOT NULL DEFAULT 1,
                title TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                duration_seconds REAL,
                excluded INTEGER NOT NULL DEFAULT 0,
                UNIQUE(show_id, season, episode, part)
            );
            CREATE TABLE progress (
                episode_id INTEGER PRIMARY KEY REFERENCES episodes(id),
                position_seconds REAL NOT NULL DEFAULT 0,
                watched INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );
            INSERT INTO shows (id, name, dir_path) VALUES (1, 'NCIS', '/tv/NCIS');
            INSERT INTO episodes (id, show_id, season, episode, part, title, file_path)
                VALUES (1, 1, 20, 10, 1, 'Crossover', '/tv/NCIS/NCIS.S20.E10.part1.m4v');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        let episode = get_episode(&conn, 1).unwrap().unwrap();
        assert_eq!(episode.display_season, 20);
        assert_eq!(episode.display_episode, 10);

        // Running migrate() again is a no-op (idempotent).
        migrate(&conn).unwrap();
        let episode = get_episode(&conn, 1).unwrap().unwrap();
        assert_eq!(episode.display_season, 20);
        assert_eq!(episode.display_episode, 10);
    }

    #[test]
    fn migrate_upgrades_a_pre_part_database_in_place() {
        let conn = Connection::open_in_memory().unwrap();
        // Recreate the schema exactly as it existed before the `part` column,
        // including the old UNIQUE(show_id, season, episode) constraint.
        conn.execute_batch(
            "CREATE TABLE shows (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                dir_path TEXT NOT NULL UNIQUE
            );
            CREATE TABLE episodes (
                id INTEGER PRIMARY KEY,
                show_id INTEGER NOT NULL REFERENCES shows(id),
                season INTEGER NOT NULL,
                episode INTEGER NOT NULL,
                title TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                duration_seconds REAL,
                excluded INTEGER NOT NULL DEFAULT 0,
                UNIQUE(show_id, season, episode)
            );
            CREATE TABLE progress (
                episode_id INTEGER PRIMARY KEY REFERENCES episodes(id),
                position_seconds REAL NOT NULL DEFAULT 0,
                watched INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );
            INSERT INTO shows (id, name, dir_path) VALUES (1, 'NCIS', '/tv/NCIS');
            INSERT INTO episodes (id, show_id, season, episode, title, file_path)
                VALUES (1, 1, 20, 10, 'Crossover', '/tv/NCIS/NCIS.S20.E10.part3.m4v');
            INSERT INTO progress (episode_id, position_seconds, watched, updated_at)
                VALUES (1, 120.0, 0, '2026-01-01T00:00:00');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        // Old row survives with the same id, defaulted to part 1.
        let episode = get_episode(&conn, 1).unwrap().unwrap();
        assert_eq!(episode.part, 1);
        assert_eq!(episode.title, "Crossover");
        assert_eq!(episode.display_season, 20);
        assert_eq!(episode.display_episode, 10);

        // progress survived the table recreation (same episode_id).
        assert_eq!(
            get_progress(&conn, 1).unwrap().unwrap().position_seconds,
            120.0
        );

        // The new UNIQUE(show_id, season, episode, part) constraint is live:
        // a second part for the same season/episode can now be inserted.
        let part2 = upsert_episode(
            &conn,
            1,
            20,
            10,
            2,
            "Crossover",
            "/tv/NCIS/NCIS.S20.E10.part2.m4v",
            None,
        )
        .unwrap();
        assert_ne!(part2, episode.id);

        // Running migrate() again is a no-op (idempotent).
        migrate(&conn).unwrap();
        assert_eq!(list_episodes(&conn, 1).unwrap().len(), 2);
    }

    #[test]
    fn episode_metadata_defaults_to_none_for_a_freshly_scanned_episode() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        let episode = get_episode(&conn, ep_id).unwrap().unwrap();
        assert_eq!(episode.overview, None);
        assert_eq!(episode.still_path, None);
    }

    #[test]
    fn set_episode_metadata_persists_overview_and_still_path() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        set_episode_metadata(
            &conn,
            ep_id,
            Some("A high school chemistry teacher turns to crime."),
            Some("/still01.jpg"),
        )
        .unwrap();

        let episode = get_episode(&conn, ep_id).unwrap().unwrap();
        assert_eq!(
            episode.overview.as_deref(),
            Some("A high school chemistry teacher turns to crime.")
        );
        assert_eq!(episode.still_path.as_deref(), Some("/still01.jpg"));
    }

    #[test]
    fn episode_slot_needs_metadata_is_true_when_the_slot_is_missing() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        assert!(episode_slot_needs_metadata(&conn, show_id, 1, 1, 1).unwrap());
    }

    #[test]
    fn episode_slot_needs_metadata_flips_false_once_an_overview_is_set() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        assert!(episode_slot_needs_metadata(&conn, show_id, 1, 1, 1).unwrap());
        set_episode_metadata(&conn, ep_id, Some("Pilot synopsis."), None).unwrap();
        assert!(!episode_slot_needs_metadata(&conn, show_id, 1, 1, 1).unwrap());
    }

    #[test]
    fn show_metadata_defaults_to_none_and_persists_once_set() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();

        let show = get_show(&conn, show_id).unwrap().unwrap();
        assert_eq!(show.overview, None);
        assert_eq!(show.poster_path, None);
        assert!(show_needs_metadata(&conn, show_id).unwrap());

        upsert_show_metadata(
            &conn,
            show_id,
            Some("Walt breaks bad."),
            Some("/poster.jpg"),
        )
        .unwrap();

        let show = get_show(&conn, show_id).unwrap().unwrap();
        assert_eq!(show.overview.as_deref(), Some("Walt breaks bad."));
        assert_eq!(show.poster_path.as_deref(), Some("/poster.jpg"));
        assert!(!show_needs_metadata(&conn, show_id).unwrap());
    }

    #[test]
    fn upsert_show_does_not_clobber_metadata_on_rescan() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        upsert_show_metadata(
            &conn,
            show_id,
            Some("Walt breaks bad."),
            Some("/poster.jpg"),
        )
        .unwrap();

        // A rescan re-upserts the show by dir_path.
        upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();

        let show = get_show(&conn, show_id).unwrap().unwrap();
        assert_eq!(show.overview.as_deref(), Some("Walt breaks bad."));
        assert_eq!(show.poster_path.as_deref(), Some("/poster.jpg"));
    }

    #[test]
    fn upsert_season_is_idempotent_and_list_seasons_orders_by_number() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();

        upsert_season(
            &conn,
            show_id,
            2,
            Some("Season 2"),
            Some("S2 overview"),
            Some("/s2.jpg"),
        )
        .unwrap();
        upsert_season(
            &conn,
            show_id,
            1,
            Some("Season 1"),
            Some("S1 overview"),
            Some("/s1.jpg"),
        )
        .unwrap();
        // Re-upsert season 1 with a corrected overview.
        upsert_season(
            &conn,
            show_id,
            1,
            Some("Season 1"),
            Some("S1 fixed"),
            Some("/s1.jpg"),
        )
        .unwrap();

        let seasons = list_seasons(&conn, show_id).unwrap();
        assert_eq!(seasons.len(), 2);
        assert_eq!(seasons[0].season_number, 1);
        assert_eq!(seasons[0].overview.as_deref(), Some("S1 fixed"));
        assert_eq!(seasons[1].season_number, 2);
        assert_eq!(seasons[1].poster_path.as_deref(), Some("/s2.jpg"));
    }

    #[test]
    fn migrate_adds_metadata_columns_and_seasons_table_to_a_pre_metadata_database() {
        let conn = Connection::open_in_memory().unwrap();
        // The schema as it existed after display columns landed but before
        // any artwork/description metadata.
        conn.execute_batch(
            "CREATE TABLE shows (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                dir_path TEXT NOT NULL UNIQUE
            );
            CREATE TABLE episodes (
                id INTEGER PRIMARY KEY,
                show_id INTEGER NOT NULL REFERENCES shows(id),
                season INTEGER NOT NULL,
                episode INTEGER NOT NULL,
                part INTEGER NOT NULL DEFAULT 1,
                display_season INTEGER NOT NULL,
                display_episode INTEGER NOT NULL,
                title TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                duration_seconds REAL,
                excluded INTEGER NOT NULL DEFAULT 0,
                UNIQUE(show_id, season, episode, part)
            );
            CREATE TABLE progress (
                episode_id INTEGER PRIMARY KEY REFERENCES episodes(id),
                position_seconds REAL NOT NULL DEFAULT 0,
                watched INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );
            INSERT INTO shows (id, name, dir_path) VALUES (1, 'NCIS', '/tv/NCIS');
            INSERT INTO episodes
                (id, show_id, season, episode, part, display_season, display_episode, title, file_path)
                VALUES (1, 1, 20, 10, 1, 20, 10, 'Crossover', '/tv/NCIS/NCIS.S20.E10.m4v');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        // New columns exist and default to NULL for the pre-existing rows.
        let show = get_show(&conn, 1).unwrap().unwrap();
        assert_eq!(show.overview, None);
        let episode = get_episode(&conn, 1).unwrap().unwrap();
        assert_eq!(episode.overview, None);
        assert_eq!(episode.still_path, None);

        // The seasons table is usable.
        upsert_season(&conn, 1, 20, Some("Season 20"), Some("ov"), None).unwrap();
        assert_eq!(list_seasons(&conn, 1).unwrap().len(), 1);

        // Idempotent.
        migrate(&conn).unwrap();
        assert_eq!(list_seasons(&conn, 1).unwrap().len(), 1);
    }

    #[test]
    fn migrate_recovers_foreign_keys_and_autocommit_after_a_failed_add_part_column_attempt() {
        let conn = Connection::open_in_memory().unwrap();
        // Recreate the pre-`part` schema, and additionally pre-create
        // `episodes_new` to force the rebuild's `CREATE TABLE episodes_new`
        // statement to fail with a name collision — simulating a prior
        // migration attempt that was interrupted on this same live
        // connection (not a process crash, which SQLite's own rollback
        // journal already recovers from cleanly on next connection open).
        conn.execute_batch(
            "CREATE TABLE shows (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL UNIQUE,
                dir_path TEXT NOT NULL UNIQUE
            );
            CREATE TABLE episodes (
                id INTEGER PRIMARY KEY,
                show_id INTEGER NOT NULL REFERENCES shows(id),
                season INTEGER NOT NULL,
                episode INTEGER NOT NULL,
                title TEXT NOT NULL,
                file_path TEXT NOT NULL UNIQUE,
                duration_seconds REAL,
                excluded INTEGER NOT NULL DEFAULT 0,
                UNIQUE(show_id, season, episode)
            );
            CREATE TABLE episodes_new (bogus INTEGER);",
        )
        .unwrap();

        let result = migrate_episodes_add_part_column(&conn);
        assert!(
            result.is_err(),
            "the episodes_new name collision must make the rebuild fail"
        );

        // The connection must not be left inside a phantom open transaction.
        assert!(
            conn.is_autocommit(),
            "connection must be back in autocommit mode after a failed migration attempt"
        );

        // Foreign key enforcement must have been restored, not left OFF.
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            fk, 1,
            "foreign_keys must be restored to ON even after a failed migration attempt"
        );

        // The connection must still be usable for ordinary queries.
        let one: i64 = conn.query_row("SELECT 1", [], |row| row.get(0)).unwrap();
        assert_eq!(one, 1);
    }
}
