# Play next episode directly from home — design spec

Date: 2026-07-31

## Problem

The home page (`loadHome` in `static/app.js`) lists each show with its
next-up episode label (e.g. "Breaking Bad — S01E02"). Clicking the row
navigates to the show page (`loadShow`), where the user must find and click
the same episode again to start playback. There is no way to jump straight
into playing the next-up episode from the home page.

## API

Add a `title` field to `NextUpJson` (`src/api/shows.rs`). `resolve_next_up`
already identifies the next-up episode by id/season/episode from the
show's `episodes` list; `list_shows` gains a lookup of that episode's
`title` from the same `episodes` slice it already has in scope, so no new
DB query is needed:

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

This is the only backend change. No new endpoints.

## Frontend (`static/app.js`)

In `loadHome()`, each `<li>` currently has one clickable region (the whole
row, via `li.textContent` + a click listener that calls `loadShow`). Change
to:

- Keep the row text as a separate element whose click still calls
  `loadShow(show.id)` (unchanged behavior — navigates to the show page).
- When `show.next_up` is present, append a play button labeled
  `▶ S${pad(season)}E${pad(episode)}` (e.g. `▶ S01E02`). Omit the button
  entirely when `show.next_up` is `null` ("all watched").
- The button's click handler:
  - `event.stopPropagation()` (so it doesn't also trigger the row's
    navigate-to-show click), matching the existing exclude/watched button
    pattern in `loadShow`.
  - Sets `currentShowId = show.id` — required so the player's back button
    and `playNextEpisode()` (both keyed off `currentShowId`) work correctly
    even though `loadShow` was never called.
  - Builds an episode-shaped object from `show.next_up`: `{ id:
    episode_id, season, episode, title, position_seconds }`.
  - Calls the existing `loadPlayer(episode)` directly, skipping
    `loadShow`/`showView` entirely.

No changes to `loadPlayer`, `playNextEpisode`, or the back-button handlers —
they already operate purely off `currentShowId` and the episode object
passed to `loadPlayer`, both of which are set correctly by the new path.

## Data flow

```
home list → click "▶ S01E02" → stopPropagation
  → currentShowId = show.id
  → loadPlayer({id, season, episode, title, position_seconds})
  → showOnly(playerView); player.play()
```

Back button (`← Episodes`) behavior is unchanged: it calls
`loadShow(currentShowId)`, which now correctly resolves to the show whose
episode was just played, per the earlier decision that back navigation
should always land on the episode list of the show currently playing.

## Tests

- `src/api/shows.rs`: extend `list_shows_includes_next_up` (or add a new
  test) to assert `json[0]["next_up"]["title"]` equals the expected episode
  title.
- No frontend test harness exists in this repo (vanilla JS, no build
  step/test runner) — verified manually, consistent with prior UI-only
  changes in this codebase.

## Non-goals

- No change to `resolve_next_up`'s selection logic.
- No change to the show page's own episode-row play behavior.
- No keyboard/accessibility affordances beyond what the existing
  exclude/watched buttons already have (none — out of scope here).
