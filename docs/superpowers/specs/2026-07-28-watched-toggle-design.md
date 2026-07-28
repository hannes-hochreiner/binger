# Manual watched toggle — design spec

Date: 2026-07-28

## Problem

`progress.watched` is currently only ever set implicitly, by
`update_progress` when playback reaches near the end of an episode (or
`ended` is signalled by the player). There is no way to manually flag an
episode as watched or unwatched, e.g. to skip an episode that was watched
outside the app, or to re-flag an episode as unwatched to have it show up in
`next_up`/the resume flow again.

This mirrors the existing manual `excluded` toggle
(`src/api/episodes.rs::set_excluded`, `db::set_excluded`,
`static/app.js`'s Include/Exclude button) but for the `watched` flag on
`progress` instead of the `excluded` flag on `episodes`.

## API

New endpoint:

```
POST /api/episodes/:id/watched
Body: {"watched": bool}
204 No Content on success
500 on DB error
```

No existence check on the episode id (same as `set_excluded` today — it
doesn't 404 for unknown ids either, it just silently no-ops/updates zero
rows).

## DB layer

New function `db::set_watched(conn, episode_id: i64, watched: bool)`:

- If a `progress` row exists for the episode, update `watched` only, leaving
  `position_seconds` and `updated_at` as they are apart from bumping
  `updated_at`.
- If no row exists, insert one with `position_seconds = 0`.

Implemented as an `INSERT ... ON CONFLICT(episode_id) DO UPDATE SET
watched = excluded.watched, updated_at = excluded.updated_at`, following the
same shape as `upsert_progress` but omitting `position_seconds` from the
`DO UPDATE SET` clause so it's preserved.

Toggling watched off does **not** reset `position_seconds`. This matches
existing behavior: a naturally-watched episode already keeps its near-end
position alongside `watched = true` (the UI already hides the resume hint
whenever `watched` is true, regardless of position). No new resume-position
semantics are introduced by this feature.

## Route registration

Add to `main.rs` next to the existing exclude route:

```
.route("/api/episodes/:id/watched", post(episodes::set_watched))
```

## Frontend (`static/app.js`)

Add a second button per episode row, next to the existing Include/Exclude
button:

- Label: "Mark watched" when `episode.watched` is false, "Mark unwatched"
  when true (same toggle-label pattern as the Include/Exclude button).
- On click: `stopPropagation`, POST to `/api/episodes/:id/watched` with the
  flipped value, then `loadShow(showId)` to refresh the list — identical
  pattern to the exclude button's click handler.

No other UI changes. `resolve_next_up` already reads `progress.watched`
directly, so no changes needed there.

## Tests

- `src/db.rs`: `set_watched_toggles_flag_and_creates_progress_row_if_missing`
  — toggle watched on an episode with no prior progress row (asserts a row
  is created with `position_seconds == 0.0`), then toggle it off again and
  assert `position_seconds` is unaffected when toggled on/off after a
  progress row already exists with a nonzero position.
- `src/api/episodes.rs`: `set_watched_persists_the_flag` — handler-level
  test asserting `204` and that `db::get_progress` reflects the new value,
  matching the shape of `set_excluded_persists_the_flag`.

## Non-goals

- No change to how `update_progress`'s automatic watched-detection works.
- No confirmation/undo UI — toggling is a single click, same as exclude.