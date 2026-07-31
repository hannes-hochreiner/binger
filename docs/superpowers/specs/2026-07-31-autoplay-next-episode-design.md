# Autoplay next episode — design spec

Date: 2026-07-31

## Problem

Today, when an episode finishes playing, `player.onended`
(`static/app.js`) saves progress (marking the episode watched) and reveals
a "Play next" button that the user must click to advance. For binge
watching, this manual click is friction the app is meant to remove — the
whole point of the app is an uninterrupted watch flow.

## Approach

Make `player.onended` advance automatically instead of waiting for a
click. No countdown, no cancel window, no persisted preference — autoplay
is unconditional, matching "just keep playing."

### Frontend (`static/app.js`)

- In `player.onended`, after `await saveProgress(true)`, call
  `playNextEpisode()` directly instead of unhiding `playNextButton`.
- `playNextEpisode()` is unchanged: it re-fetches the show, finds the
  first non-excluded, unwatched episode via
  `show.episodes.find((e) => !e.excluded && !e.watched)`, and either
  `loadPlayer()`s it or, if none remains, falls back to `loadShow()`
  (episode list view) — i.e. reaching the end of a show still lands the
  user back on the list rather than looping or erroring.
- Remove `playNextButton` entirely: the element, its `getElementById`
  reference, the `playNextButton.hidden = true` reset in `loadPlayer()`,
  the `playNextButton.hidden = false` in `onended`, and its click
  listener (`playNextButton.addEventListener("click", playNextEpisode)`).
  Remove the corresponding button markup from `static/index.html` and any
  button-only styling in `static/style.css` if present.

### Backend

No changes. This is purely a frontend control-flow change; the
`/api/episodes/:id/progress` and `next_up` logic that decide what's
"next" and what counts as "watched" are unchanged.

### Error handling

Unchanged from today's manual flow: if `saveProgress` or the show fetch
inside `playNextEpisode` rejects, the failure is silent (same as the
existing button-click path) — no new failure modes are introduced by
making the call automatic instead of click-triggered.

## Tests

`static/app.js` has no existing test harness (frontend logic is
untested; only the Rust backend has `cargo test` coverage). No test
framework will be introduced for this change — verify manually by
watching an episode to its end in the running app and confirming the
next episode starts without interaction, and that finishing the last
episode of a show returns to the episode list.

## Non-goals

- No countdown/cancel overlay.
- No user-facing toggle to disable autoplay.
- No change to `resolve_next_up`, watched-detection thresholds, or any
  API endpoint.
