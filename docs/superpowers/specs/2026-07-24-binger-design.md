# binger — design spec

Date: 2026-07-24

## Problem

Jellyfin (running on `charon`) terminates TV episodes early and/or skips back
and forth during playback. The same `.m4v` files (HandBrake output) play fine
when opened directly in the browser via Dolphin's `fish://` mount. Rather than
debug Jellyfin further, build a small, purpose-built system for watching the
existing TV show library: browse shows, play episodes directly in the
browser, skip episodes that shouldn't be part of the normal watch flow (e.g.
recaps/bonus content), and remember where playback left off.

Movies are explicitly out of scope for v1 — a movie is a single file with no
season/episode/exclude/resume-position complexity, and can still be watched
directly via Dolphin/fish in the meantime.

## Constraints / non-goals

- Household-shared use (e.g. Hannes + Marcela), but **no per-user state** —
  everyone watches together, so there is exactly one progress/exclude state
  per show, not one per person. This also means **no auth/login** — the app
  is reachable on the home network only, same trust model as SSH/fish access
  today.
- No offline/local-first requirement — all state lives on the server; there
  is no need to view or edit anything while disconnected from the home
  network.
- Client is a laptop/desktop browser only — no smart TV / streaming box
  target for v1.

## Architecture

A single self-contained Rust service (`axum`) is responsible for:

- serving the JSON API,
- serving the frontend's static files (vanilla JS, no build step — same
  pattern as `travel-manager`/`sumptureg-ce`),
- streaming the video files themselves, via `tower-http`'s `ServeDir`/
  `ServeFile`, which handles HTTP `Range` requests (required for seeking)
  out of the box.

`nginx` on `charon` reverse-proxies a new subdomain to this service, the same
way it already proxies `cinito.home.hochreiner.net` to Jellyfin
(`proxyPass http://localhost:<port>`).

This was chosen over splitting video serving out to an `nginx` location block
pointing directly at the TV directory: at household scale (a handful of
concurrent streams at most) there's no performance reason to split, and one
process is simpler to deploy, restart, and back up than two components that
both need to agree on filesystem paths.

## Data model (SQLite)

```
shows        (id, name, dir_path)
episodes     (id, show_id, season, episode, title,
              file_path, duration_seconds, excluded bool)
progress     (episode_id PK, position_seconds, watched bool, updated_at)
```

- `shows`/`episodes` are populated by a **scan**: the TV root is walked, one
  subfolder = one show (the "show folder, flat episode files" layout
  currently in use — no season subfolders). Filenames are matched against a
  pattern like `S(\d\d)E(\d\d)\s*-\s*(.*)\.m4v` for season/episode/title.
- `duration_seconds` is filled in during scan by probing the file (e.g. via
  `ffprobe`) — needed so the player/UI can compute resume position and
  "near the end" for auto-marking watched.
- `excluded` is global/shared per episode, not per viewer — excluding a
  recap episode removes it from the "next up" flow for everyone. Excluded
  episodes are **not removed from the episode list** — they stay visible,
  visually greyed out, with the same toggle control used to exclude them, so
  re-including one doesn't require a separate UI.
- `watched` is derived, not manually set: the player POSTs
  `position_seconds` roughly every 10s during playback; when position
  crosses `duration - 30s` (or `ended` fires), `watched` flips to true.
- "Next up" for a show = the lowest `(season, episode)` among non-excluded
  episodes where `watched = false`.

## API

```
GET  /api/shows                       -> [{id, name, next_up: {episode, position_seconds} | null}]
GET  /api/shows/:id                   -> show + all episodes (season, episode, title, watched, excluded, position)
POST /api/scan                        -> re-walks the TV root, upserts shows/episodes, probes duration for new files
POST /api/episodes/:id/exclude        -> {excluded: bool}
POST /api/episodes/:id/progress       -> {position_seconds}  (called ~every 10s while playing; flips watched near the end)
GET  /media/episodes/:id              -> streams the file itself (Range-aware, via tower-http)
```

No authentication on any of the above — reachable only on the home network.

## Key flows

- **Browse**: home page lists shows, each with a "next up" chip (season/
  episode + resume time if partially watched, or "not started"/"all
  watched"). Clicking a show lists all its episodes.
- **Show detail**: flat list ordered by (season, episode); each row shows a
  watched checkmark, resume time if partially watched, and an exclude
  toggle. Excluded rows are greyed out but stay in place and remain
  clickable to un-exclude. Clicking a non-excluded row opens the player.
- **Play**: `<video src="/media/episodes/:id">`; on load, seeks to the saved
  `position_seconds`; `timeupdate` is throttled to POST progress every
  ~10s; reaching the end (or crossing `duration - 30s`) marks the episode
  watched and, if a non-excluded next episode exists, offers a "play next"
  button. Native browser video controls are used — no custom player chrome.
- **Exclude**: toggling only flips `excluded`; it does not touch `progress`,
  so un-excluding an episode later doesn't lose any position already saved
  against it.
- **Rescan**: manual button in the UI — new episodes only appear after
  ripping a new season with HandBrake, so there's no need for filesystem
  watching.

## Frontend

Vanilla JS, no build step, served as static files by the same Rust service —
matching the `travel-manager`/`sumptureg-ce` pattern. Three views (home, show
detail, player); no routing library needed given the small surface area.

## Deployment

New NixOS module following the existing pattern: `hochreiner.services.binger`
with `enable`, a `tv_root` path, and a port. An `nginx.virtualHosts` entry is
added on `charon` for a new subdomain, mirroring the existing
`cinito.home.hochreiner.net` → Jellyfin block. Built via the `builder.nu`/
flake pattern already used for `sumptureg-ce`/`backup-btrfs` (cargo
dependencies vendored via a `hashes.toml`/`hashes.json` fixed-output
derivation).

The SQLite file's path must be pinned outside the Nix store so it survives
package upgrades and rebuilds. The systemd unit sets `StateDirectory =
"binger"`, which makes systemd create and own `/var/lib/binger` (untouched
by `nixos-rebuild`/`nix build`, unlike anything under `/nix/store`); the
service is configured with a fixed DB path of `/var/lib/binger/binger.db`,
never a path relative to the store output or the working directory. This is
the same reasoning that would apply to any state this or future services
need to keep — the Nix store is for immutable build outputs, `/var/lib/<name>`
is for state that must outlive them.

Backing this file up (e.g. folding it into charon's existing backup
routines) is worth doing but is a follow-up, not part of v1 — noted here so
it isn't forgotten.

## Testing

- Unit tests (no filesystem/DB): filename parsing (`S01E02 - Title.m4v` →
  season/episode/title) and "next up" resolution logic given episodes in
  various watched/excluded combinations.
- Integration tests against a real SQLite file in a temp dir (marked
  `#[ignore]` per the convention used elsewhere in this codebase for
  external-dependency tests): scan is idempotent (re-running doesn't
  duplicate rows), picks up newly added files, and drops rows for files that
  disappeared.
- Manual/browser verification: actual playback and seeking (range requests)
  and the resume/progress-save loop — not meaningfully coverable by
  automated tests.
