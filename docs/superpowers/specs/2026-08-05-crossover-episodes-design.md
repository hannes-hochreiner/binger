# Accommodating cross-over episodes — design spec

Date: 2026-08-05

## Problem

Cross-over episodes (e.g. an NCIS episode that continues in NCIS Hawai'i
and NCIS LA) are stored on disk as multiple `.partN.m4v` files sharing one
`season`/`episode` slot within a show's directory, with parts belonging to
other shows brought in via symlink:

```
NCIS.S20.E10.part1.m4v
NCIS.S20.E10.part2.m4v -> ../NCIS Hawai'i/NCIS Hawai'i.S02.E10.part2.m4v
NCIS.S20.E10.part3.m4v -> ../NCIS LA/NCIS LA.S14.E10.part3.m4v
```

`filename.rs` already recognizes and strips the `.partN` suffix, but
**discards the part number** — every part parses to the identical
`(season, episode)` pair. Because `episodes` has
`UNIQUE(show_id, season, episode)` with an upsert-on-conflict, scanning a
show directory containing 3 parts causes each part to overwrite the
previous one in the database. Only the alphabetically-last part
(`part3`) survives per show; `part1` and `part2` become permanently
unreachable from that show's episode list, even though the files exist
and are scannable.

## Approach

Treat each part as its own fully independent episode row — exactly like a
regular episode — distinguished by a new `part` number. Every other
mechanism (exclude, watched, progress, streaming, autoplay-on-`ended`)
already operates per-row and needs no changes: once parts sort correctly
next to each other, the existing `player.onended → playNextEpisode()`
flow chains through them for free, the same way it already chains from
one episode to the next.

This was chosen over two alternatives: (a) collapsing all parts into one
UI-visible episode with a hand-built "play part 2 of 3 next" scheduler —
more machinery for the same end-user result, since the existing sort +
autoplay path already produces it; and (b) a minimal fix that stops parts
from overwriting each other but leaves them unordered/unlabeled —
rejected because it would still require the user to notice and manually
sequence 3 identically-labeled rows.

### `filename.rs` — capture the part number

Extend the regex to capture the digits after `part` instead of discarding
them, defaulting to `1` when the suffix is absent (so an ordinary episode
is indistinguishable from "part 1"):

```
^(?:.*\.)?[Ss](\d{2})\.[Ee](\d{2})(?:\.part(\d+))?\.m4v$
```

`ParsedEpisode` gains `part: i64`.

### `db.rs` — schema change and migration

- Add `part INTEGER NOT NULL DEFAULT 1` to `episodes`.
- Change `UNIQUE(show_id, season, episode)` to
  `UNIQUE(show_id, season, episode, part)`.
- SQLite cannot alter a `UNIQUE` constraint in place. `migrate()` needs an
  explicit one-time step for databases created before this change:
  1. Inspect `episodes` via `PRAGMA table_info(episodes)`; if no `part`
     column exists, the old schema is present.
  2. Create `episodes_new` with the new schema (`part` column, new
     `UNIQUE`).
  3. `INSERT INTO episodes_new (id, show_id, season, episode, part,
     title, file_path, duration_seconds, excluded) SELECT id, show_id,
     season, episode, 1, title, file_path, duration_seconds, excluded
     FROM episodes` — explicit `id` column preserves existing ids, which
     `progress.episode_id` depends on.
  4. Drop `episodes`, rename `episodes_new` to `episodes`.
  5. Recreate the `season, episode` and any other indexes if present
     (none currently defined beyond the table constraints).
- A brand-new database just gets the new schema directly via the existing
  `CREATE TABLE IF NOT EXISTS` path — no migration branch needed there.
- `upsert_episode` and `get_episode_title` take a `part: i64` parameter.
- `get_episode_title` continues to match on `(show_id, season, episode)`
  **ignoring** `part` (`ORDER BY part LIMIT 1` or equivalent) — any
  existing part's title counts as "already titled." This ensures a
  cross-over event triggers exactly one TMDB lookup, whose result is
  reused for all its parts, rather than one redundant lookup per part
  (TMDB has a single episode entry per season/episode for a given show,
  so all parts would get an identical title anyway).

### `scan.rs` — thread `part` through

Pass `parsed.part` to `get_episode_title` and `upsert_episode`. No change
to directory walking: symlinks already resolve transparently through
`Path::is_file()` and the ffprobe duration probe, so a symlinked
cross-show part scans exactly like a local file.

**Self-healing on first rescan:** an existing (pre-fix) database holds one
stale row per cross-over slot — whichever part scanned last
alphabetically "won." After migration that row defaults to `part = 1`.
The next rescan corrects it automatically: upserting the real `part1`
file overwrites that stale row's `file_path`/title/duration to match
`part1` (same `(show_id, season, episode, part=1)` key), while `part2`
and `part3` insert as new rows. No manual data fixup is required — one
rescan after deploy is sufficient to reach a fully correct state.

### `next_up.rs` — sort key includes `part`

`resolve_next_up`'s `min_by_key` becomes `(season, episode, part)`. This
is what makes cross-part autoplay work: once part1 is watched, the next
unwatched, non-excluded row in order *is* part2, so the existing
`onended → playNextEpisode()` flow (`static/app.js`) already advances
through all parts before moving to the next episode. `db::list_episodes`'s
`ORDER BY` gets the same `part` addition.

### API + frontend — label as "(part N)"

- `EpisodeJson` and `NextUpJson` (`src/api/shows.rs`) gain a `part: i64`
  field, passed straight through from the `Episode`/`NextUp` structs — no
  extra computation.
- `static/app.js`: wherever an episode label is built (`main.textContent`
  in `loadShow`, the next-up button text in `loadHome`, `playerTitle` in
  `loadPlayer`), append ` (part ${part})` only when `part > 1`. Ordinary
  episodes (`part` defaults to 1) render exactly as today, e.g.
  `"S20E10 - Blood Brothers"`; a cross-over part renders
  `"S20E10 - Blood Brothers (part 2)"`.

A total-parts count (e.g. "part 2/3") was considered and rejected: it
would require grouping a show's episodes by `(season, episode)` and
counting siblings, adding complexity for a number that's derived purely
from what happens to be on disk at scan time — not an independently
verified fact. Showing just the part number avoids implying a precision
that doesn't exist.

## What deliberately doesn't change

Exclude, watched, progress/resume-position, and the
`/media/episodes/:id` stream endpoint continue to operate on individual
episode rows exactly as today. A user can exclude or independently mark
"watched" on just `part2` if they want — a natural consequence of
treating parts as ordinary episode rows, not a special case that needed
building.

## Tests

- `filename.rs`: parsing `NCIS.S20.E10.part2.m4v` yields `part: 2`;
  parsing a plain `NCIS.S20.E08.m4v` yields `part: 1`.
- `db.rs`: two episodes with the same `(show_id, season, episode)` but
  different `part` can both be upserted and coexist; a migration test
  seeding the old pre-`part` schema and running `migrate()` twice
  (idempotency) ends up with matching `id`s, a `part` column defaulting
  existing rows to `1`, and the new `UNIQUE(show_id, season, episode,
  part)` constraint enforced.
- `scan.rs`: scanning a directory with `part1`/`part2`/`part3` files for
  the same season/episode upserts 3 distinct episodes, not 1; a rescan
  stays idempotent (3 episodes, not 6).
- `next_up.rs`: `resolve_next_up` returns `part1` before `part2` before
  `part3` when all are unwatched; after `part1` is marked watched, it
  returns `part2`.
- `src/api/shows.rs`: `EpisodeJson`/`NextUpJson` serialize the `part`
  field.
- Frontend label logic has no test harness (vanilla JS, no build step) —
  verified manually, consistent with prior UI-only changes in this repo.

## Non-goals

- No merging of parts into a single UI-visible row or single
  watched/progress state.
- No total-parts count in the label.
- No special handling for symlinked vs. local part files — they scan
  identically.
- No change to TMDB lookup logic beyond making the "already titled"
  check part-agnostic.
