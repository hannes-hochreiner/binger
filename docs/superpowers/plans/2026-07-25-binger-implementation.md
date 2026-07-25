# Binger Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build binger, a single self-contained Rust service that replaces Jellyfin for watching the existing TV show library — browsing shows/episodes, playing them in-browser, excluding episodes from the normal watch flow, and remembering exact playback position — and deploy it on `charon` alongside Jellyfin.

**Architecture:** One `axum` HTTP service serves a JSON API, the static frontend (vanilla JS, no build step), and the video files themselves (via `tower-http`'s `ServeFile`, which handles `Range` requests for seeking). State (shows, episodes, shared watch progress) lives in a single SQLite file. `nginx` on `charon` reverse-proxies `binger.home.hochreiner.net` to the service, the same way it already proxies `cinito.home.hochreiner.net` to Jellyfin.

**Tech Stack:** Rust, `axum` 0.7, `tower-http` 0.5 (`fs` feature), `rusqlite` 0.31 (`bundled` feature), `regex`, `serde`/`serde_json`, `ffprobe` (shelled out to, for episode duration), vanilla JS frontend, Nix flake + hand-rolled `builder.nu` derivation (matching `backup-btrfs`) for packaging, NixOS module for deployment.

## Global Constraints

- No authentication anywhere — reachable only on the home network, matching the trust model of the existing `fish://` access.
- No per-user state — one shared `progress` row per episode; there is no `users` table.
- Excluded episodes are never removed from listings — they stay visible, greyed out in the UI, with the same toggle used to exclude them.
- The SQLite file must live at a path fixed outside the Nix store (`/var/lib/binger/binger.db`, via systemd's `StateDirectory`) so upgrades/rebuilds never reset it.
- TV shows are laid out as `<tv_root>/<Show Name>/S01E02 - Title.m4v` — one folder per show, flat episode files, no season subfolders.
- v1 covers TV shows only — no movies.
- TV root on `charon`: `/raid/media/tv_series`. Subdomain: `binger.home.hochreiner.net`.

---

## File Structure

```
binger/
  Cargo.toml
  flake.nix
  builder.nu
  hashes.json
  mod.nu
  .gitignore
  README.md
  src/
    main.rs        -- config load, DB open+migrate, router assembly, serve
    config.rs       -- env-based Config struct
    models.rs       -- Show, Episode, Progress structs
    filename.rs     -- parse_episode_filename (pure)
    ffprobe.rs       -- duration probing (parse function is pure; probe_duration shells out)
    db.rs           -- all SQLite access (schema + queries)
    next_up.rs       -- resolve_next_up (pure)
    scan.rs         -- filesystem scan, wired to db + filename + an injected prober
    api/
      mod.rs        -- AppState, module declarations
      shows.rs      -- GET /api/shows, GET /api/shows/:id
      scan.rs       -- POST /api/scan
      episodes.rs   -- POST /api/episodes/:id/exclude, POST /api/episodes/:id/progress
      media.rs      -- GET /media/episodes/:id
  static/
    index.html
    style.css
    app.js
```

Each `src/` module has one clear job: `filename.rs`/`ffprobe.rs`/`next_up.rs` are pure logic with no I/O (fast, hermetic unit tests); `db.rs` is the only place that talks to SQLite; `scan.rs` composes `db.rs` + `filename.rs` against the real filesystem, with the duration prober passed in as a function argument so tests don't need `ffprobe` installed; `api/*.rs` are thin HTTP adapters over the same functions, one file per resource.

---

### Task 1: Repo scaffold, dev shell, minimal server

**Files:**
- Create: `Cargo.toml`
- Create: `src/main.rs`
- Create: `flake.nix`
- Create: `mod.nu`
- Create: `.gitignore`
- Create: `README.md`

**Interfaces:**
- Produces: a `binger` binary that binds to `0.0.0.0:$BINGER_PORT` (default `8097`) and serves `GET /healthz` → `200 "ok"`. Later tasks extend this same binary/router.

- [ ] **Step 1: Write `Cargo.toml`**

```toml
[package]
name = "binger"
version = "0.1.0"
authors = ["Hannes Hochreiner <hannes@hochreiner.net>"]
edition = "2021"
publish = false

[dependencies]
axum = "0.7"
tokio = { version = "1", features = ["rt-multi-thread", "macros", "net"] }
tower-http = { version = "0.5", features = ["fs"] }
tower = { version = "0.4", features = ["util"] }
rusqlite = { version = "0.31", features = ["bundled"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
regex = "1"

[dev-dependencies]
http-body-util = "0.1"
tempfile = "3"
```

- [ ] **Step 2: Write `src/main.rs`**

```rust
use axum::{routing::get, Router};

#[tokio::main]
async fn main() {
    let port: u16 = std::env::var("BINGER_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8097);

    let app = Router::new().route("/healthz", get(|| async { "ok" }));

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .expect("failed to bind port");
    println!("binger listening on port {port}");
    axum::serve(listener, app).await.expect("server error");
}
```

- [ ] **Step 3: Build and verify**

Run: `cargo build`
Expected: `Compiling binger v0.1.0 ... Finished` with no errors.

- [ ] **Step 4: Manually smoke-test the health check**

Run:
```bash
cargo run &
sleep 1
curl -s localhost:8097/healthz
kill %1
```
Expected output: `ok`

- [ ] **Step 5: Write `flake.nix`**

Hand-rolled `builtins.derivation` dev shell (not `pkgs.mkShell`) per this project's Nix convention — see `administration/units/data/topics/nixos_minimum_dev_shells.xml`. Packaging outputs (`packages`, `nixosModules`) are added in Tasks 15–16; this step only adds the dev shell.

```nix
{
  description = "binger - simple TV show watch tracker";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };

      devDeps = with pkgs; [
        rustc
        cargo
        clippy
        rustfmt
        gcc
        ffmpeg
        nushell
      ];
    in {
      devShells.${system}.default = builtins.derivation {
        name = "binger-dev";
        inherit system;
        builder = "${pkgs.bash}/bin/bash";
        __structuredAttrs = true;

        shellHook = ''
          export PATH="${pkgs.lib.makeBinPath devDeps}:$PATH"
          exec nu
        '';
      };
    };
}
```

- [ ] **Step 6: Write `mod.nu`**

```nu
export def build [] {
  test
  cargo build
}

export def test [] {
  cargo test
}

export def nix-build [] {
  ^nix build
}
```

- [ ] **Step 7: Write `.gitignore`**

```
/target
/result
*.db
```

- [ ] **Step 8: Write `README.md`**

```markdown
# binger

A small, self-contained TV show watcher for the home network: browse shows,
play episodes in the browser, exclude episodes from the normal watch flow,
and remember exact playback position. Built to replace Jellyfin for this one
use case after repeated episode-skipping/early-termination issues.

See `docs/superpowers/specs/2026-07-24-binger-design.md` for the design and
`docs/superpowers/plans/2026-07-25-binger-implementation.md` for the
implementation plan.
```

- [ ] **Step 9: Commit**

```bash
git add Cargo.toml src/main.rs flake.nix mod.nu .gitignore README.md
git commit -m "feat: scaffold binger with minimal health-check server"
```

---

### Task 2: Episode filename parsing

**Files:**
- Create: `src/filename.rs`
- Modify: `src/main.rs` (add `mod filename;`)

**Interfaces:**
- Produces: `pub struct ParsedEpisode { season: i64, episode: i64, title: String }` and `pub fn parse_episode_filename(filename: &str) -> Option<ParsedEpisode>`. Consumed by `scan.rs` (Task 8).

- [ ] **Step 1: Write the failing tests**

Create `src/filename.rs`:

```rust
use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEpisode {
    pub season: i64,
    pub episode: i64,
    pub title: String,
}

fn pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^[Ss](\d{2})[Ee](\d{2})\s*-\s*(.+)\.m4v$").unwrap())
}

pub fn parse_episode_filename(filename: &str) -> Option<ParsedEpisode> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_filename() {
        let parsed = parse_episode_filename("S01E02 - Pilot.m4v").unwrap();
        assert_eq!(
            parsed,
            ParsedEpisode {
                season: 1,
                episode: 2,
                title: "Pilot".to_string()
            }
        );
    }

    #[test]
    fn parses_lowercase_prefix() {
        let parsed = parse_episode_filename("s01e02 - Pilot.m4v").unwrap();
        assert_eq!(parsed.season, 1);
        assert_eq!(parsed.episode, 2);
    }

    #[test]
    fn title_can_contain_dashes() {
        let parsed = parse_episode_filename("S02E10 - Face - Off.m4v").unwrap();
        assert_eq!(parsed.title, "Face - Off");
    }

    #[test]
    fn rejects_single_digit_season_or_episode() {
        assert!(parse_episode_filename("S1E2 - Pilot.m4v").is_none());
    }

    #[test]
    fn rejects_non_m4v_extension() {
        assert!(parse_episode_filename("S01E02 - Pilot.mp4").is_none());
    }

    #[test]
    fn rejects_files_without_season_episode_marker() {
        assert!(parse_episode_filename("readme.m4v").is_none());
    }
}
```

Add to `src/main.rs` (top of file): `mod filename;`

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test filename:: -- --nocapture`
Expected: compile error or panic from the `todo!()` — confirms the tests exercise real code, not a stub that already passes.

- [ ] **Step 3: Implement `parse_episode_filename`**

Replace the `todo!()` body:

```rust
pub fn parse_episode_filename(filename: &str) -> Option<ParsedEpisode> {
    let caps = pattern().captures(filename)?;
    Some(ParsedEpisode {
        season: caps[1].parse().ok()?,
        episode: caps[2].parse().ok()?,
        title: caps[3].to_string(),
    })
}
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test filename::`
Expected: `test result: ok. 6 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/filename.rs src/main.rs
git commit -m "feat: parse season/episode/title from episode filenames"
```

---

### Task 3: ffprobe duration parsing

**Files:**
- Create: `src/ffprobe.rs`
- Modify: `src/main.rs` (add `mod ffprobe;`)

**Interfaces:**
- Produces: `pub fn parse_ffprobe_duration(output: &str) -> Option<f64>` (pure, unit-tested) and `pub fn probe_duration(path: &std::path::Path) -> Option<f64>` (shells out to `ffprobe`; returns `None` on any failure, including `ffprobe` not being installed). Consumed by `api/scan.rs` (Task 10) as the real prober passed into `scan::scan_tv_root`.

- [ ] **Step 1: Write the failing tests**

Create `src/ffprobe.rs`:

```rust
use std::path::Path;
use std::process::Command;

pub fn parse_ffprobe_duration(output: &str) -> Option<f64> {
    todo!()
}

pub fn probe_duration(path: &Path) -> Option<f64> {
    let output = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_ffprobe_duration(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_duration() {
        assert_eq!(parse_ffprobe_duration("2700.123456\n"), Some(2700.123456));
    }

    #[test]
    fn parses_duration_without_trailing_newline() {
        assert_eq!(parse_ffprobe_duration("42.0"), Some(42.0));
    }

    #[test]
    fn returns_none_for_non_numeric_output() {
        assert_eq!(parse_ffprobe_duration("N/A\n"), None);
    }

    #[test]
    fn returns_none_for_empty_output() {
        assert_eq!(parse_ffprobe_duration(""), None);
    }

    #[test]
    fn probe_duration_returns_none_for_nonexistent_file() {
        assert_eq!(probe_duration(Path::new("/nonexistent/path/does/not/exist.m4v")), None);
    }
}
```

Add to `src/main.rs`: `mod ffprobe;`

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test ffprobe:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 3: Implement `parse_ffprobe_duration`**

```rust
pub fn parse_ffprobe_duration(output: &str) -> Option<f64> {
    output.trim().parse::<f64>().ok()
}
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test ffprobe::`
Expected: `test result: ok. 5 passed; 0 failed`

Note: `probe_duration_returns_none_for_nonexistent_file` passes regardless of whether `ffprobe` is installed on the machine running the tests — `Command::output()` returns `Err` if the binary is missing, which `.ok()?` turns into `None` either way.

- [ ] **Step 5: Commit**

```bash
git add src/ffprobe.rs src/main.rs
git commit -m "feat: parse ffprobe duration output"
```

---

### Task 4: Data models, DB schema, shows queries

**Files:**
- Create: `src/models.rs`
- Create: `src/db.rs`
- Modify: `src/main.rs` (add `mod models;` and `mod db;`)

**Interfaces:**
- Produces: `Show`, `Episode`, `Progress` structs (`models.rs`); `db::migrate(conn)`, `db::upsert_show(conn, name, dir_path) -> i64`, `db::list_shows(conn) -> Vec<Show>`, `db::get_show(conn, id) -> Option<Show>`. Consumed by `scan.rs` (Task 8) and `api/shows.rs` (Task 9).
- Consumes: nothing from earlier tasks.

- [ ] **Step 1: Write `src/models.rs`**

```rust
#[derive(Debug, Clone, PartialEq)]
pub struct Show {
    pub id: i64,
    pub name: String,
    pub dir_path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    pub id: i64,
    pub show_id: i64,
    pub season: i64,
    pub episode: i64,
    pub title: String,
    pub file_path: String,
    pub duration_seconds: Option<f64>,
    pub excluded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub episode_id: i64,
    pub position_seconds: f64,
    pub watched: bool,
}
```

- [ ] **Step 2: Write the failing tests for `db.rs`**

Create `src/db.rs`:

```rust
use crate::models::Show;
use rusqlite::{params, Connection, OptionalExtension};

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS shows (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            dir_path TEXT NOT NULL UNIQUE
        );",
    )
}

pub fn upsert_show(conn: &Connection, name: &str, dir_path: &str) -> rusqlite::Result<i64> {
    todo!()
}

pub fn list_shows(conn: &Connection) -> rusqlite::Result<Vec<Show>> {
    todo!()
}

pub fn get_show(conn: &Connection, id: i64) -> rusqlite::Result<Option<Show>> {
    todo!()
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
}
```

Add to `src/main.rs`: `mod models;` and `mod db;`

- [ ] **Step 3: Run tests, verify they fail**

Run: `cargo test db:: -- --nocapture`
Expected: compile error from the `todo!()` bodies.

- [ ] **Step 4: Implement the three functions**

```rust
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

pub fn list_shows(conn: &Connection) -> rusqlite::Result<Vec<Show>> {
    let mut stmt = conn.prepare("SELECT id, name, dir_path FROM shows ORDER BY name")?;
    let rows = stmt.query_map([], |row| {
        Ok(Show {
            id: row.get(0)?,
            name: row.get(1)?,
            dir_path: row.get(2)?,
        })
    })?;
    rows.collect()
}

pub fn get_show(conn: &Connection, id: i64) -> rusqlite::Result<Option<Show>> {
    conn.query_row(
        "SELECT id, name, dir_path FROM shows WHERE id = ?1",
        params![id],
        |row| {
            Ok(Show {
                id: row.get(0)?,
                name: row.get(1)?,
                dir_path: row.get(2)?,
            })
        },
    )
    .optional()
}
```

- [ ] **Step 5: Run tests, verify they pass**

Run: `cargo test db::`
Expected: `test result: ok. 4 passed; 0 failed`

- [ ] **Step 6: Commit**

```bash
git add src/models.rs src/db.rs src/main.rs
git commit -m "feat: add show schema and queries"
```

---

### Task 5: Episode queries and exclude toggle

**Files:**
- Modify: `src/db.rs` (extend schema, add episode queries)

**Interfaces:**
- Consumes: `Episode` from `models.rs` (Task 4), `ParsedEpisode` from `filename.rs` (Task 2).
- Produces: `db::upsert_episode(conn, show_id, &ParsedEpisode, file_path, duration_seconds) -> i64`, `db::list_episodes(conn, show_id) -> Vec<Episode>`, `db::get_episode(conn, id) -> Option<Episode>`, `db::delete_episodes_not_in(conn, show_id, keep_file_paths) -> usize`, `db::set_excluded(conn, episode_id, excluded)`. Consumed by `scan.rs` (Task 8), `api/episodes.rs` (Task 11), `api/media.rs` (Task 12).

- [ ] **Step 1: Write the failing tests**

Add to `src/db.rs`, replacing the `migrate` function:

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
            title TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            duration_seconds REAL,
            excluded INTEGER NOT NULL DEFAULT 0,
            UNIQUE(show_id, season, episode)
        );",
    )
}
```

Add imports and new functions with `todo!()` bodies, plus tests, near the top and bottom of `src/db.rs` respectively:

```rust
use crate::filename::ParsedEpisode;
use crate::models::Episode;
```

```rust
pub fn upsert_episode(
    conn: &Connection,
    show_id: i64,
    parsed: &ParsedEpisode,
    file_path: &str,
    duration_seconds: Option<f64>,
) -> rusqlite::Result<i64> {
    todo!()
}

pub fn list_episodes(conn: &Connection, show_id: i64) -> rusqlite::Result<Vec<Episode>> {
    todo!()
}

pub fn get_episode(conn: &Connection, id: i64) -> rusqlite::Result<Option<Episode>> {
    todo!()
}

pub fn delete_episodes_not_in(
    conn: &Connection,
    show_id: i64,
    keep_file_paths: &[String],
) -> rusqlite::Result<usize> {
    todo!()
}

pub fn set_excluded(conn: &Connection, episode_id: i64, excluded: bool) -> rusqlite::Result<()> {
    todo!()
}
```

Add to the `tests` module:

```rust
    #[test]
    fn upsert_episode_is_idempotent_and_updates_fields() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let parsed = ParsedEpisode {
            season: 1,
            episode: 1,
            title: "Pilot".to_string(),
        };
        let ep_id1 =
            upsert_episode(&conn, show_id, &parsed, "/tv/Breaking Bad/S01E01 - Pilot.m4v", None)
                .unwrap();
        let ep_id2 = upsert_episode(
            &conn,
            show_id,
            &parsed,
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
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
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
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();
        upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 2, title: "Cat's in the Bag".to_string() },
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
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();

        set_excluded(&conn, ep, true).unwrap();
        assert!(list_episodes(&conn, show_id).unwrap()[0].excluded);

        set_excluded(&conn, ep, false).unwrap();
        assert!(!list_episodes(&conn, show_id).unwrap()[0].excluded);
    }
```

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test db:: -- --nocapture`
Expected: compile error from the new `todo!()` bodies.

- [ ] **Step 3: Implement the five functions**

```rust
pub fn upsert_episode(
    conn: &Connection,
    show_id: i64,
    parsed: &ParsedEpisode,
    file_path: &str,
    duration_seconds: Option<f64>,
) -> rusqlite::Result<i64> {
    conn.execute(
        "INSERT INTO episodes (show_id, season, episode, title, file_path, duration_seconds)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(show_id, season, episode) DO UPDATE SET
            title = excluded.title,
            file_path = excluded.file_path,
            duration_seconds = excluded.duration_seconds",
        params![
            show_id,
            parsed.season,
            parsed.episode,
            parsed.title,
            file_path,
            duration_seconds
        ],
    )?;
    conn.query_row(
        "SELECT id FROM episodes WHERE show_id = ?1 AND season = ?2 AND episode = ?3",
        params![show_id, parsed.season, parsed.episode],
        |row| row.get(0),
    )
}

fn row_to_episode(row: &rusqlite::Row) -> rusqlite::Result<Episode> {
    Ok(Episode {
        id: row.get(0)?,
        show_id: row.get(1)?,
        season: row.get(2)?,
        episode: row.get(3)?,
        title: row.get(4)?,
        file_path: row.get(5)?,
        duration_seconds: row.get(6)?,
        excluded: row.get::<_, i64>(7)? != 0,
    })
}

const EPISODE_COLUMNS: &str =
    "id, show_id, season, episode, title, file_path, duration_seconds, excluded";

pub fn list_episodes(conn: &Connection, show_id: i64) -> rusqlite::Result<Vec<Episode>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {EPISODE_COLUMNS} FROM episodes WHERE show_id = ?1 ORDER BY season, episode"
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
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test db::`
Expected: `test result: ok. 8 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/db.rs
git commit -m "feat: add episode schema, queries, and exclude toggle"
```

---

### Task 6: Progress queries

**Files:**
- Modify: `src/db.rs` (extend schema, add progress queries)

**Interfaces:**
- Consumes: `Progress` from `models.rs` (Task 4).
- Produces: `db::get_progress(conn, episode_id) -> Option<Progress>`, `db::upsert_progress(conn, episode_id, position_seconds, watched)`. Consumed by `api/episodes.rs` (Task 11), `api/shows.rs` (Task 9). Also updates `delete_episodes_not_in` to clean up orphaned progress rows.

- [ ] **Step 1: Write the failing tests**

Add the `progress` table to `migrate` in `src/db.rs`:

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
            title TEXT NOT NULL,
            file_path TEXT NOT NULL UNIQUE,
            duration_seconds REAL,
            excluded INTEGER NOT NULL DEFAULT 0,
            UNIQUE(show_id, season, episode)
        );
        CREATE TABLE IF NOT EXISTS progress (
            episode_id INTEGER PRIMARY KEY REFERENCES episodes(id),
            position_seconds REAL NOT NULL DEFAULT 0,
            watched INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );",
    )
}
```

Add `use crate::models::Progress;` to the imports, and these `todo!()` functions plus tests:

```rust
pub fn get_progress(conn: &Connection, episode_id: i64) -> rusqlite::Result<Option<Progress>> {
    todo!()
}

pub fn upsert_progress(
    conn: &Connection,
    episode_id: i64,
    position_seconds: f64,
    watched: bool,
) -> rusqlite::Result<()> {
    todo!()
}
```

Update `delete_episodes_not_in` to also delete the episode's progress row before deleting the episode (foreign key `progress.episode_id REFERENCES episodes(id)` has no `ON DELETE CASCADE`, so this must be explicit):

```rust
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
```

Add to the `tests` module:

```rust
    #[test]
    fn get_progress_returns_none_when_unset() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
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
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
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
    fn delete_episodes_not_in_removes_progress_too() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep1 = upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            None,
        )
        .unwrap();
        upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 2, title: "Cat's in the Bag".to_string() },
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
```

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test db:: -- --nocapture`
Expected: compile error from the `todo!()` bodies.

- [ ] **Step 3: Implement the two functions**

```rust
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
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test db::`
Expected: `test result: ok. 11 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/db.rs
git commit -m "feat: add progress schema and queries"
```

---

### Task 7: Next-up resolution logic

**Files:**
- Create: `src/next_up.rs`
- Modify: `src/main.rs` (add `mod next_up;`)

**Interfaces:**
- Consumes: `Episode`, `Progress` from `models.rs` (Task 4).
- Produces: `pub struct NextUp { episode_id: i64, season: i64, episode: i64, position_seconds: f64 }` and `pub fn resolve_next_up(episodes: &[Episode], progress: &HashMap<i64, Progress>) -> Option<NextUp>`. Consumed by `api/shows.rs` (Task 9).

- [ ] **Step 1: Write the failing tests**

Create `src/next_up.rs`:

```rust
use crate::models::{Episode, Progress};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct NextUp {
    pub episode_id: i64,
    pub season: i64,
    pub episode: i64,
    pub position_seconds: f64,
}

pub fn resolve_next_up(
    episodes: &[Episode],
    progress: &HashMap<i64, Progress>,
) -> Option<NextUp> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn episode(id: i64, season: i64, episode: i64, excluded: bool) -> Episode {
        Episode {
            id,
            show_id: 1,
            season,
            episode,
            title: format!("S{season}E{episode}"),
            file_path: format!("/tv/S{season}E{episode}.m4v"),
            duration_seconds: Some(1800.0),
            excluded,
        }
    }

    #[test]
    fn returns_first_episode_when_nothing_watched() {
        let episodes = vec![episode(1, 1, 1, false), episode(2, 1, 2, false)];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 1);
        assert_eq!(next.position_seconds, 0.0);
    }

    #[test]
    fn skips_watched_episodes() {
        let episodes = vec![episode(1, 1, 1, false), episode(2, 1, 2, false)];
        let mut progress = HashMap::new();
        progress.insert(1, Progress { episode_id: 1, position_seconds: 1800.0, watched: true });

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2);
    }

    #[test]
    fn skips_excluded_episodes_even_if_unwatched() {
        let episodes = vec![episode(1, 1, 1, true), episode(2, 1, 2, false)];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2);
    }

    #[test]
    fn returns_none_when_all_watched_or_excluded() {
        let episodes = vec![episode(1, 1, 1, true), episode(2, 1, 2, false)];
        let mut progress = HashMap::new();
        progress.insert(2, Progress { episode_id: 2, position_seconds: 1800.0, watched: true });

        assert!(resolve_next_up(&episodes, &progress).is_none());
    }

    #[test]
    fn reports_saved_position_for_partially_watched_next_episode() {
        let episodes = vec![episode(1, 1, 1, false)];
        let mut progress = HashMap::new();
        progress.insert(1, Progress { episode_id: 1, position_seconds: 754.0, watched: false });

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.position_seconds, 754.0);
    }

    #[test]
    fn orders_by_season_then_episode_not_insertion_order() {
        let episodes = vec![episode(1, 2, 1, false), episode(2, 1, 5, false)];
        let progress = HashMap::new();

        let next = resolve_next_up(&episodes, &progress).unwrap();
        assert_eq!(next.episode_id, 2, "season 1 episode 5 should come before season 2 episode 1");
    }
}
```

Add to `src/main.rs`: `mod next_up;`

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test next_up:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 3: Implement `resolve_next_up`**

```rust
pub fn resolve_next_up(
    episodes: &[Episode],
    progress: &HashMap<i64, Progress>,
) -> Option<NextUp> {
    episodes
        .iter()
        .filter(|e| !e.excluded)
        .filter(|e| !progress.get(&e.id).map(|p| p.watched).unwrap_or(false))
        .min_by_key(|e| (e.season, e.episode))
        .map(|e| NextUp {
            episode_id: e.id,
            season: e.season,
            episode: e.episode,
            position_seconds: progress.get(&e.id).map(|p| p.position_seconds).unwrap_or(0.0),
        })
}
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test next_up::`
Expected: `test result: ok. 6 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/next_up.rs src/main.rs
git commit -m "feat: resolve next-up episode from watch progress"
```

---

### Task 8: Media scan

**Files:**
- Create: `src/scan.rs`
- Modify: `src/main.rs` (add `mod scan;`)

**Interfaces:**
- Consumes: `db::upsert_show`, `db::upsert_episode`, `db::delete_episodes_not_in` (Tasks 4–5), `filename::parse_episode_filename` (Task 2).
- Produces: `pub struct ScanReport { shows_scanned: usize, episodes_upserted: usize, episodes_removed: usize }` and `pub fn scan_tv_root(conn: &Connection, tv_root: &Path, probe_duration: impl Fn(&Path) -> Option<f64>) -> std::io::Result<ScanReport>`. Consumed by `api/scan.rs` (Task 10), which passes `ffprobe::probe_duration` as the real prober.

- [ ] **Step 1: Write the failing tests**

Create `src/scan.rs`:

```rust
use crate::db;
use crate::filename::parse_episode_filename;
use rusqlite::Connection;
use std::path::Path;

#[derive(Debug, Default, PartialEq)]
pub struct ScanReport {
    pub shows_scanned: usize,
    pub episodes_upserted: usize,
    pub episodes_removed: usize,
}

pub fn scan_tv_root(
    conn: &Connection,
    tv_root: &Path,
    probe_duration: impl Fn(&Path) -> Option<f64>,
) -> std::io::Result<ScanReport> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{list_episodes, list_shows};
    use std::fs;
    use tempfile::tempdir;

    fn conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        conn
    }

    fn stub_prober(_: &Path) -> Option<f64> {
        Some(42.0)
    }

    #[test]
    fn scan_discovers_shows_and_episodes() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();
        fs::write(show_dir.join("S01E02 - Cat's in the Bag.m4v"), b"").unwrap();
        fs::write(show_dir.join("notes.txt"), b"").unwrap();

        let conn = conn();
        let report = scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        assert_eq!(report.shows_scanned, 1);
        assert_eq!(report.episodes_upserted, 2);
        assert_eq!(report.episodes_removed, 0);

        let shows = list_shows(&conn).unwrap();
        assert_eq!(shows.len(), 1);
        assert_eq!(shows[0].name, "Breaking Bad");

        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0].duration_seconds, Some(42.0));
    }

    #[test]
    fn rescanning_is_idempotent() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        let shows = list_shows(&conn).unwrap();
        assert_eq!(shows.len(), 1);
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 1);
    }

    #[test]
    fn removes_episodes_whose_files_disappeared() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        let ep2_path = show_dir.join("S01E02 - Cat's in the Bag.m4v");
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();
        fs::write(&ep2_path, b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        fs::remove_file(&ep2_path).unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        assert_eq!(report.episodes_removed, 1);
        let shows = list_shows(&conn).unwrap();
        let episodes = list_episodes(&conn, shows[0].id).unwrap();
        assert_eq!(episodes.len(), 1);
        assert_eq!(episodes[0].episode, 1);
    }

    #[test]
    fn picks_up_newly_added_episode_files() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();

        let conn = conn();
        scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        fs::write(show_dir.join("S01E02 - Cat's in the Bag.m4v"), b"").unwrap();
        let report = scan_tv_root(&conn, root.path(), stub_prober).unwrap();

        assert_eq!(report.episodes_upserted, 2);
        let shows = list_shows(&conn).unwrap();
        assert_eq!(list_episodes(&conn, shows[0].id).unwrap().len(), 2);
    }
}
```

Add to `src/main.rs`: `mod scan;`

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test scan:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 3: Implement `scan_tv_root`**

```rust
pub fn scan_tv_root(
    conn: &Connection,
    tv_root: &Path,
    probe_duration: impl Fn(&Path) -> Option<f64>,
) -> std::io::Result<ScanReport> {
    let mut report = ScanReport::default();

    let mut show_dirs: Vec<_> = std::fs::read_dir(tv_root)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .collect();
    show_dirs.sort_by_key(|e| e.file_name());

    for show_dir in show_dirs {
        let show_path = show_dir.path();
        let show_name = show_dir.file_name().to_string_lossy().to_string();
        let show_id = db::upsert_show(conn, &show_name, &show_path.to_string_lossy())
            .expect("failed to upsert show");
        report.shows_scanned += 1;

        let mut kept_file_paths = Vec::new();
        let mut episode_files: Vec<_> = std::fs::read_dir(&show_path)?
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_file())
            .collect();
        episode_files.sort_by_key(|e| e.file_name());

        for episode_file in episode_files {
            let file_name = episode_file.file_name().to_string_lossy().to_string();
            let Some(parsed) = parse_episode_filename(&file_name) else {
                continue;
            };
            let file_path = episode_file.path().to_string_lossy().to_string();
            let duration = probe_duration(&episode_file.path());
            db::upsert_episode(conn, show_id, &parsed, &file_path, duration)
                .expect("failed to upsert episode");
            kept_file_paths.push(file_path);
            report.episodes_upserted += 1;
        }

        report.episodes_removed +=
            db::delete_episodes_not_in(conn, show_id, &kept_file_paths)
                .expect("failed to delete stale episodes");
    }

    Ok(report)
}
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test scan::`
Expected: `test result: ok. 4 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/scan.rs src/main.rs
git commit -m "feat: scan TV root into shows/episodes, idempotently"
```

---

### Task 9: HTTP API state and shows endpoints

**Files:**
- Create: `src/api/mod.rs`
- Create: `src/api/shows.rs`
- Modify: `src/main.rs` (add `mod api;`)

**Interfaces:**
- Consumes: `db::list_shows`, `db::get_show`, `db::list_episodes`, `db::get_progress` (Tasks 4–6), `next_up::resolve_next_up` (Task 7).
- Produces: `pub struct AppState { db: Arc<Mutex<Connection>>, tv_root: PathBuf }` (used by every `api/*.rs` handler and by `main.rs`, Task 13); `shows::list_shows`, `shows::get_show` axum handlers.

- [ ] **Step 1: Write `src/api/mod.rs`**

```rust
pub mod episodes;
pub mod media;
pub mod scan;
pub mod shows;

use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub tv_root: PathBuf,
}
```

This won't compile yet since `episodes.rs`, `media.rs`, `scan.rs` don't exist — that's expected; they're created in Tasks 10–12. For this task, temporarily comment out those two `pub mod` lines other than `shows`:

```rust
// pub mod episodes;
// pub mod media;
// pub mod scan;
pub mod shows;
```

- [ ] **Step 2: Write the failing tests for `src/api/shows.rs`**

```rust
use crate::api::AppState;
use crate::db;
use crate::models::{Episode, Progress};
use crate::next_up::resolve_next_up;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub struct NextUpJson {
    pub episode_id: i64,
    pub season: i64,
    pub episode: i64,
    pub position_seconds: f64,
}

#[derive(Serialize)]
pub struct ShowSummary {
    pub id: i64,
    pub name: String,
    pub next_up: Option<NextUpJson>,
}

#[derive(Serialize)]
pub struct EpisodeJson {
    pub id: i64,
    pub season: i64,
    pub episode: i64,
    pub title: String,
    pub duration_seconds: Option<f64>,
    pub excluded: bool,
    pub watched: bool,
    pub position_seconds: f64,
}

#[derive(Serialize)]
pub struct ShowDetail {
    pub id: i64,
    pub name: String,
    pub episodes: Vec<EpisodeJson>,
}

fn progress_map(conn: &rusqlite::Connection, episodes: &[Episode]) -> HashMap<i64, Progress> {
    episodes
        .iter()
        .filter_map(|e| db::get_progress(conn, e.id).ok().flatten().map(|p| (e.id, p)))
        .collect()
}

pub async fn list_shows(State(state): State<AppState>) -> Json<Vec<ShowSummary>> {
    todo!()
}

pub async fn get_show(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<ShowDetail>, StatusCode> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filename::ParsedEpisode;
    use axum::routing::get;
    use axum::Router;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    fn state_with_one_show_two_episodes() -> AppState {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        db::upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            Some(2700.0),
        )
        .unwrap();
        db::upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 2, title: "Cat's in the Bag".to_string() },
            "/tv/Breaking Bad/S01E02 - Cat's in the Bag.m4v",
            Some(2600.0),
        )
        .unwrap();
        AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: "/tv".into(),
        }
    }

    fn router(state: AppState) -> Router {
        Router::new()
            .route("/api/shows", get(list_shows))
            .route("/api/shows/:id", get(get_show))
            .with_state(state)
    }

    #[tokio::test]
    async fn list_shows_includes_next_up() {
        let app = router(state_with_one_show_two_episodes());
        let request = axum::http::Request::builder()
            .uri("/api/shows")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json[0]["name"], "Breaking Bad");
        assert_eq!(json[0]["next_up"]["episode"], 1);
    }

    #[tokio::test]
    async fn get_show_returns_all_episodes() {
        let state = state_with_one_show_two_episodes();
        let show_id = db::list_shows(&state.db.lock().unwrap()).unwrap()[0].id;
        let app = router(state);

        let request = axum::http::Request::builder()
            .uri(format!("/api/shows/{show_id}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["episodes"].as_array().unwrap().len(), 2);
        assert_eq!(json["episodes"][0]["title"], "Pilot");
        assert_eq!(json["episodes"][0]["watched"], false);
    }

    #[tokio::test]
    async fn get_show_returns_404_for_unknown_id() {
        let app = router(state_with_one_show_two_episodes());
        let request = axum::http::Request::builder()
            .uri("/api/shows/999")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
```

Add to `src/main.rs`: `mod api;`

- [ ] **Step 3: Run tests, verify they fail**

Run: `cargo test api::shows:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 4: Implement the two handlers**

```rust
pub async fn list_shows(State(state): State<AppState>) -> Json<Vec<ShowSummary>> {
    let conn = state.db.lock().unwrap();
    let shows = db::list_shows(&conn).unwrap();
    let summaries = shows
        .into_iter()
        .map(|show| {
            let episodes = db::list_episodes(&conn, show.id).unwrap();
            let progress = progress_map(&conn, &episodes);
            let next_up = resolve_next_up(&episodes, &progress).map(|n| NextUpJson {
                episode_id: n.episode_id,
                season: n.season,
                episode: n.episode,
                position_seconds: n.position_seconds,
            });
            ShowSummary { id: show.id, name: show.name, next_up }
        })
        .collect();
    Json(summaries)
}

pub async fn get_show(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<ShowDetail>, StatusCode> {
    let conn = state.db.lock().unwrap();
    let show = db::get_show(&conn, id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let episodes = db::list_episodes(&conn, id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let progress = progress_map(&conn, &episodes);
    let episode_json = episodes
        .into_iter()
        .map(|e| {
            let p = progress.get(&e.id);
            EpisodeJson {
                id: e.id,
                season: e.season,
                episode: e.episode,
                title: e.title,
                duration_seconds: e.duration_seconds,
                excluded: e.excluded,
                watched: p.map(|p| p.watched).unwrap_or(false),
                position_seconds: p.map(|p| p.position_seconds).unwrap_or(0.0),
            }
        })
        .collect();
    Ok(Json(ShowDetail { id: show.id, name: show.name, episodes: episode_json }))
}
```

- [ ] **Step 5: Run tests, verify they pass**

Run: `cargo test api::shows::`
Expected: `test result: ok. 3 passed; 0 failed`

- [ ] **Step 6: Commit**

```bash
git add src/api/mod.rs src/api/shows.rs src/main.rs
git commit -m "feat: add shows API with next-up resolution"
```

---

### Task 10: HTTP API scan endpoint

**Files:**
- Create: `src/api/scan.rs`
- Modify: `src/api/mod.rs` (uncomment `pub mod scan;`)

**Interfaces:**
- Consumes: `scan::scan_tv_root` (Task 8), `ffprobe::probe_duration` (Task 3), `AppState` (Task 9).
- Produces: `scan::trigger_scan` axum handler for `POST /api/scan`.

- [ ] **Step 1: Write `src/api/scan.rs` with a failing test**

```rust
use crate::api::AppState;
use crate::ffprobe::probe_duration;
use crate::scan::scan_tv_root;
use axum::{extract::State, http::StatusCode, Json};
use serde::Serialize;

#[derive(Serialize)]
pub struct ScanReportJson {
    pub shows_scanned: usize,
    pub episodes_upserted: usize,
    pub episodes_removed: usize,
}

pub async fn trigger_scan(State(state): State<AppState>) -> Result<Json<ScanReportJson>, StatusCode> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::Router;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use std::fs;
    use std::sync::{Arc, Mutex};
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[tokio::test]
    async fn trigger_scan_returns_counts_for_discovered_episode() {
        let root = tempdir().unwrap();
        let show_dir = root.path().join("Breaking Bad");
        fs::create_dir(&show_dir).unwrap();
        fs::write(show_dir.join("S01E01 - Pilot.m4v"), b"").unwrap();

        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&conn).unwrap();
        let state = AppState {
            db: Arc::new(Mutex::new(conn)),
            tv_root: root.path().to_path_buf(),
        };
        let app = Router::new()
            .route("/api/scan", post(trigger_scan))
            .with_state(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/scan")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["shows_scanned"], 1);
        assert_eq!(json["episodes_upserted"], 1);
    }
}
```

Uncomment in `src/api/mod.rs`: `pub mod scan;`

Note: this test exercises the real `ffprobe::probe_duration` (not a stub), which is safe regardless of whether `ffprobe` is installed on the machine running the tests — it either returns a real duration or `None`, and the test only asserts on the scan counts, not on the duration value.

- [ ] **Step 2: Run test, verify it fails**

Run: `cargo test api::scan:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 3: Implement `trigger_scan`**

```rust
pub async fn trigger_scan(State(state): State<AppState>) -> Result<Json<ScanReportJson>, StatusCode> {
    let conn = state.db.lock().unwrap();
    let report = scan_tv_root(&conn, &state.tv_root, probe_duration)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(ScanReportJson {
        shows_scanned: report.shows_scanned,
        episodes_upserted: report.episodes_upserted,
        episodes_removed: report.episodes_removed,
    }))
}
```

- [ ] **Step 4: Run test, verify it passes**

Run: `cargo test api::scan::`
Expected: `test result: ok. 1 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/api/scan.rs src/api/mod.rs
git commit -m "feat: add scan-trigger API endpoint"
```

---

### Task 11: HTTP API exclude and progress endpoints

**Files:**
- Create: `src/api/episodes.rs`
- Modify: `src/api/mod.rs` (uncomment `pub mod episodes;`)

**Interfaces:**
- Consumes: `db::set_excluded`, `db::get_episode`, `db::upsert_progress` (Tasks 5–6), `AppState` (Task 9).
- Produces: `episodes::set_excluded`, `episodes::update_progress` axum handlers.

- [ ] **Step 1: Write `src/api/episodes.rs` with failing tests**

```rust
use crate::api::AppState;
use crate::db;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct ExcludeBody {
    pub excluded: bool,
}

pub async fn set_excluded(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ExcludeBody>,
) -> StatusCode {
    todo!()
}

#[derive(Deserialize)]
pub struct ProgressBody {
    pub position_seconds: f64,
}

const WATCHED_THRESHOLD_SECONDS: f64 = 30.0;

pub async fn update_progress(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ProgressBody>,
) -> Result<StatusCode, StatusCode> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filename::ParsedEpisode;
    use axum::routing::post;
    use axum::Router;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    fn state_with_one_episode(duration_seconds: Option<f64>) -> (AppState, i64) {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep_id = db::upsert_episode(
            &conn,
            show_id,
            &ParsedEpisode { season: 1, episode: 1, title: "Pilot".to_string() },
            "/tv/Breaking Bad/S01E01 - Pilot.m4v",
            duration_seconds,
        )
        .unwrap();
        (
            AppState { db: Arc::new(Mutex::new(conn)), tv_root: "/tv".into() },
            ep_id,
        )
    }

    fn router(state: AppState) -> Router {
        Router::new()
            .route("/api/episodes/:id/exclude", post(set_excluded))
            .route("/api/episodes/:id/progress", post(update_progress))
            .with_state(state)
    }

    #[tokio::test]
    async fn set_excluded_persists_the_flag() {
        let (state, ep_id) = state_with_one_episode(None);
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/exclude"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"excluded": true}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(db::get_episode(&conn, ep_id).unwrap().unwrap().excluded);
    }

    #[tokio::test]
    async fn update_progress_marks_watched_near_the_end() {
        let (state, ep_id) = state_with_one_episode(Some(1800.0));
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/progress"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"position_seconds": 1780.0}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        let progress = db::get_progress(&conn, ep_id).unwrap().unwrap();
        assert_eq!(progress.position_seconds, 1780.0);
        assert!(progress.watched, "1780s of a 1800s episode should count as watched");
    }

    #[tokio::test]
    async fn update_progress_does_not_mark_watched_mid_episode() {
        let (state, ep_id) = state_with_one_episode(Some(1800.0));
        let db = state.db.clone();
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/progress"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"position_seconds": 400.0}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(!db::get_progress(&conn, ep_id).unwrap().unwrap().watched);
    }

    #[tokio::test]
    async fn update_progress_returns_404_for_unknown_episode() {
        let (state, _) = state_with_one_episode(None);
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/episodes/999/progress")
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"position_seconds": 10.0}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
```

Uncomment in `src/api/mod.rs`: `pub mod episodes;`

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test api::episodes:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 3: Implement the two handlers**

```rust
pub async fn set_excluded(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ExcludeBody>,
) -> StatusCode {
    let conn = state.db.lock().unwrap();
    match db::set_excluded(&conn, id, body.excluded) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

pub async fn update_progress(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ProgressBody>,
) -> Result<StatusCode, StatusCode> {
    let conn = state.db.lock().unwrap();
    let episode = db::get_episode(&conn, id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let watched = episode
        .duration_seconds
        .map(|d| body.position_seconds >= d - WATCHED_THRESHOLD_SECONDS)
        .unwrap_or(false);
    db::upsert_progress(&conn, id, body.position_seconds, watched)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test api::episodes::`
Expected: `test result: ok. 4 passed; 0 failed`

- [ ] **Step 5: Commit**

```bash
git add src/api/episodes.rs src/api/mod.rs
git commit -m "feat: add exclude-toggle and progress-update API endpoints"
```

---

### Task 12: Media streaming route

**Files:**
- Create: `src/api/media.rs`
- Modify: `src/api/mod.rs` (uncomment `pub mod media;`)

**Interfaces:**
- Consumes: `db::get_episode` (Task 5), `AppState` (Task 9).
- Produces: `media::stream_episode` axum handler for `GET /media/episodes/:id`, Range-aware.

- [ ] **Step 1: Write `src/api/media.rs` with failing tests**

```rust
use crate::api::AppState;
use crate::db;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tower::ServiceExt;
use tower_http::services::ServeFile;

pub async fn stream_episode(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    request: axum::extract::Request,
) -> Result<Response, StatusCode> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use axum::Router;
    use http_body_util::BodyExt;
    use rusqlite::Connection;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    fn router(state: AppState) -> Router {
        Router::new()
            .route("/media/episodes/:id", get(stream_episode))
            .with_state(state)
    }

    fn state_with_episode_file(file_path: Option<&str>) -> AppState {
        let conn = Connection::open_in_memory().unwrap();
        db::migrate(&conn).unwrap();
        if let Some(fp) = file_path {
            let show_id = db::upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
            db::upsert_episode(
                &conn,
                show_id,
                &crate::filename::ParsedEpisode {
                    season: 1,
                    episode: 1,
                    title: "Pilot".to_string(),
                },
                fp,
                None,
            )
            .unwrap();
        }
        AppState { db: Arc::new(Mutex::new(conn)), tv_root: "/tv".into() }
    }

    #[tokio::test]
    async fn missing_episode_returns_404() {
        let app = router(state_with_episode_file(None));
        let request = axum::http::Request::builder()
            .uri("/media/episodes/1")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn range_request_returns_partial_content() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"0123456789").unwrap();
        let app = router(state_with_episode_file(Some(tmp.path().to_str().unwrap())));

        let request = axum::http::Request::builder()
            .uri("/media/episodes/1")
            .header("Range", "bytes=2-5")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"2345");
    }

    #[tokio::test]
    async fn no_range_header_returns_full_file() {
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"0123456789").unwrap();
        let app = router(state_with_episode_file(Some(tmp.path().to_str().unwrap())));

        let request = axum::http::Request::builder()
            .uri("/media/episodes/1")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], b"0123456789");
    }
}
```

Uncomment in `src/api/mod.rs`: `pub mod media;`

- [ ] **Step 2: Run tests, verify they fail**

Run: `cargo test api::media:: -- --nocapture`
Expected: compile error from `todo!()`.

- [ ] **Step 3: Implement `stream_episode`**

```rust
pub async fn stream_episode(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    request: axum::extract::Request,
) -> Result<Response, StatusCode> {
    let file_path = {
        let conn = state.db.lock().unwrap();
        db::get_episode(&conn, id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?
            .file_path
    };
    Ok(ServeFile::new(file_path)
        .oneshot(request)
        .await
        .into_response())
}
```

- [ ] **Step 4: Run tests, verify they pass**

Run: `cargo test api::media::`
Expected: `test result: ok. 3 passed; 0 failed`

- [ ] **Step 5: Run the full test suite**

Run: `cargo test`
Expected: all tests across every module pass (roughly 40 tests total by this point).

- [ ] **Step 6: Commit**

```bash
git add src/api/media.rs src/api/mod.rs
git commit -m "feat: add range-aware media streaming endpoint"
```

---

### Task 13: Wire main.rs, config, and static file serving

**Files:**
- Create: `src/config.rs`
- Modify: `src/main.rs` (replace the Task-1 stub with the full router)

**Interfaces:**
- Consumes: everything from Tasks 4–12 (`db::open`/`migrate`, `AppState`, all `api::*` handlers).
- Produces: the running `binger` binary, reading `BINGER_TV_ROOT`, `BINGER_DB_PATH`, `BINGER_PORT` from the environment.

- [ ] **Step 1: Write `src/config.rs`**

```rust
use std::path::PathBuf;

pub struct Config {
    pub tv_root: PathBuf,
    pub db_path: String,
    pub port: u16,
}

impl Config {
    pub fn from_env() -> Self {
        Config {
            tv_root: PathBuf::from(
                std::env::var("BINGER_TV_ROOT").expect("BINGER_TV_ROOT must be set"),
            ),
            db_path: std::env::var("BINGER_DB_PATH").expect("BINGER_DB_PATH must be set"),
            port: std::env::var("BINGER_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(8097),
        }
    }
}
```

- [ ] **Step 2: Replace `src/main.rs`**

```rust
mod api;
mod config;
mod db;
mod ffprobe;
mod filename;
mod models;
mod next_up;
mod scan;

use api::{episodes, media, scan as scan_api, shows, AppState};
use axum::{
    routing::{get, post},
    Router,
};
use config::Config;
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use tower_http::services::ServeDir;

#[tokio::main]
async fn main() {
    let config = Config::from_env();

    let conn = Connection::open(&config.db_path).expect("failed to open database");
    db::migrate(&conn).expect("failed to run migrations");

    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        tv_root: config.tv_root.clone(),
    };

    let app = Router::new()
        .route("/api/shows", get(shows::list_shows))
        .route("/api/shows/:id", get(shows::get_show))
        .route("/api/scan", post(scan_api::trigger_scan))
        .route("/api/episodes/:id/exclude", post(episodes::set_excluded))
        .route("/api/episodes/:id/progress", post(episodes::update_progress))
        .route("/media/episodes/:id", get(media::stream_episode))
        .fallback_service(ServeDir::new("static"))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", config.port))
        .await
        .expect("failed to bind port");
    println!("binger listening on port {}", config.port);
    axum::serve(listener, app).await.expect("server error");
}
```

Note: `fallback_service` (not `.nest_service("/", ...)`) is used so that the `/api/*` and `/media/*` routes above take priority and only unmatched paths fall through to serving `static/`.

- [ ] **Step 3: Build and run the full test suite**

Run: `cargo build && cargo test`
Expected: builds cleanly, all tests pass.

- [ ] **Step 4: Manual smoke test with a real fixture directory**

```bash
mkdir -p /tmp/binger-smoke/tv/Breaking\ Bad
touch "/tmp/binger-smoke/tv/Breaking Bad/S01E01 - Pilot.m4v"
BINGER_TV_ROOT=/tmp/binger-smoke/tv BINGER_DB_PATH=/tmp/binger-smoke/binger.db BINGER_PORT=8097 cargo run &
sleep 1
curl -s -X POST localhost:8097/api/scan
echo
curl -s localhost:8097/api/shows
echo
kill %1
rm -rf /tmp/binger-smoke
```
Expected: the scan response shows `"shows_scanned":1,"episodes_upserted":1`, and `/api/shows` returns a JSON array with `"name":"Breaking Bad"` and a `next_up` pointing at episode 1.

- [ ] **Step 5: Commit**

```bash
git add src/config.rs src/main.rs
git commit -m "feat: wire config, database, and full router together"
```

---

### Task 14: Frontend

**Files:**
- Create: `static/index.html`
- Create: `static/style.css`
- Create: `static/app.js`

**Interfaces:**
- Consumes: `GET /api/shows`, `GET /api/shows/:id`, `POST /api/scan`, `POST /api/episodes/:id/exclude`, `POST /api/episodes/:id/progress`, `GET /media/episodes/:id` (Tasks 9–12).

No automated tests for this task — it's manually verified in the browser per Step 4 below, matching the design spec's note that actual playback/seeking isn't meaningfully coverable by automated tests.

- [ ] **Step 1: Write `static/index.html`**

```html
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>binger</title>
  <link rel="stylesheet" href="/style.css" />
</head>
<body>
  <header>
    <h1>binger</h1>
    <button id="rescan-button">Rescan</button>
  </header>

  <main id="home-view">
    <ul id="show-list"></ul>
  </main>

  <main id="show-view" hidden>
    <button id="back-to-home">&larr; Shows</button>
    <h2 id="show-title"></h2>
    <ul id="episode-list"></ul>
  </main>

  <main id="player-view" hidden>
    <button id="back-to-show">&larr; Episodes</button>
    <h2 id="player-title"></h2>
    <video id="player" controls></video>
    <button id="play-next-button" hidden>Play next episode</button>
  </main>

  <script type="module" src="/app.js"></script>
</body>
</html>
```

- [ ] **Step 2: Write `static/style.css`**

```css
body {
  font-family: system-ui, sans-serif;
  max-width: 800px;
  margin: 0 auto;
  padding: 1rem;
}

header {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

ul {
  list-style: none;
  padding: 0;
}

li {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 0.5rem;
  border-bottom: 1px solid #ccc;
  cursor: pointer;
}

li.excluded {
  opacity: 0.5;
}

li.excluded .episode-main {
  cursor: default;
  pointer-events: none;
}

video {
  width: 100%;
}

[hidden] {
  display: none;
}
```

- [ ] **Step 3: Write `static/app.js`**

```js
const homeView = document.getElementById("home-view");
const showView = document.getElementById("show-view");
const playerView = document.getElementById("player-view");

const showList = document.getElementById("show-list");
const showTitle = document.getElementById("show-title");
const episodeList = document.getElementById("episode-list");

const player = document.getElementById("player");
const playerTitle = document.getElementById("player-title");
const playNextButton = document.getElementById("play-next-button");

let currentShowId = null;
let currentEpisodeId = null;
let progressTimer = null;

function showOnly(view) {
  for (const v of [homeView, showView, playerView]) {
    v.hidden = v !== view;
  }
}

async function loadHome() {
  showOnly(homeView);
  const shows = await fetch("/api/shows").then((r) => r.json());
  showList.innerHTML = "";
  for (const show of shows) {
    const li = document.createElement("li");
    const label = show.next_up
      ? `S${pad(show.next_up.season)}E${pad(show.next_up.episode)}`
      : "all watched";
    li.textContent = `${show.name} — ${label}`;
    li.addEventListener("click", () => loadShow(show.id));
    showList.appendChild(li);
  }
}

async function loadShow(showId) {
  currentShowId = showId;
  const show = await fetch(`/api/shows/${showId}`).then((r) => r.json());
  showTitle.textContent = show.name;
  episodeList.innerHTML = "";
  for (const episode of show.episodes) {
    const li = document.createElement("li");
    li.className = episode.excluded ? "excluded" : "";

    const main = document.createElement("span");
    main.className = "episode-main";
    const watched = episode.watched ? "✓ " : "";
    const resume =
      !episode.watched && episode.position_seconds > 0
        ? ` (${formatTime(episode.position_seconds)})`
        : "";
    main.textContent = `${watched}S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}${resume}`;
    main.addEventListener("click", () => loadPlayer(episode));

    const excludeButton = document.createElement("button");
    excludeButton.textContent = episode.excluded ? "Include" : "Exclude";
    excludeButton.addEventListener("click", async (event) => {
      event.stopPropagation();
      await fetch(`/api/episodes/${episode.id}/exclude`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ excluded: !episode.excluded }),
      });
      loadShow(showId);
    });

    li.appendChild(main);
    li.appendChild(excludeButton);
    episodeList.appendChild(li);
  }
  showOnly(showView);
}

function loadPlayer(episode) {
  currentEpisodeId = episode.id;
  playerTitle.textContent = `S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}`;
  playNextButton.hidden = true;
  player.src = `/media/episodes/${episode.id}`;

  player.addEventListener(
    "loadedmetadata",
    () => {
      if (episode.position_seconds > 0) {
        player.currentTime = episode.position_seconds;
      }
    },
    { once: true },
  );

  clearInterval(progressTimer);
  progressTimer = setInterval(saveProgress, 10_000);

  player.onended = async () => {
    await saveProgress();
    playNextButton.hidden = false;
  };

  showOnly(playerView);
  player.play();
}

async function saveProgress() {
  if (currentEpisodeId === null || player.currentTime === 0) return;
  await fetch(`/api/episodes/${currentEpisodeId}/progress`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ position_seconds: player.currentTime }),
  });
}

async function playNextEpisode() {
  const show = await fetch(`/api/shows/${currentShowId}`).then((r) => r.json());
  const next = show.episodes.find((e) => !e.excluded && !e.watched);
  if (next) {
    loadPlayer(next);
  } else {
    loadShow(currentShowId);
  }
}

function pad(n) {
  return String(n).padStart(2, "0");
}

function formatTime(totalSeconds) {
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = Math.floor(totalSeconds % 60);
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

document.getElementById("rescan-button").addEventListener("click", async () => {
  await fetch("/api/scan", { method: "POST" });
  loadHome();
});
document.getElementById("back-to-home").addEventListener("click", loadHome);
document.getElementById("back-to-show").addEventListener("click", () => {
  clearInterval(progressTimer);
  player.pause();
  loadShow(currentShowId);
});
playNextButton.addEventListener("click", playNextEpisode);

loadHome();
```

- [ ] **Step 4: Manual browser verification**

```bash
mkdir -p /tmp/binger-smoke/tv/Breaking\ Bad
cp <some-real-.m4v-file-you-have> "/tmp/binger-smoke/tv/Breaking Bad/S01E01 - Pilot.m4v"
BINGER_TV_ROOT=/tmp/binger-smoke/tv BINGER_DB_PATH=/tmp/binger-smoke/binger.db BINGER_PORT=8097 cargo run
```

Open `http://localhost:8097` and verify by hand:
- clicking "Rescan" populates the show list,
- clicking the show lists the episode,
- clicking the episode plays it and seeking works (scrub the native video controls),
- pausing partway through, going back, and reopening the episode resumes near the same position,
- clicking "Exclude" greys the row out and removes it from being clickable, and toggling it back to "Include" restores it,
- letting an episode play to the end marks it watched (checkmark appears back on the show view) and shows "Play next episode".

Stop the server (Ctrl-C) and `rm -rf /tmp/binger-smoke` when done.

- [ ] **Step 5: Commit**

```bash
git add static/
git commit -m "feat: add browser frontend for browsing and playback"
```

---

### Task 15: Nix packaging

**Files:**
- Modify: `flake.nix` (add `packages` output)
- Create: `builder.nu`
- Create: `hashes.json`

**Interfaces:**
- Consumes: `Cargo.toml`/`Cargo.lock` (Task 1 onward).
- Produces: `packages.x86_64-linux.default` — the built `binger` binary — consumed by the NixOS module (Task 16).

This mirrors `backup-btrfs`'s existing packaging pattern exactly (a hand-rolled `builder.nu` derivation with cargo dependencies vendored into a separate fixed-output derivation), substituting `binger` for `backup-btrfs`.

- [ ] **Step 1: Write `builder.nu`**

```nu
#!/usr/bin/env -S nu --stdin
use std/log

def main [] {}

def "main vendor" [
  src: string
] {
  let cargo_home = $"($env.TMP)/cargo_home"
  mkdir $cargo_home

  cd $src
  CARGO_HOME=$cargo_home cargo vendor $env.out -q
}

def "main build" [
  src: string
  deps: string
  package: string
  cargo_config: string
] {
  let out = $env.out
  let cargo_target = $"($out)/cargo_target"
  let cargo_home = $"($out)/cargo_home"

  mkdir $cargo_home

  $cargo_config | from toml | upsert source.vendored-sources.directory $deps | save $"($cargo_home)/config.toml"

  cd $src
  mkdir $cargo_target
  mkdir $"($out)/bin"
  CARGO_HOME=$cargo_home CARGO_TARGET_DIR=$cargo_target cargo build --release --offline --frozen --verbose
  cp $"($out)/cargo_target/release/($package)" $"($out)/bin/($package)"

  cp -r static $"($out)/static"

  if ($cargo_home | path exists) {
    rm -r $cargo_home
  }
  rm -r $cargo_target
}
```

Note the one addition versus `backup-btrfs`'s version: `cp -r static $"($out)/static"` — `main.rs` serves `static/` relative to the process's working directory (Task 13), so the built output must ship that directory alongside the binary. The systemd unit (Task 16) sets `WorkingDirectory` to this package's output so `ServeDir::new("static")` resolves correctly at runtime.

- [ ] **Step 2: Write `hashes.json` with a placeholder hash**

```json
{
  "nix_hash": "0000000000000000000000000000000000000000000000000000",
  "vendor_output": ""
}
```

This is deliberately wrong — it gets computed and overwritten in Step 4.

- [ ] **Step 3: Add the `packages` output to `flake.nix`**

Insert into the `let` block (after `pkgs = ...`), and add a `packages` attribute to the returned set:

```nix
      binger-cargo-toml = builtins.fromTOML (builtins.readFile ./Cargo.toml);
      hashes-json = builtins.fromJSON (builtins.readFile ./hashes.json);
      buildInputs = with pkgs; [ rustc cargo gcc ];
      path = builtins.concatStringsSep ":" (builtins.map (input: "${input}/bin") buildInputs);

      binger-deps = derivation {
        inherit system;
        name = "${binger-cargo-toml.package.name}-${hashes-json.nix_hash}-deps";
        builder = "${pkgs.nushell}/bin/nu";
        PATH = path;
        args = [ ./builder.nu "vendor" ./. ];

        outputHashAlgo = "sha256";
        outputHashMode = "recursive";
        outputHash = hashes-json.nix_hash;
      };

      binger-bin = derivation {
        inherit system;
        name = "${binger-cargo-toml.package.name}-v${binger-cargo-toml.package.version}";
        builder = "${pkgs.nushell}/bin/nu";
        PATH = path;
        args = [ ./builder.nu "build" ./. binger-deps "binger" hashes-json.vendor_output ];
      };
```

And add to the returned attribute set (alongside `devShells`):

```nix
      packages.${system} = {
        deps = binger-deps;
        bin = binger-bin;
        default = binger-bin;
      };
```

- [ ] **Step 4: Compute the real vendor hash**

```bash
nix run nixpkgs#cargo -- generate-lockfile   # if Cargo.lock doesn't exist yet
TEMP_DIR=$(mktemp -d)
CARGO_CONFIG=$(nix shell nixpkgs#cargo -c cargo vendor "$TEMP_DIR")
HASH=$(nix hash path --format nix32 "$TEMP_DIR")
rm -rf "$TEMP_DIR"
```

Write the real values into `hashes.json`:

```json
{
  "nix_hash": "<value of $HASH from above>",
  "vendor_output": "<value of $CARGO_CONFIG from above, as a JSON string>"
}
```

(`$CARGO_CONFIG` is TOML text — put it in the JSON file as a single string value with newlines escaped as `\n`, matching the format already used by `backup-btrfs/hashes.json`.)

- [ ] **Step 5: Build and verify**

Run: `nix build`
Expected: succeeds, producing `./result/bin/binger` and `./result/static/`.

Run: `./result/bin/binger --help 2>&1 | head -1` — this will actually just try to run the server and fail fast without env vars set, which is expected; the point of this check is only that the binary exists and is executable:

Run: `file ./result/bin/binger`
Expected: `ELF 64-bit LSB pie executable, x86-64, ...`

- [ ] **Step 6: Commit**

```bash
git add flake.nix builder.nu hashes.json Cargo.lock
git commit -m "build: add Nix packaging (vendored deps + release binary)"
```

---

### Task 16: NixOS module

**Files:**
- Modify: `flake.nix` (add `nixosModules.default`)

**Interfaces:**
- Consumes: `packages.${system}.default` (Task 15).
- Produces: `hochreiner.services.binger` NixOS module options, consumed by `charon`'s `configuration.nix` (Task 17).

- [ ] **Step 1: Add the module to `flake.nix`**

Add to the returned attribute set (alongside `packages` and `devShells`):

```nix
      nixosModules.${system}.default = { config, lib, pkgs, ... }:
        with lib;
        let
          cfg = config.hochreiner.services.binger;
        in {
          options.hochreiner.services.binger = {
            enable = mkEnableOption "Enables the binger service";
            tv_root = mkOption {
              type = types.path;
              description = "Path to the TV shows directory (one subfolder per show)";
              example = "/raid/media/tv_series";
            };
            port = mkOption {
              type = types.port;
              default = 8097;
              description = "Port binger listens on";
            };
          };

          config = mkIf cfg.enable {
            systemd.services."hochreiner.binger" = {
              description = "binger TV show watcher";
              wantedBy = [ "multi-user.target" ];
              after = [ "network.target" ];
              serviceConfig = let pkg = self.packages.${system}.default;
              in {
                Type = "simple";
                Restart = "on-failure";
                StateDirectory = "binger";
                WorkingDirectory = "${pkg}";
                Environment = [
                  "BINGER_TV_ROOT=${cfg.tv_root}"
                  "BINGER_DB_PATH=/var/lib/binger/binger.db"
                  "BINGER_PORT=${toString cfg.port}"
                  "PATH=${pkgs.ffmpeg}/bin:/run/current-system/sw/bin"
                ];
                ExecStart = "${pkg}/bin/binger";
              };
            };
          };
        };
```

Note `WorkingDirectory = "${pkg}"` (the package output root, which contains both `bin/` and `static/` per Task 15's `builder.nu`) — this is what lets `ServeDir::new("static")` in `main.rs` (a path relative to the process's working directory) find the frontend files at runtime. `StateDirectory = "binger"` is systemd's mechanism for creating and persisting `/var/lib/binger` across upgrades, per the design spec's concern about not losing data on rebuilds.

- [ ] **Step 2: Verify the flake still evaluates**

Run: `nix flake check`
Expected: no errors (this project has no automated NixOS VM test; this step just confirms the Nix expression itself is well-formed).

- [ ] **Step 3: Commit**

```bash
git add flake.nix
git commit -m "feat: add NixOS module (hochreiner.services.binger)"
```

---

### Task 17: Wire into charon

**Files:**
- Modify: `administration/units/charon/flake.nix` (add `binger` input, if this file pins its own inputs the way `backup-btrfs` is consumed elsewhere — check how other service flakes, e.g. `snapshot-browser`, are wired into `charon`'s `configuration.nix` and match that exact pattern)
- Modify: `administration/units/charon/configuration.nix` (import the module, enable it, add the nginx vhost)

This task touches the `administration` repo, not `binger`. It's the last step connecting the two.

**Interfaces:**
- Consumes: `binger`'s `nixosModules.default` (Task 16).

- [ ] **Step 1: Check how an existing sibling service (e.g. `snapshot-browser`) is wired into `charon`**

Run: `grep -n "snapshot-browser\|inputs\." administration/units/charon/*.nix | head -30`

Follow whatever pattern is already used there for adding a flake input and importing its module — it should closely resemble `backup-btrfs`'s module shown in Task 16, just consumed from `charon`'s side instead of defined.

- [ ] **Step 2: Add the nginx virtual host to `administration/units/charon/configuration.nix`**

Add alongside the existing `virtualHosts."cinito.home.hochreiner.net"` block (`administration/units/charon/configuration.nix:153-160`):

```nix
    virtualHosts."binger.home.hochreiner.net" = {
      forceSSL = true;
      sslCertificate = "/var/certs/binger.home.hochreiner.net.crt";
      sslCertificateKey = "/var/certs/binger.home.hochreiner.net.key";
      locations."/" = {
        proxyPass = "http://localhost:8097";
        proxyWebsockets = false;
        extraConfig = ''
          proxy_max_temp_file_size 0;
        '';
      };
    };
```

(`proxy_max_temp_file_size 0` avoids nginx buffering large video responses to disk; not strictly required but matches good practice for proxying media files.)

- [ ] **Step 3: Enable the service**

Add near the `services.jellyfin` block:

```nix
  hochreiner.services.binger = {
    enable = true;
    tv_root = "/raid/media/tv_series";
  };
```

- [ ] **Step 4: Dry-build charon's configuration (do not switch)**

Run (from the `administration` repo): `nixos-rebuild build --flake .#charon`
Expected: builds successfully with no evaluation errors. This only builds the configuration locally — it does not deploy or restart anything on the real `charon` host.

- [ ] **Step 5: Generate the TLS certificate (manual, not run by this plan)**

This step needs the private CA key material under `~/Documents/certificates/openssl`, which lives outside this repo and outside what an automated task should touch. Run it yourself:

```nu
use administration/units/certificates/mod.nu *
server_cert binger.home.hochreiner.net /path/to/copy/to
```

Then copy the resulting `.crt`/`.key` to `/var/certs/` on `charon`, matching how `cinito.home.hochreiner.net`'s certificate is already deployed there.

- [ ] **Step 6: Deploy (manual — confirm with the user before running)**

Deploying to `charon` (a shared, always-on machine also running Jellyfin) is a real, hard-to-reverse action against live infrastructure — do not run `nixos-rebuild switch` as part of executing this plan without the user's explicit go-ahead at the time. Once ready:

```bash
nixos-rebuild switch --flake .#charon --target-host charon_admin@charon --use-remote-sudo
```

- [ ] **Step 7: Commit the administration repo changes**

```bash
cd administration
git add units/charon/configuration.nix units/charon/flake.nix units/charon/flake.lock
git commit -m "feat: deploy binger service on charon"
```
