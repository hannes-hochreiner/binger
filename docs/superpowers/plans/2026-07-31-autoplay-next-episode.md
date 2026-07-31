# Autoplay Next Episode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** When an episode finishes playing, automatically start the next unwatched, non-excluded episode instead of requiring a manual "Play next" button click.

**Architecture:** Pure frontend change in `static/app.js`. `player.onended` currently saves progress then reveals a "Play next" button; it will instead call the existing `playNextEpisode()` function directly. The "Play next" button becomes dead code and is removed from `static/app.js` and `static/index.html`. No backend, API, or database changes.

**Tech Stack:** Vanilla JS (ES modules, no build step), served as a static file by the existing axum server.

## Global Constraints

- No countdown/cancel UI — autoplay is unconditional and immediate (per spec).
- No persisted user preference to disable autoplay (per spec).
- No backend/API changes — `resolve_next_up`, `update_progress`, and all endpoints are untouched (per spec).
- No JS test framework introduced — `static/app.js` has no existing test harness; verification is manual, by running the app (per spec).

---

### Task 1: Autoplay on episode end and remove the manual "Play next" button

**Files:**
- Modify: `static/app.js:9-15` (element lookups), `static/app.js:89-115` (`loadPlayer`), `static/app.js:156` (button listener registration)
- Modify: `static/index.html:28` (remove button markup)
- Test: none (manual verification only — see Step 4)

**Interfaces:**
- Consumes: existing `playNextEpisode()` (`static/app.js:126-134`) and `saveProgress()` (`static/app.js:117-124`) — both unchanged, called with their current signatures (`playNextEpisode()` takes no args; `saveProgress(true)` marks the episode ended/watched).
- Produces: nothing new — this is the last task in the plan. No other code depends on the removed `playNextButton` symbol after this task.

- [ ] **Step 1: Remove the button element and its references in `static/app.js`**

  Remove the element lookup at the top of the file:

  ```js
  const playNextButton = document.getElementById("play-next-button");
  ```

  In `loadPlayer(episode)`, remove this line (currently resets the button to hidden at the start of every playback):

  ```js
  playNextButton.hidden = true;
  ```

  Change `player.onended` from:

  ```js
  player.onended = async () => {
    await saveProgress(true);
    playNextButton.hidden = false;
  };
  ```

  to:

  ```js
  player.onended = async () => {
    await saveProgress(true);
    playNextEpisode();
  };
  ```

  Remove the button's click-listener registration near the bottom of the file:

  ```js
  playNextButton.addEventListener("click", playNextEpisode);
  ```

  `playNextEpisode()` itself (`static/app.js:126-134`) is unchanged — it already re-fetches the show, finds the first non-excluded/unwatched episode via `show.episodes.find((e) => !e.excluded && !e.watched)`, and either `loadPlayer()`s it or falls back to `loadShow(currentShowId)` when none remains.

- [ ] **Step 2: Remove the button markup from `static/index.html`**

  Delete this line from the `#player-view` `<main>` block:

  ```html
  <button id="play-next-button" hidden>Play next episode</button>
  ```

  `static/style.css` has no rule targeting `#play-next-button` or a class specific to it — confirm with `grep -n "play-next" static/style.css` (expect no output) and leave the stylesheet untouched.

- [ ] **Step 3: Grep for any remaining references**

  Run: `grep -rn "play-next\|playNextButton" static/`

  Expected: no matches (only `playNextEpisode`, the function name, may still appear — that's expected and correct, it's not being removed).

- [ ] **Step 4: Manual verification**

  Start the server (adjust env vars to a local TV library path and a scratch DB file):

  ```bash
  BINGER_TV_ROOT=/path/to/tv BINGER_DB_PATH=/tmp/binger-test.db cargo run
  ```

  In a browser, open `http://localhost:8097`, trigger a rescan, open a show with at least two unwatched episodes, and start playback of the first one. Either let it play to the end or seek near the end (within 30s of duration, per `WATCHED_THRESHOLD_SECONDS` in `src/api/episodes.rs`) and let it finish naturally.

  Confirm:
  - The next episode starts playing automatically with no click required.
  - No "Play next episode" button ever appears.
  - Repeating this on the last unwatched episode of the show returns to the episode list (`show-view`) instead of erroring or looping.

- [ ] **Step 5: Commit**

  ```bash
  git add static/app.js static/index.html
  git commit -m "feat: autoplay next episode when playback ends"
  ```
