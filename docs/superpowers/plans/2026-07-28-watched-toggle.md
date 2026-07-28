# Manual Watched Toggle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let a user manually mark an episode as watched or unwatched from the show's episode list, independent of the automatic watched-detection in `update_progress`.

**Architecture:** Mirror the existing `excluded` toggle end-to-end: a `db` upsert function that preserves `position_seconds`, an axum handler that calls it, a route registration in `main.rs`, and a second per-episode button in the vanilla-JS frontend.

**Tech Stack:** Rust (axum, rusqlite), vanilla JS (no build step), sqlite.

## Global Constraints

- No existence check on the episode id in the handler — matches `set_excluded`'s current behavior (spec: "API" section).
- Toggling watched off must NOT reset `position_seconds` (spec: "DB layer" section).
- Frontend button follows the exact click-handler pattern of the existing Include/Exclude button (spec: "Frontend" section).

---

### Task 1: DB layer — `set_watched`

**Files:**
- Modify: `src/db.rs` (add function after `upsert_progress`, ends around `src/db.rs:202`)
- Test: `src/db.rs` (`#[cfg(test)] mod tests` block, alongside `set_excluded_toggles_flag`)

**Interfaces:**
- Consumes: `db::get_progress(conn, episode_id) -> rusqlite::Result<Option<Progress>>` (existing, `src/db.rs:171`), `Progress { episode_id, position_seconds, watched }` (existing, `src/models.rs:20-25`).
- Produces: `pub fn set_watched(conn: &Connection, episode_id: i64, watched: bool) -> rusqlite::Result<()>` — later tasks (the API handler) call this directly.

- [ ] **Step 1: Write the failing tests**

Add to the `mod tests` block in `src/db.rs`, after `progress_upsert_overwrites_previous_value`:

```rust
    #[test]
    fn set_watched_creates_progress_row_when_missing() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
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
    fn set_watched_preserves_position_seconds() {
        let conn = conn();
        let show_id = upsert_show(&conn, "Breaking Bad", "/tv/Breaking Bad").unwrap();
        let ep = upsert_episode(
            &conn,
            show_id,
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
            progress.position_seconds, 754.0,
            "toggling watched must not change position_seconds"
        );

        set_watched(&conn, ep, false).unwrap();
        let progress = get_progress(&conn, ep).unwrap().unwrap();
        assert!(!progress.watched);
        assert_eq!(
            progress.position_seconds, 754.0,
            "toggling watched off must not change position_seconds"
        );
    }
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test --lib db::tests::set_watched -- --nocapture`
Expected: FAIL with a compile error — `set_watched` not found in `db`.

- [ ] **Step 3: Write minimal implementation**

Add to `src/db.rs`, directly after `upsert_progress` (after the closing `}` around line 202):

```rust
pub fn set_watched(conn: &Connection, episode_id: i64, watched: bool) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO progress (episode_id, position_seconds, watched, updated_at)
         VALUES (?1, 0, ?2, datetime('now'))
         ON CONFLICT(episode_id) DO UPDATE SET
            watched = excluded.watched,
            updated_at = excluded.updated_at",
        params![episode_id, watched as i64],
    )?;
    Ok(())
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --lib db::tests::set_watched -- --nocapture`
Expected: PASS (2 tests)

- [ ] **Step 5: Commit**

```bash
git add src/db.rs
git commit -m "feat: add db::set_watched for manual watched toggle"
```

---

### Task 2: API handler + route registration

**Files:**
- Modify: `src/api/episodes.rs` (add handler after `set_excluded`, around `src/api/episodes.rs:25`)
- Modify: `src/main.rs:41` (add route after the exclude route)
- Test: `src/api/episodes.rs` (`#[cfg(test)] mod tests` block)

**Interfaces:**
- Consumes: `db::set_watched(conn, episode_id, watched) -> rusqlite::Result<()>` (Task 1), `AppState { db, tv_root, tmdb_client }` (existing, `src/api/mod.rs:11-16`).
- Produces: `pub async fn set_watched(State(state), Path(id), Json(body): Json<WatchedBody>) -> StatusCode` and `pub struct WatchedBody { pub watched: bool }` — consumed by the route registration in this same task. No later task depends on these beyond routing.

- [ ] **Step 1: Write the failing test**

Add to the `mod tests` block in `src/api/episodes.rs`, after `set_excluded_persists_the_flag`. It needs its own router (the existing `router()` helper only wires up `/exclude` and `/progress`), so add a second router helper alongside it:

```rust
    fn watched_router(state: AppState) -> Router {
        Router::new()
            .route("/api/episodes/:id/watched", post(set_watched))
            .with_state(state)
    }

    #[tokio::test]
    async fn set_watched_persists_the_flag() {
        let (state, ep_id) = state_with_one_episode(None);
        let db = state.db.clone();
        let app = watched_router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/episodes/{ep_id}/watched"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(r#"{"watched": true}"#))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        assert!(db::get_progress(&conn, ep_id).unwrap().unwrap().watched);
    }
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --lib episodes::tests::set_watched -- --nocapture`
Expected: FAIL with a compile error — `set_watched` not found (function) in this module.

- [ ] **Step 3: Write minimal implementation**

Add to `src/api/episodes.rs`, directly after `set_excluded` (after its closing `}`, before the `ProgressBody` struct):

```rust
#[derive(Deserialize)]
pub struct WatchedBody {
    pub watched: bool,
}

pub async fn set_watched(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<WatchedBody>,
) -> StatusCode {
    let conn = state.db.lock().unwrap();
    match db::set_watched(&conn, id, body.watched) {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
```

Then register the route in `src/main.rs`, replacing the block at `src/main.rs:41`:

```rust
        .route("/api/episodes/:id/exclude", post(episodes::set_excluded))
        .route("/api/episodes/:id/watched", post(episodes::set_watched))
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test --lib` (run the full suite — this also confirms `main.rs` still compiles with the new route)
Expected: PASS, all tests green

- [ ] **Step 5: Commit**

```bash
git add src/api/episodes.rs src/main.rs
git commit -m "feat: add POST /api/episodes/:id/watched endpoint"
```

---

### Task 3: Frontend toggle button

**Files:**
- Modify: `static/app.js:56-71` (inside `loadShow`, alongside the existing `excludeButton`)

**Interfaces:**
- Consumes: `POST /api/episodes/:id/watched` with body `{"watched": bool}` (Task 2), `episode.watched` (existing field on the `EpisodeJson` the show-detail endpoint already returns, `src/api/shows.rs:36`).
- Produces: nothing consumed by later tasks — this is the last task.

- [ ] **Step 1: Add the watched button**

In `static/app.js`, inside the `for (const episode of show.episodes)` loop in `loadShow`, add a `watchedButton` right after the existing `excludeButton` block (after line 67's closing brace, before `li.appendChild(main);`):

```javascript
    const watchedButton = document.createElement("button");
    watchedButton.textContent = episode.watched ? "Mark unwatched" : "Mark watched";
    watchedButton.addEventListener("click", async (event) => {
      event.stopPropagation();
      await fetch(`/api/episodes/${episode.id}/watched`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ watched: !episode.watched }),
      });
      loadShow(showId);
    });
```

And append it alongside the other elements — change:

```javascript
    li.appendChild(main);
    li.appendChild(excludeButton);
    episodeList.appendChild(li);
```

to:

```javascript
    li.appendChild(main);
    li.appendChild(excludeButton);
    li.appendChild(watchedButton);
    episodeList.appendChild(li);
```

- [ ] **Step 2: Manually verify in the browser**

Run: `cargo run` (from the `binger` project root; requires `TV_ROOT`/`DB_PATH` env per `src/config.rs` — check existing dev workflow in `mod.nu`/`flake.nix` if unset), then open the app, navigate into a show, and click "Mark watched" / "Mark unwatched" on an episode. Confirm:
- The button label flips after each click.
- The ✓ prefix on the episode title appears/disappears accordingly after the list reloads.
- The row's exclude button and behavior are unaffected.

- [ ] **Step 3: Commit**

```bash
git add static/app.js
git commit -m "feat: add watched toggle button to episode list"
```