# Reset Watched Progress Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let a user reset an individual episode's watched progress (reusing the existing watched/unwatched toggle) and reset watched progress for an entire series (new button + confirmation dialog on the show page).

**Architecture:** Backend: change `db::set_watched` to always zero `position_seconds`, and add a new `db::reset_show_progress` function plus a `POST /api/shows/:id/reset` route that bulk-resets every episode's progress row for a show. Frontend: no change needed for the episode-level reset (existing button/endpoint now resets position as a side effect); add a "Reset series" button next to the show title that confirms via `window.confirm` before calling the new endpoint.

**Tech Stack:** Rust (axum, rusqlite), vanilla JS (no build step), plain CSS.

## Global Constraints

- No new UI element for the per-episode reset — it must reuse the existing `POST /api/episodes/:id/watched` button and endpoint (per spec).
- The series reset must use the browser's native `window.confirm()` — no custom modal component (per spec, matches this app's no-framework style).
- `db::set_watched` changes must not affect `update_progress`'s behavior — playback tracking must keep recording real `position_seconds` (per spec).
- Series reset only touches progress rows belonging to episodes of the target show; other shows' progress must be untouched.

---

### Task 1: Make `set_watched` reset `position_seconds`

**Files:**
- Modify: `src/db.rs:281-291` (the `set_watched` function)
- Modify: `src/db.rs:518-550` (the `set_watched_preserves_position_seconds` test — rename and rewrite)

**Interfaces:**
- Consumes: nothing new.
- Produces: `db::set_watched(conn: &Connection, episode_id: i64, watched: bool) -> rusqlite::Result<()>` — same signature as before, but now always sets `position_seconds = 0` on both insert and update.

- [ ] **Step 1: Rewrite the test to assert the new reset behavior**

Replace the whole `set_watched_preserves_position_seconds` test (`src/db.rs:518-550`) with:

```rust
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
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test set_watched_resets_position_seconds`
Expected: FAIL — the second assertion in each block currently sees `754.0` / `900.0` instead of `0.0` because `set_watched` doesn't touch `position_seconds` on conflict yet.

- [ ] **Step 3: Update `set_watched` to reset position on every call**

In `src/db.rs`, replace the `set_watched` function body:

```rust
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
```

(Only change from before: the `ON CONFLICT` clause now also sets `position_seconds = excluded.position_seconds`, and since the inserted `VALUES` row always has `position_seconds` hardcoded to `0`, this zeroes it on update too.)

- [ ] **Step 4: Run the full db test suite**

Run: `cargo test --lib db::`
Expected: PASS, including `set_watched_resets_position_seconds` and `set_watched_creates_progress_row_when_missing`.

- [ ] **Step 5: Commit**

```bash
git add src/db.rs
git commit -m "fix: reset episode position when toggling watched"
```

---

### Task 2: Add `db::reset_show_progress`

**Files:**
- Modify: `src/db.rs` — add the function after `set_watched` (before the `#[cfg(test)]` module) and a new test inside the existing test module.

**Interfaces:**
- Consumes: `params!` macro and `Connection` already imported in `db.rs`.
- Produces: `db::reset_show_progress(conn: &Connection, show_id: i64) -> rusqlite::Result<()>` — resets `watched` to `false` and `position_seconds` to `0` for every progress row belonging to an episode of `show_id`. Used by Task 3's API handler.

- [ ] **Step 1: Write the failing test**

Add to the `#[cfg(test)] mod tests` block in `src/db.rs` (e.g. after the `set_watched_resets_position_seconds` test):

```rust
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

        let other_show_id =
            upsert_show(&conn, "Better Call Saul", "/tv/Better Call Saul").unwrap();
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
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo test reset_show_progress_only_resets_the_target_show`
Expected: FAIL with a compile error — `reset_show_progress` is not defined yet.

- [ ] **Step 3: Implement `reset_show_progress`**

Add this function to `src/db.rs`, directly after `set_watched`:

```rust
pub fn reset_show_progress(conn: &Connection, show_id: i64) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE progress SET position_seconds = 0, watched = 0, updated_at = datetime('now')
         WHERE episode_id IN (SELECT id FROM episodes WHERE show_id = ?1)",
        params![show_id],
    )?;
    Ok(())
}
```

- [ ] **Step 4: Run the test to verify it passes**

Run: `cargo test --lib db::`
Expected: PASS, including `reset_show_progress_only_resets_the_target_show`.

- [ ] **Step 5: Commit**

```bash
git add src/db.rs
git commit -m "feat: add db::reset_show_progress to bulk-reset a show's watched state"
```

---

### Task 3: Add `POST /api/shows/:id/reset` endpoint

**Files:**
- Modify: `src/api/shows.rs` — add the handler, extend the test module's `router` and imports, add tests.
- Modify: `src/main.rs:38-46` — register the new route.

**Interfaces:**
- Consumes: `db::get_show(conn, id) -> rusqlite::Result<Option<Show>>` and `db::reset_show_progress(conn, show_id) -> rusqlite::Result<()>` from Task 2.
- Produces: `shows::reset_progress(State<AppState>, Path<i64>) -> Result<StatusCode, StatusCode>` handler, mounted at `POST /api/shows/:id/reset`. Frontend (Task 4) calls this endpoint.

- [ ] **Step 1: Write the failing tests**

In `src/api/shows.rs`, change the test module's router import and `router` function to also mount the new route:

```rust
    use axum::routing::{get, post};
```

```rust
    fn router(state: AppState) -> Router {
        Router::new()
            .route("/api/shows", get(list_shows))
            .route("/api/shows/:id", get(get_show))
            .route("/api/shows/:id/reset", post(reset_progress))
            .with_state(state)
    }
```

Add these two tests to the `#[cfg(test)] mod tests` block (e.g. after `get_show_returns_404_for_unknown_id`):

```rust
    #[tokio::test]
    async fn reset_progress_resets_all_episodes_for_the_show() {
        let state = state_with_one_show_two_episodes();
        let db = state.db.clone();
        let show_id = db::list_shows(&db.lock().unwrap()).unwrap()[0].id;
        let episodes = db::list_episodes(&db.lock().unwrap(), show_id).unwrap();
        {
            let conn = db.lock().unwrap();
            db::upsert_progress(&conn, episodes[0].id, 2700.0, true).unwrap();
            db::upsert_progress(&conn, episodes[1].id, 400.0, false).unwrap();
        }
        let app = router(state);

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(format!("/api/shows/{show_id}/reset"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);

        let conn = db.lock().unwrap();
        for episode in &episodes {
            let progress = db::get_progress(&conn, episode.id).unwrap().unwrap();
            assert!(!progress.watched);
            assert_eq!(progress.position_seconds, 0.0);
        }
    }

    #[tokio::test]
    async fn reset_progress_returns_404_for_unknown_show() {
        let app = router(state_with_one_show_two_episodes());
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/api/shows/999/reset")
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib api::shows::`
Expected: FAIL with a compile error — `reset_progress` is not defined yet.

- [ ] **Step 3: Implement the handler**

Add this to `src/api/shows.rs`, directly after `get_show` (before the `#[cfg(test)]` module):

```rust
pub async fn reset_progress(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let conn = state.db.lock().unwrap();
    db::get_show(&conn, id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    db::reset_show_progress(&conn, id).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}
```

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib api::shows::`
Expected: PASS, including both new tests.

- [ ] **Step 5: Register the route in main.rs**

In `src/main.rs`, add the route next to the existing `/api/shows/:id` route:

```rust
        .route("/api/shows", get(shows::list_shows))
        .route("/api/shows/:id", get(shows::get_show))
        .route("/api/shows/:id/reset", post(shows::reset_progress))
        .route("/api/scan", post(scan_api::trigger_scan))
```

- [ ] **Step 6: Build to confirm the binary compiles**

Run: `cargo build`
Expected: builds with no errors.

- [ ] **Step 7: Commit**

```bash
git add src/api/shows.rs src/main.rs
git commit -m "feat: add POST /api/shows/:id/reset endpoint"
```

---

### Task 4: Frontend "Reset series" button

**Files:**
- Modify: `static/index.html` — wrap the show title in a header row with the new button.
- Modify: `static/style.css` — style the new header row.
- Modify: `static/app.js` — track the current show's name, wire up the button with a confirmation dialog.

**Interfaces:**
- Consumes: `POST /api/shows/:id/reset` from Task 3.
- Produces: nothing consumed by later tasks (this is the last task).

- [ ] **Step 1: Add the button to the show view**

In `static/index.html`, replace:

```html
  <main id="show-view" hidden>
    <button id="back-to-home">&larr; Shows</button>
    <h2 id="show-title"></h2>
    <ul id="episode-list"></ul>
  </main>
```

with:

```html
  <main id="show-view" hidden>
    <button id="back-to-home">&larr; Shows</button>
    <div class="show-header">
      <h2 id="show-title"></h2>
      <button id="reset-series-button">Reset series</button>
    </div>
    <ul id="episode-list"></ul>
  </main>
```

- [ ] **Step 2: Style the header row**

In `static/style.css`, add:

```css
.show-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
}
```

- [ ] **Step 3: Wire up the button in app.js**

In `static/app.js`, change the top-of-file state declarations from:

```js
let currentShowId = null;
let currentEpisodeId = null;
let progressTimer = null;
```

to:

```js
let currentShowId = null;
let currentShowName = null;
let currentEpisodeId = null;
let progressTimer = null;
```

Also add a const for the new button near the other `document.getElementById` consts at the top:

```js
const resetSeriesButton = document.getElementById("reset-series-button");
```

In `loadShow`, set `currentShowName` right after fetching the show (immediately after the `showTitle.textContent = show.name;` line):

```js
async function loadShow(showId) {
  currentShowId = showId;
  const show = await fetch(`/api/shows/${showId}`).then((r) => r.json());
  currentShowName = show.name;
  showTitle.textContent = show.name;
```

Add the click handler near the other bottom-of-file listeners (after the `back-to-show` listener, before `loadHome();`):

```js
resetSeriesButton.addEventListener("click", async () => {
  if (
    !window.confirm(
      `Reset watched progress for all episodes of ${currentShowName}? This cannot be undone.`,
    )
  ) {
    return;
  }
  await fetch(`/api/shows/${currentShowId}/reset`, { method: "POST" });
  loadShow(currentShowId);
});
```

- [ ] **Step 4: Manually verify in the browser**

Run: `cargo run` (or `docker compose up -d` if that's the local workflow), open the app, navigate to a show with at least one watched or in-progress episode, click "Reset series", confirm the dialog, and verify every episode in the list reverts to unwatched with no resume time shown. Also click "Cancel" on the confirmation once and verify nothing changes.

- [ ] **Step 5: Commit**

```bash
git add static/index.html static/style.css static/app.js
git commit -m "feat: add series-wide watched progress reset with confirmation"
```
