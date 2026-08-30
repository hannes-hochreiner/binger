# Design backlog

Non-urgent design/robustness observations from a 2026-08-05 design review of the
whole codebase. Nothing here is broken today — these are follow-ups to
consider, not bugs to fix immediately.

## Robustness

- **Scan panics instead of failing gracefully.** `scan_tv_root` (`src/scan.rs`)
  and its `db.rs` helpers use `.expect()` throughout. A bad file, permission
  error, or DB hiccup mid-scan panics the whole process — taking down every
  active stream, not just the scan request. `Restart = "on-failure"` recovers
  the service, but it's a rough way to degrade. This was already flagged and
  deliberately deferred during initial implementation (see
  `.superpowers/sdd/progress.md`, Task 8/9/10 notes and the final-review
  item on mutex-poisoning) — repeating it here so it isn't lost.
- **No logging.** Only a startup `println!` exists. TMDB failures, ffprobe
  errors, scan failures, DB errors — none of it is visible in `journalctl`.
  A thin `tracing` layer on the handlers would help the next time playback
  misbehaves.
- **`/api/scan` blocks on the DB mutex for its full duration**, including
  every synchronous `ffprobe` spawn and TMDB call. Already known (final
  whole-branch review, item 2) and deferred as a rare/manual operation at
  household scale. Would matter more if the library grows a lot.

## Data/query efficiency

- **N+1 progress queries.** `progress_map` in `src/api/shows.rs` calls
  `db::get_progress` once per episode in a loop for `list_shows`/`get_show`.
  A single `SELECT ... WHERE episode_id IN (...)` would be simpler and
  cheaper. Irrelevant at household scale; cheap to fix opportunistically.

## Frontend/UX

- **Full re-render after every toggle.** `loadShow`/`loadHome` in
  `static/app.js` re-fetch and fully rebuild the list after every
  exclude/watched toggle — fine for small lists, but causes flicker and
  scroll-reset on a show with many episodes.
- **No error surfacing in the UI.** A failed `fetch` (DB lock, network blip)
  fails silently — no toast/banner. Confusing to debug from the couch.
- ~~**No show artwork / unstyled lists.**~~ Done (2026-08-30): show posters,
  season covers, and episode stills are pulled from TMDB during scan, cached
  on disk under the state dir, and served at `/artwork/...`; the home view is
  now a poster grid and the show view groups episodes into season sections
  with covers/descriptions.

## Explicitly not backlog items (deliberate, documented tradeoffs)

- No auth / single shared progress state — matches the stated household/LAN
  trust model (`docs/superpowers/specs/2026-07-24-binger-design.md`).
- Native `<video>` controls, no custom player chrome — stated non-goal in the
  same design doc.
