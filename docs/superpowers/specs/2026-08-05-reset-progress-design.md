# Reset watched progress — design

## Problem

Users want to rewatch an episode or an entire series from the start, but there's
currently no way to clear recorded progress. The existing "Mark unwatched" button
flips the `watched` flag but leaves `position_seconds` untouched, so playback
resumes from wherever it left off instead of starting over.

## Episode-level reset

Reuse the existing per-episode watched/unwatched button and `POST
/api/episodes/:id/watched` endpoint — no new UI element.

Change `db::set_watched` so it always sets `position_seconds = 0`, for both
`watched = true` and `watched = false`, instead of only zeroing position when
inserting a brand-new progress row (today it preserves position on update).

This only affects the manual toggle path. Normal playback progress tracking goes
through the separate `update_progress` handler (`POST
/api/episodes/:id/progress`), which is unchanged: it still records the real
`position_seconds` during playback and derives `watched` from proximity to the
episode's duration. So an episode that finishes naturally still has its real
end-of-episode timestamp recorded by `update_progress`; it's only when a user
manually clicks the watched/unwatched button afterward that position snaps to 0.
The two paths don't conflict.

Net effect: clicking "Mark unwatched" on a previously-watched episode both
unwatches it and resets its resume position to the start — this is the
per-episode reset.

## Series-level reset

New "Reset series" button on the show page, next to the show title, guarded by a
confirmation dialog.

### Backend

- `db::reset_show_progress(conn: &Connection, show_id: i64) -> rusqlite::Result<()>`

  ```sql
  UPDATE progress SET watched = 0, position_seconds = 0, updated_at = datetime('now')
  WHERE episode_id IN (SELECT id FROM episodes WHERE show_id = ?1)
  ```

  Episodes with no progress row need no change — absence already means
  unwatched with position 0.

- New handler `shows::reset_progress(State, Path(show_id)) -> Result<StatusCode,
  StatusCode>`: verify the show exists (404 if not, mirroring `get_show`), call
  `reset_show_progress`, return `204 No Content`.
- New route: `POST /api/shows/:id/reset`.

### Frontend

- Add a "Reset series" button next to `<h2 id="show-title">` in the show-view
  header (`static/index.html`).
- On click: `window.confirm("Reset watched progress for all episodes of
  {show.name}? This cannot be undone.")`. If confirmed, `POST
  /api/shows/:id/reset`, then call `loadShow(showId)` to refresh the episode
  list.
- Uses the browser's native `confirm()` — consistent with this app's plain-DOM,
  no-build-step, no-framework style; no custom modal component needed.

## Testing

- `db.rs`: rename/update the existing `set_watched_preserves_position_seconds`
  test to assert the new reset-to-0 behavior on both watched and unwatched
  transitions.
- `db.rs`: new test for `reset_show_progress` — a show with multiple episodes in
  varying watched/position states, plus an episode belonging to a *different*
  show, asserting only the target show's progress rows are reset.
- `shows.rs`: new API tests for the `POST /api/shows/:id/reset` route — resets
  all episodes of the target show, leaves other shows' progress untouched,
  returns 404 for an unknown show id.
