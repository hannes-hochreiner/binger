# Cross-over Episodes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let binger correctly store, list, and auto-play every part of a
multi-file cross-over episode (`NCIS.S20.E10.part1.m4v`,
`.part2.m4v`, `.part3.m4v`) instead of silently overwriting all but the
last-scanned part.

**Architecture:** Each part becomes its own fully independent `episodes`
row, distinguished by a new `part` column, ordered right after its
siblings by `(season, episode, part)`. Every existing per-episode
mechanism (exclude, watched, progress, streaming, autoplay-on-`ended`)
already operates per-row and needs no new logic — once parts sort
correctly, the existing autoplay chain plays them back-to-back for free.
The UI appends `" (part N)"` to the label only when `part > 1`.

**Tech Stack:** Rust (axum + rusqlite), vanilla JS frontend, `cargo test`
for all backend tests.

## Global Constraints

- Regex for filenames: `^(?:.*\.)?[Ss](\d{2})\.[Ee](\d{2})(?:\.part(\d+))?\.m4v$` — part digits captured, defaulting to `1` when the `.partN` suffix is absent.
- DB: `UNIQUE(show_id, season, episode)` becomes `UNIQUE(show_id, season, episode, part)`; existing databases must be migrated by recreating the `episodes` table (SQLite cannot alter a `UNIQUE` constraint in place), preserving existing `id` values because `progress.episode_id` depends on them.
- `get_episode_title` stays part-agnostic (matches on `show_id`/`season`/`episode` only, `ORDER BY part ASC LIMIT 1`) so a cross-over event triggers exactly one TMDB lookup, reused for every part.
- Label format is exactly `" (part N)"` (leading space, lowercase "part", no total-parts count), appended only when `part > 1`. Ordinary episodes must render byte-identical to today.
- No merging of parts into one UI row, no combined watched/progress state — every part keeps its own exclude/watched/progress/streaming behavior.

---

### Task 1: Capture the part number in `filename.rs`

**Files:**
- Modify: `src/filename.rs`

**Interfaces:**
- Produces: `ParsedEpisode { season: i64, episode: i64, part: i64 }` (new `part` field). `parse_episode_filename(filename: &str) -> Option<ParsedEpisode>` signature unchanged. Downstream tasks (scan.rs, Task 2) read `parsed.part`.

- [ ] **Step 1: Update the regex and struct, write failing tests**

Replace the whole file with:

```rust
use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEpisode {
    pub season: i64,
    pub episode: i64,
    pub part: i64,
}

fn pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^(?:.*\.)?[Ss](\d{2})\.[Ee](\d{2})(?:\.part(\d+))?\.m4v$").unwrap()
    })
}

pub fn parse_episode_filename(filename: &str) -> Option<ParsedEpisode> {
    let caps = pattern().captures(filename)?;
    let part = match caps.get(3) {
        Some(m) => m.as_str().parse().ok()?,
        None => 1,
    };
    Some(ParsedEpisode {
        season: caps[1].parse().ok()?,
        episode: caps[2].parse().ok()?,
        part,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dot_separated_filename_with_show_name_prefix() {
        let parsed = parse_episode_filename("NCIS.S20.E08.m4v").unwrap();
        assert_eq!(
            parsed,
            ParsedEpisode {
                season: 20,
                episode: 8,
                part: 1,
            }
        );
    }

    #[test]
    fn parses_show_name_with_spaces_and_apostrophe() {
        let parsed = parse_episode_filename("NCIS Hawai'i.S02.E10.m4v").unwrap();
        assert_eq!(parsed.season, 2);
        assert_eq!(parsed.episode, 10);
    }

    #[test]
    fn parses_lowercase_markers() {
        let parsed = parse_episode_filename("ncis.s20.e08.m4v").unwrap();
        assert_eq!(parsed.season, 20);
        assert_eq!(parsed.episode, 8);
    }

    #[test]
    fn parses_filename_with_part_suffix() {
        let parsed = parse_episode_filename("NCIS.S20.E10.part1.m4v").unwrap();
        assert_eq!(parsed.season, 20);
        assert_eq!(parsed.episode, 10);
        assert_eq!(parsed.part, 1);
    }

    #[test]
    fn parses_higher_part_numbers() {
        let parsed = parse_episode_filename("NCIS.S20.E10.part2.m4v").unwrap();
        assert_eq!(parsed.part, 2);
        let parsed = parse_episode_filename("NCIS.S20.E10.part3.m4v").unwrap();
        assert_eq!(parsed.part, 3);
    }

    #[test]
    fn defaults_part_to_one_when_no_part_suffix() {
        let parsed = parse_episode_filename("NCIS.S20.E08.m4v").unwrap();
        assert_eq!(parsed.part, 1);
    }

    #[test]
    fn rejects_single_digit_season_or_episode() {
        assert!(parse_episode_filename("NCIS.S2.E8.m4v").is_none());
    }

    #[test]
    fn rejects_non_m4v_extension() {
        assert!(parse_episode_filename("NCIS.S20.E08.mp4").is_none());
    }

    #[test]
    fn rejects_files_without_season_episode_marker() {
        assert!(parse_episode_filename("readme.m4v").is_none());
    }
}
```

- [ ] **Step 2: Run the tests**

Run: `cargo test --lib filename:: -- --nocapture`
Expected: all 9 tests in `filename::tests` PASS.

- [ ] **Step 3: Commit**

```bash
git add src/filename.rs
git commit -m "feat: capture part number when parsing episode filenames"
```

---

### Task 2: Add `part` to the data model and storage layer

**Files:**
- Modify: `src/models.rs`
- Modify: `src/db.rs`
- Modify: `src/scan.rs`
- Modify: `src/api/media.rs` (test call site only)
- Modify: `src/api/episodes.rs` (test call site only)
- Modify: `src/api/shows.rs` (test call sites only)
- Modify: `src/next_up.rs` (test helper literal only, no behavior change yet)

**Interfaces:**
- Consumes: `ParsedEpisode.part: i64` (Task 1).
- Produces: `Episode { .., part: i64, .. }` (new field, positioned after `episode`). `db::upsert_episode(conn, show_id, season, episode, part, title, file_path, duration_seconds) -> rusqlite::Result<i64>` (new `part` parameter, positioned after `episode`). `db::get_episode_title` signature **unchanged** (still ignores part). `db::migrate` transparently upgrades pre-existing databases. Task 3 depends on `Episode.part` and the new `upsert_episode` signature; Task 4 depends on `Episode.part`.

This task is one atomic unit because Rust requires every construction
site of `Episode` and every call site of `upsert_episode` in the crate to
compile together — there's no way to split it further without leaving
the crate in a non-compiling state.

- [ ] **Step 1: Add `part` to `Episode` in `src/models.rs`**

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub id: i64,
    pub show_id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub title: String,
    pub file_path: String,
    pub duration_seconds: Option<f64>,
    pub excluded: bool,
}
```

(`Show` and `Progress` are unchanged.)

- [ ] **Step 2: Update the schema, migration, and column list in `src/db.rs`**

Replace `migrate` and add the migration helpers above `upsert_show`:

```rust
pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS shows (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            dir_path TEXT NOT NULL UNIQUE
        );
        CREATE TABLE IF NOT EXISTS episodes (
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
        CREATE TABLE IF NOT EXISTS progress (
            episode_id INTEGER PRIMARY KEY REFERENCES episodes(id),
            position_seconds REAL NOT NULL DEFAULT 0,
            watched INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );",
    )?;
    migrate_episodes_add_part_column(conn)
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
    conn.execute_batch(
        "CREATE TABLE episodes_new (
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
        INSERT INTO episodes_new
            (id, show_id, season, episode, part, title, file_path, duration_seconds, excluded)
        SELECT id, show_id, season, episode, 1, title, file_path, duration_seconds, excluded
        FROM episodes;
        DROP TABLE episodes;
        ALTER TABLE episodes_new RENAME TO episodes;",
    )
}
```

Update `EPISODE_COLUMNS` and `row_to_episode`:

```rust
const EPISODE_COLUMNS: &str =
    "id, show_id, season, episode, part, title, file_path, duration_seconds, excluded";

fn row_to_episode(row: &rusqlite::Row) -> rusqlite::Result<Episode> {
    Ok(Episode {
        id: row.get(0)?,
        show_id: row.get(1)?,
        season: row.get(2)?,
        episode: row.get(3)?,
        part: row.get(4)?,
        title: row.get(5)?,
        file_path: row.get(6)?,
        duration_seconds: row.get(7)?,
        excluded: row.get::<_, i64>(8)? != 0,
    })
}
```

Update `upsert_episode`:

```rust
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
    conn.execute(
        "INSERT INTO episodes (show_id, season, episode, part, title, file_path, duration_seconds)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(show_id, season, episode, part) DO UPDATE SET
            title = excluded.title,
            file_path = excluded.file_path,
            duration_seconds = excluded.duration_seconds",
        params![show_id, season, episode, part, title, file_path, duration_seconds],
    )?;
    conn.query_row(
        "SELECT id FROM episodes WHERE show_id = ?1 AND season = ?2 AND episode = ?3 AND part = ?4",
        params![show_id, season, episode, part],
        |row| row.get(0),
    )
}
```

Update `get_episode_title`'s SQL only (signature unchanged — it stays
part-agnostic on purpose, per Global Constraints):

```rust
pub fn get_episode_title(
    conn: &Connection,
    show_id: i64,
    season: i64,
    episode: i64,
) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT title FROM episodes WHERE show_id = ?1 AND season = ?2 AND episode = ?3
         ORDER BY part ASC LIMIT 1",
        params![show_id, season, episode],
        |row| row.get(0),
    )
    .optional()
}
```

- [ ] **Step 3: Fix every existing `upsert_episode` call site to pass `part: 1`**

All 13 calls in `src/db.rs`'s test module have the identical shape
`(show_id, season, episode, title, file_path, duration)` — insert a new
line with the literal `1,` immediately after the `episode` argument line
(i.e. right before the title-string line) at each of these locations:

| Test | Line (before edit) |
|---|---|
| `upsert_episode_is_idempotent_and_updates_fields` (`ep_id1`) | 262 |
| `upsert_episode_is_idempotent_and_updates_fields` (`ep_id2`) | 272 |
| `get_episode_returns_matching_episode` | 292 |
| `delete_episodes_not_in_removes_missing_files` (1st) | 312 |
| `delete_episodes_not_in_removes_missing_files` (2nd) | 322 |
| `set_excluded_toggles_flag` | 350 |
| `get_progress_returns_none_when_unset` | 372 |
| `progress_upsert_overwrites_previous_value` | 389 |
| `set_watched_creates_progress_row_when_missing` | 412 |
| `set_watched_preserves_position_seconds` | 436 |
| `delete_episodes_not_in_removes_progress_too` (`ep1`) | 469 |
| `delete_episodes_not_in_removes_progress_too` (2nd) | 479 |

Worked example (the first one, `upsert_episode_is_idempotent_and_updates_fields`):

```rust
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
```

Apply the same one-line insertion (a new `1,` line right before the
title-string line) at every other location in the table above — each
call has the exact same argument shape, so the insertion point is always
identical.

Then fix the three other call sites in the crate:

`src/scan.rs` (production code, not a test):

```rust
            db::upsert_episode(
                conn,
                show_id,
                parsed.season,
                parsed.episode,
                parsed.part,
                &title,
                &file_path,
                duration,
            )
            .expect("failed to upsert episode");
```

`src/api/media.rs` (test):

```rust
            db::upsert_episode(&conn, show_id, 1, 1, 1, "Pilot", fp, None).unwrap();
```

`src/api/episodes.rs` (test):

```rust
        let ep_id = db::upsert_episode(
            &conn,
            show_id,
            1,
            1,
            1,
            "Pilot",
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            duration_seconds,
        )
        .unwrap();
```

`src/api/shows.rs` (test helper `state_with_one_show_two_episodes`, both calls):

```rust
        db::upsert_episode(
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
        db::upsert_episode(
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
```

Finally, fix the one remaining `Episode` struct literal outside
`db.rs`, in `src/next_up.rs`'s test helper — add `part: 1,` (a fixed
value; Task 3 will make this configurable):

```rust
    fn episode(id: i64, season: i64, episode: i64, excluded: bool) -> Episode {
        Episode {
            id,
            show_id: 1,
            season,
            episode,
            part: 1,
            title: format!("S{season}E{episode}"),
            file_path: format!("/tv/S{season}E{episode}.m4v"),
            duration_seconds: Some(1800.0),
            excluded,
        }
    }
```

- [ ] **Step 4: Run the full test suite to confirm nothing broke**

Run: `cargo test`
Expected: every existing test still PASSes (behavior for `part`-less
callers is unchanged since they all pass `1`).

- [ ] **Step 5: Add a test proving parts coexist instead of overwriting**

Add to `src/db.rs`'s test module:

```rust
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
```

- [ ] **Step 6: Run it to verify it passes**

Run: `cargo test --lib db:: upsert_episode_allows_multiple_parts`
Expected: PASS.

- [ ] **Step 7: Add a migration test for pre-existing databases**

Add to `src/db.rs`'s test module:

```rust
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

        // progress survived the table recreation (same episode_id).
        assert_eq!(get_progress(&conn, 1).unwrap().unwrap().position_seconds, 120.0);

        // The new UNIQUE(show_id, season, episode, part) constraint is live:
        // a second part for the same season/episode can now be inserted.
        let part2 = upsert_episode(
            &conn, 1, 20, 10, 2, "Crossover", "/tv/NCIS/NCIS.S20.E10.part2.m4v", None,
        )
        .unwrap();
        assert_ne!(part2, episode.id);

        // Running migrate() again is a no-op (idempotent).
        migrate(&conn).unwrap();
        assert_eq!(list_episodes(&conn, 1).unwrap().len(), 2);
    }
```

- [ ] **Step 8: Run it to verify it passes**

Run: `cargo test --lib db:: migrate_upgrades_a_pre_part_database_in_place`
Expected: PASS.

- [ ] **Step 9: Add a scan.rs test proving all parts are scanned as distinct episodes**

Add to `src/scan.rs`'s test module:

```rust
    #[test]
    fn scans_every_part_of_a_crossover_episode_as_a_distinct_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("NCIS");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("NCIS.S20.E10.part1.m4v"), b"").unwrap();
        fs::write(show_dir.join("NCIS.S20.E10.part2.m4v"), b"").unwrap();
        fs::write(show_dir.join("NCIS.S20.E10.part3.m4v"), b"").unwrap();

        let conn = conn();
        let report = scan_tv_root(&conn, root.path(), stub_prober, stub_no_title).unwrap();

        assert_eq!(report.episodes_upserted, 3);
        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 3);
        let mut parts: Vec<i64> = episodes.iter().map(|e| e.part).collect();
        parts.sort();
        assert_eq!(parts, vec![1, 2, 3]);
    }
```

- [ ] **Step 10: Run it to verify it passes**

Run: `cargo test --lib scan:: scans_every_part_of_a_crossover_episode`
Expected: PASS.

- [ ] **Step 11: Run the full suite and commit**

Run: `cargo test`
Expected: all tests PASS.

```bash
git add src/models.rs src/db.rs src/scan.rs src/api/media.rs src/api/episodes.rs src/api/shows.rs src/next_up.rs
git commit -m "feat: store each cross-over part as its own episode row"
```

---

### Task 3: Order and auto-advance by part number

**Files:**
- Modify: `src/db.rs`
- Modify: `src/next_up.rs`

**Interfaces:**
- Consumes: `Episode.part` (Task 2).
- Produces: `NextUp { episode_id, season, episode, part: i64, position_seconds }` (new `part` field). `db::list_episodes` now orders by `(season, episode, part)`. Task 4 depends on `NextUp.part`.

- [ ] **Step 1: Update `list_episodes`'s `ORDER BY` in `src/db.rs`**

```rust
pub fn list_episodes(conn: &Connection, show_id: i64) -> rusqlite::Result<Vec<Episode>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EPISODE_COLUMNS} FROM episodes WHERE show_id = ?1 ORDER BY season, episode, part"
    ))?;
    let rows = stmt.query_map(params![show_id], row_to_episode)?;
    rows.collect()
}
```

- [ ] **Step 2: Add a test proving the new order in `src/db.rs`**

```rust
    #[test]
    fn list_episodes_orders_by_season_episode_then_part() {
        let conn = conn();
        let show_id = upsert_show(&conn, "NCIS", "/tv/NCIS").unwrap();
        // Insert out of part order to prove ORDER BY, not insertion order, wins.
        upsert_episode(&conn, show_id, 20, 10, 2, "Crossover", "/tv/NCIS/part2.m4v", None).unwrap();
        upsert_episode(&conn, show_id, 20, 10, 1, "Crossover", "/tv/NCIS/part1.m4v", None).unwrap();
        upsert_episode(&conn, show_id, 20, 10, 3, "Crossover", "/tv/NCIS/part3.m4v", None).unwrap();

        let episodes = list_episodes(&conn, show_id).unwrap();
        let parts: Vec<i64> = episodes.iter().map(|e| e.part).collect();
        assert_eq!(parts, vec![1, 2, 3]);
    }
```

- [ ] **Step 3: Run it to verify it passes**

Run: `cargo test --lib db:: list_episodes_orders_by_season_episode_then_part`
Expected: PASS.

- [ ] **Step 4: Update `NextUp` and `resolve_next_up` in `src/next_up.rs`**

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct NextUp {
    pub episode_id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub position_seconds: f64,
}

pub fn resolve_next_up(episodes: &[Episode], progress: &HashMap<i64, Progress>) -> Option<NextUp> {
    episodes
        .iter()
        .filter(|e| !e.excluded)
        .filter(|e| !progress.get(&e.id).map(|p| p.watched).unwrap_or(false))
        .min_by_key(|e| (e.season, e.episode, e.part))
        .map(|e| NextUp {
            episode_id: e.id,
            season: e.season,
            episode: e.episode,
            part: e.part,
            position_seconds: progress
                .get(&e.id)
                .map(|p| p.position_seconds)
                .unwrap_or(0.0),
        })
}
```

- [ ] **Step 5: Update the test helper to accept `part`, fix existing call sites**

```rust
    fn episode(id: i64, season: i64, episode: i64, part: i64, excluded: bool) -> Episode {
        Episode {
            id,
            show_id: 1,
            season,
            episode,
            part,
            title: format!("S{season}E{episode}"),
            file_path: format!("/tv/S{season}E{episode}.m4v"),
            duration_seconds: Some(1800.0),
            excluded,
        }
    }
```

Update every existing call site to pass `1` as the new 4th argument
(`part`), immediately before the trailing `excluded` bool:

- `returns_first_episode_when_nothing_watched`: `episode(1, 1, 1, 1, false)`, `episode(2, 1, 2, 1, false)`
- `skips_watched_episodes`: `episode(1, 1, 1, 1, false)`, `episode(2, 1, 2, 1, false)`
- `skips_excluded_episodes_even_if_unwatched`: `episode(1, 1, 1, 1, true)`, `episode(2, 1, 2, 1, false)`
- `returns_none_when_all_watched_or_excluded`: `episode(1, 1, 1, 1, true)`, `episode(2, 1, 2, 1, false)`
- `reports_saved_position_for_partially_watched_next_episode`: `episode(1, 1, 1, 1, false)`
- `orders_by_season_then_episode_not_insertion_order`: `episode(1, 2, 1, 1, false)`, `episode(2, 1, 5, 1, false)`

- [ ] **Step 6: Run the existing tests to verify they still pass**

Run: `cargo test --lib next_up::`
Expected: all pre-existing tests PASS (behavior for `part = 1` is
unchanged).

- [ ] **Step 7: Add new tests for part-based ordering and auto-advance**

```rust
    #[test]
    fn orders_parts_within_the_same_episode_by_part_number() {
        let episodes = vec![
            episode(1, 20, 10, 2, false),
            episode(2, 20, 10, 1, false),
            episode(3, 20, 10, 3, false),
        ];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2, "part 1 must be selected before part 2 or 3");
        assert_eq!(next.part, 1);
    }

    #[test]
    fn advances_to_the_next_part_once_the_earlier_part_is_watched() {
        let episodes = vec![episode(1, 20, 10, 1, false), episode(2, 20, 10, 2, false)];
        let mut progress = HashMap::new();
        progress.insert(
            1,
            Progress {
                episode_id: 1,
                position_seconds: 1800.0,
                watched: true,
            },
        );

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2);
        assert_eq!(next.part, 2);
    }
```

- [ ] **Step 8: Run the full suite and commit**

Run: `cargo test`
Expected: all tests PASS.

```bash
git add src/db.rs src/next_up.rs
git commit -m "feat: order episodes by part and auto-advance through cross-over parts"
```

---

### Task 4: Expose `part` through the API

**Files:**
- Modify: `src/api/shows.rs`

**Interfaces:**
- Consumes: `Episode.part`, `NextUp.part` (Tasks 2–3).
- Produces: `EpisodeJson.part: i64`, `NextUpJson.part: i64` in the `/api/shows` and `/api/shows/:id` JSON responses. Task 5 (frontend) depends on both.

- [ ] **Step 1: Add `part` to the JSON DTOs and their construction**

```rust
#[derive(Serialize)]
pub struct NextUpJson {
    pub episode_id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub title: String,
    pub position_seconds: f64,
}

#[derive(Serialize)]
pub struct EpisodeJson {
    pub id: i64,
    pub season: i64,
    pub episode: i64,
    pub part: i64,
    pub title: String,
    pub duration_seconds: Option<f64>,
    pub excluded: bool,
    pub watched: bool,
    pub position_seconds: f64,
}
```

In `list_shows`, add `part: n.part,` to the `NextUpJson` construction:

```rust
                NextUpJson {
                    episode_id: n.episode_id,
                    season: n.season,
                    episode: n.episode,
                    part: n.part,
                    title,
                    position_seconds: n.position_seconds,
                }
```

In `get_show`, add `part: e.part,` to the `EpisodeJson` construction:

```rust
            EpisodeJson {
                id: e.id,
                season: e.season,
                episode: e.episode,
                part: e.part,
                title: e.title,
                duration_seconds: e.duration_seconds,
                excluded: e.excluded,
                watched: p.map(|p| p.watched).unwrap_or(false),
                position_seconds: p.map(|p| p.position_seconds).unwrap_or(0.0),
            }
```

- [ ] **Step 2: Extend the existing tests to assert `part`**

In `list_shows_includes_next_up`, add:

```rust
        assert_eq!(json[0]["next_up"]["part"], 1);
```

In `get_show_returns_all_episodes`, add:

```rust
        assert_eq!(json["episodes"][0]["part"], 1);
```

- [ ] **Step 3: Run the tests to verify they pass**

Run: `cargo test --lib api::shows::`
Expected: PASS.

- [ ] **Step 4: Add a test covering a real cross-over pair**

```rust
    #[tokio::test]
    async fn get_show_reports_part_for_a_crossover_episode() {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "NCIS", "/tv/NCIS").unwrap();
        db::upsert_episode(
            &conn, show_id, 20, 10, 1, "Crossover", "/tv/NCIS/part1.m4v", None,
        )
        .unwrap();
        db::upsert_episode(
            &conn, show_id, 20, 10, 2, "Crossover", "/tv/NCIS/part2.m4v", None,
        )
        .unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
            tmdb_client: None,
        };
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri(format!("/api/shows/{show_id}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

        let episodes = json["episodes"].as_array().unwrap();
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0]["part"], 1);
        assert_eq!(episodes[1]["part"], 2);
    }
```

- [ ] **Step 5: Run it to verify it passes**

Run: `cargo test --lib api::shows:: get_show_reports_part_for_a_crossover_episode`
Expected: PASS.

- [ ] **Step 6: Run the full suite and commit**

Run: `cargo test`
Expected: all tests PASS.

```bash
git add src/api/shows.rs
git commit -m "feat: expose part number in the shows API"
```

---

### Task 5: Label cross-over parts in the frontend

**Files:**
- Modify: `static/app.js`

**Interfaces:**
- Consumes: `episode.part` / `show.next_up.part` (Task 4's JSON fields).
- Produces: no new interfaces — this is the last task, purely visual.

- [ ] **Step 1: Label episode rows in `loadShow()`**

Change:

```js
    main.textContent = `${watched}S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}${resume}`;
```

to:

```js
    const partLabel = episode.part > 1 ? ` (part ${episode.part})` : "";
    main.textContent = `${watched}S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}${partLabel}${resume}`;
```

- [ ] **Step 2: Label the next-up row and play button in `loadHome()`**

Change:

```js
    const label = show.next_up
      ? `S${pad(show.next_up.season)}E${pad(show.next_up.episode)}`
      : "all watched";
    const rowText = document.createElement("span");
    rowText.textContent = `${show.name} — ${label}`;
    rowText.addEventListener("click", () => loadShow(show.id));
    li.appendChild(rowText);

    if (show.next_up) {
      const playButton = document.createElement("button");
      playButton.textContent = `▶ S${pad(show.next_up.season)}E${pad(show.next_up.episode)}`;
      playButton.addEventListener("click", (event) => {
        event.stopPropagation();
        currentShowId = show.id;
        loadPlayer({
          id: show.next_up.episode_id,
          season: show.next_up.season,
          episode: show.next_up.episode,
          title: show.next_up.title,
          position_seconds: show.next_up.position_seconds,
        });
      });
      li.appendChild(playButton);
    }
```

to:

```js
    const nextUpPartLabel =
      show.next_up && show.next_up.part > 1 ? ` (part ${show.next_up.part})` : "";
    const label = show.next_up
      ? `S${pad(show.next_up.season)}E${pad(show.next_up.episode)}${nextUpPartLabel}`
      : "all watched";
    const rowText = document.createElement("span");
    rowText.textContent = `${show.name} — ${label}`;
    rowText.addEventListener("click", () => loadShow(show.id));
    li.appendChild(rowText);

    if (show.next_up) {
      const playButton = document.createElement("button");
      playButton.textContent = `▶ S${pad(show.next_up.season)}E${pad(show.next_up.episode)}${nextUpPartLabel}`;
      playButton.addEventListener("click", (event) => {
        event.stopPropagation();
        currentShowId = show.id;
        loadPlayer({
          id: show.next_up.episode_id,
          season: show.next_up.season,
          episode: show.next_up.episode,
          part: show.next_up.part,
          title: show.next_up.title,
          position_seconds: show.next_up.position_seconds,
        });
      });
      li.appendChild(playButton);
    }
```

- [ ] **Step 3: Label the player title in `loadPlayer()`**

Change:

```js
  playerTitle.textContent = `S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}`;
```

to:

```js
  const partLabel = episode.part > 1 ? ` (part ${episode.part})` : "";
  playerTitle.textContent = `S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}${partLabel}`;
```

- [ ] **Step 4: Manual verification**

There is no frontend test harness in this repo (vanilla JS, no build
step) — verify by hand:

1. Create a scratch TV root with a cross-over:
   ```bash
   mkdir -p /tmp/binger-tv/NCIS
   dd if=/dev/zero of="/tmp/binger-tv/NCIS/NCIS.S20.E08.m4v" bs=1024 count=1
   dd if=/dev/zero of="/tmp/binger-tv/NCIS/NCIS.S20.E10.part1.m4v" bs=1024 count=1
   dd if=/dev/zero of="/tmp/binger-tv/NCIS/NCIS.S20.E10.part2.m4v" bs=1024 count=1
   ```
2. Run the server: `BINGER_TV_ROOT=/tmp/binger-tv BINGER_DB_PATH=/tmp/binger.db cargo run`
3. Open the app, click "Rescan", open the NCIS show page.
4. Confirm: `S20E08` renders with no part label; `S20E10` appears as two
   rows, `S20E10 - Crossover` (no label, part 1) and
   `S20E10 - Crossover (part 2)`.
5. Confirm the home page's next-up label and play button also show no
   part suffix while part 1 is next, and switch to showing
   `(part 2)` once part 1 is marked watched.
6. Clean up: `rm -rf /tmp/binger-tv /tmp/binger.db`.

- [ ] **Step 5: Commit**

```bash
git add static/app.js
git commit -m "feat: label cross-over episode parts in the UI"
```
