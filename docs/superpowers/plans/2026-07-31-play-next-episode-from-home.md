# Play Next Episode From Home Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let a user start playback of a show's next-up episode directly from the home page, without first navigating to the show page.

**Architecture:** Backend adds a `title` field to `NextUpJson` (`src/api/shows.rs`) so the frontend has everything needed to build a player-ready episode object without an extra fetch. Frontend (`static/app.js`) splits each home-page row into a clickable show-name span (unchanged: navigates to the show page) plus a new play button that sets `currentShowId` and calls the existing `loadPlayer()` directly, skipping `loadShow`. No changes to `loadPlayer`, `playNextEpisode`, or back-button handlers — they already operate off `currentShowId` and the passed episode object.

**Tech Stack:** Rust/axum backend, vanilla JS frontend (ES modules, no build step).

## Global Constraints

- No new endpoints — reuse `GET /api/shows`, extended with one field (per spec).
- Play button is hidden entirely (not shown disabled) when a show has no `next_up` (per spec).
- Back button (`← Episodes`) must return to the episode list of the show currently playing, regardless of whether the player was reached via the show page or directly from home (per spec).
- No JS test framework introduced — `static/app.js` has no existing test harness; verification is manual (per spec, matching prior UI-only changes in this codebase).

---

### Task 1: Add `title` to `NextUpJson`

**Files:**
- Modify: `src/api/shows.rs:13-19` (`NextUpJson` struct), `src/api/shows.rs:59-81` (`list_shows`)
- Test: `src/api/shows.rs` (extend `list_shows_includes_next_up`, in the `#[cfg(test)]` module at the bottom of the same file)

**Interfaces:**
- Consumes: `Episode.title: String` (`src/models.rs:14`) — already in scope inside `list_shows` via the `episodes` local variable.
- Produces: `NextUpJson.title: String` — Task 2 consumes this field verbatim as the `title` of the episode object it passes to `loadPlayer()`.

- [ ] **Step 1: Extend the existing test to assert the new field**

  In `src/api/shows.rs`, inside `mod tests`, change `list_shows_includes_next_up`:

  ```rust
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
      assert_eq!(json[0]["next_up"]["title"], "Pilot");
  }
  ```

  (Only the final `assert_eq!` line is new. `state_with_one_show_two_episodes()` already creates episode S01E01 titled `"Pilot"` — see `src/api/shows.rs:129-139`.)

- [ ] **Step 2: Run the test to verify it fails**

  Run: `cargo test list_shows_includes_next_up`
  Expected: FAIL — `json[0]["next_up"]["title"]` is `Value::Null` (field doesn't exist yet), which does not equal the string `"Pilot"`.

- [ ] **Step 3: Add the field to `NextUpJson`**

  In `src/api/shows.rs`, change:

  ```rust
  #[derive(Serialize)]
  pub struct NextUpJson {
      pub episode_id: i64,
      pub season: i64,
      pub episode: i64,
      pub position_seconds: f64,
  }
  ```

  to:

  ```rust
  #[derive(Serialize)]
  pub struct NextUpJson {
      pub episode_id: i64,
      pub season: i64,
      pub episode: i64,
      pub title: String,
      pub position_seconds: f64,
  }
  ```

- [ ] **Step 4: Populate `title` in `list_shows`**

  In `src/api/shows.rs`, change the `next_up` construction inside `list_shows`:

  ```rust
  let next_up = resolve_next_up(&episodes, &progress).map(|n| NextUpJson {
      episode_id: n.episode_id,
      season: n.season,
      episode: n.episode,
      position_seconds: n.position_seconds,
  });
  ```

  to:

  ```rust
  let next_up = resolve_next_up(&episodes, &progress).map(|n| {
      let title = episodes
          .iter()
          .find(|e| e.id == n.episode_id)
          .map(|e| e.title.clone())
          .unwrap();
      NextUpJson {
          episode_id: n.episode_id,
          season: n.season,
          episode: n.episode,
          title,
          position_seconds: n.position_seconds,
      }
  });
  ```

  (`n.episode_id` always comes from an entry already present in `episodes` — `resolve_next_up` picks it via `.min_by_key` over that same slice — so `.unwrap()` here can't panic in practice.)

- [ ] **Step 5: Run the test to verify it passes**

  Run: `cargo test list_shows_includes_next_up`
  Expected: PASS

- [ ] **Step 6: Run the full test suite**

  Run: `cargo test`
  Expected: all tests PASS (no other code reads `NextUpJson` by positional/tuple construction, so no other call sites should break).

- [ ] **Step 7: Commit**

  ```bash
  git add src/api/shows.rs
  git commit -m "feat: include episode title in next_up API response"
  ```

---

### Task 2: Add a direct-play button to the home page

**Files:**
- Modify: `static/app.js:22-35` (`loadHome`)
- Test: none (manual verification only — see Step 3)

**Interfaces:**
- Consumes: `NextUpJson.title` from Task 1 (JSON field `next_up.title`); existing `loadPlayer(episode)` (`static/app.js:88-113`, expects `{id, season, episode, title, position_seconds}`); existing `pad(n)` (`static/app.js:134-136`); existing module-level `currentShowId` variable (`static/app.js:12`).
- Produces: nothing new — this is the last task in the plan.

- [ ] **Step 1: Split the row into a navigable text span and a play button**

  In `static/app.js`, replace the body of the `for (const show of shows)` loop in `loadHome()`:

  ```js
  for (const show of shows) {
    const li = document.createElement("li");
    const label = show.next_up
      ? `S${pad(show.next_up.season)}E${pad(show.next_up.episode)}`
      : "all watched";
    li.textContent = `${show.name} — ${label}`;
    li.addEventListener("click", () => loadShow(show.id));
    showList.appendChild(li);
  }
  ```

  with:

  ```js
  for (const show of shows) {
    const li = document.createElement("li");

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

    showList.appendChild(li);
  }
  ```

- [ ] **Step 2: Grep to confirm no leftover references to the old whole-row click pattern**

  Run: `grep -n "li.textContent\|li.addEventListener" static/app.js`
  Expected: no matches inside `loadHome` (the `episodeList` loop in `loadShow` uses its own unrelated `li`/`main` pattern and is untouched — confirm any matches shown are from `loadShow`, not `loadHome`).

- [ ] **Step 3: Manual verification**

  Start the server (adjust env vars to a local TV library path and a scratch DB file):

  ```bash
  BINGER_TV_ROOT=/path/to/tv BINGER_DB_PATH=/tmp/binger-test.db cargo run
  ```

  In a browser, open `http://localhost:8097`, trigger a rescan, and on the home page confirm:
  - A show with an unwatched episode shows both its row text (`Show Name — S01E02`) and a separate `▶ S01E02` button.
  - Clicking the row text (not the button) navigates to the show page, unchanged from before.
  - Clicking the `▶ S01E02` button starts playback immediately, showing the player view with the correct episode title in the header, without visiting the show page.
  - If the episode had a saved resume position, playback starts from that position (same as playing it from the show page).
  - Clicking `← Episodes` from that player view returns to the episode list of the show just played (not the home page).
  - A show that is "all watched" shows no play button, only the `all watched` row text.

- [ ] **Step 4: Commit**

  ```bash
  git add static/app.js
  git commit -m "feat: play next episode directly from home page"
  ```
