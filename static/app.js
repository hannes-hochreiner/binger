const homeView = document.getElementById("home-view");
const showView = document.getElementById("show-view");
const playerView = document.getElementById("player-view");

const showList = document.getElementById("show-list");
const breadcrumbCurrent = document.getElementById("breadcrumb-current");
const showTitle = document.getElementById("show-title");
const showPoster = document.getElementById("show-poster");
const showOverview = document.getElementById("show-overview");
const episodeList = document.getElementById("episode-list");
const resetSeriesButton = document.getElementById("reset-series-button");

const player = document.getElementById("player");
const playerTitle = document.getElementById("player-title");

let currentShowId = null;
let currentShowName = null;
let currentEpisodeId = null;
let progressTimer = null;

// A finished episode is normally flagged `watched`; this margin is a fallback
// for stale progress saved right at the end. Resuming there would seek past the
// media end and fire `ended` immediately, bouncing to the next episode.
const FINISHED_MARGIN_SECONDS = 2;

function showOnly(view) {
  for (const v of [homeView, showView, playerView]) {
    v.hidden = v !== view;
  }
}

// Reflect the current view in the URL. `updateUrl: false` leaves the URL
// untouched (used when a re-render is triggered by the router or by an in-place
// toggle); `replace: true` swaps the current history entry instead of pushing.
function setUrl(path, { updateUrl = true, replace = false } = {}) {
  if (!updateUrl) return;
  if (replace || location.pathname === path) {
    history.replaceState({}, "", path);
  } else {
    history.pushState({}, "", path);
  }
}

// TMDB artwork is served from the local disk cache; `path` is the stored
// TMDB-relative path like `/abc.jpg`. Returns null when there's no artwork.
function artworkUrl(path) {
  return path ? `/artwork${path}` : null;
}

function slotLabel(episode) {
  return `S${pad(episode.display_season)}E${pad(episode.display_episode)}`;
}

// "S01E03 - Title", or just "S01E03" when the episode has no title (no TMDB
// match and nothing parseable from the filename).
function episodeHeading(episode) {
  const title = episode.title?.trim();
  return title ? `${slotLabel(episode)} - ${title}` : slotLabel(episode);
}

// Material Symbols glyphs (viewBox "0 -960 960 960"), keyed by the role they
// play in the UI rather than their icon name. Buttons pair one of these with a
// text label so the action stays legible without relying on the icon alone.
const ICON_PATHS = {
  rescan:
    "M480-160q-134 0-227-93t-93-227q0-134 93-227t227-93q69 0 132 28.5T720-690v-110h80v280H520v-80h168q-32-56-87.5-88T480-720q-100 0-170 70t-70 170q0 100 70 170t170 70q77 0 139-44t87-116h84q-28 106-114 173t-196 67Z",
  reset:
    "M320-120v-80H160q-33 0-56.5-23.5T80-280v-480q0-33 23.5-56.5T160-840h640q33 0 56.5 23.5T880-760v120h-80v-120H160v480h640v-200H512l74 74-56 56-170-170 170-170 56 56-74 74h288q33 0 56.5 23.5T880-480v200q0 33-23.5 56.5T800-200H640v80H320Zm200-400Z",
  watched:
    "M607.5-372.5Q660-425 660-500t-52.5-127.5Q555-680 480-680t-127.5 52.5Q300-575 300-500t52.5 127.5Q405-320 480-320t127.5-52.5Zm-204-51Q372-455 372-500t31.5-76.5Q435-608 480-608t76.5 31.5Q588-545 588-500t-31.5 76.5Q525-392 480-392t-76.5-31.5ZM214-281.5Q94-363 40-500q54-137 174-218.5T480-800q146 0 266 81.5T920-500q-54 137-174 218.5T480-200q-146 0-266-81.5ZM480-500Zm207.5 160.5Q782-399 832-500q-50-101-144.5-160.5T480-720q-113 0-207.5 59.5T128-500q50 101 144.5 160.5T480-280q113 0 207.5-59.5Z",
  unwatched:
    "m644-428-58-58q9-47-27-88t-93-32l-58-58q17-8 34.5-12t37.5-4q75 0 127.5 52.5T660-500q0 20-4 37.5T644-428Zm128 126-58-56q38-29 67.5-63.5T832-500q-50-101-143.5-160.5T480-720q-29 0-57 4t-55 12l-62-62q41-17 84-25.5t90-8.5q151 0 269 83.5T920-500q-23 59-60.5 109.5T772-302Zm20 246L624-222q-35 11-70.5 16.5T480-200q-151 0-269-83.5T40-500q21-53 53-98.5t73-81.5L56-792l56-56 736 736-56 56ZM222-624q-29 26-53 57t-41 67q50 101 143.5 160.5T480-280q20 0 39-2.5t39-5.5l-36-38q-11 3-21 4.5t-21 1.5q-75 0-127.5-52.5T300-500q0-11 1.5-21t4.5-21l-84-82Zm319 93Zm-151 75Z",
  include:
    "M440-360h80v-120h120v-80H520v-120h-80v120H320v80h120v120ZM320-120v-80H160q-33 0-56.5-23.5T80-280v-480q0-33 23.5-56.5T160-840h640q33 0 56.5 23.5T880-760v480q0 33-23.5 56.5T800-200H640v80H320ZM160-280h640v-480H160v480Zm0 0v-480 480Z",
  exclude:
    "M320-480h320v-80H320v80Zm0 360v-80H160q-33 0-56.5-23.5T80-280v-480q0-33 23.5-56.5T160-840h640q33 0 56.5 23.5T880-760v480q0 33-23.5 56.5T800-200H640v80H320ZM160-280h640v-480H160v480Zm0 0v-480 480Z",
  playNext:
    "m780-60-60-60 120-120-120-120 60-60 180 180L780-60Zm-460-60v-80H160q-33 0-56.5-23.5T80-280v-480q0-33 23.5-56.5T160-840h640q33 0 56.5 23.5T880-760v280h-80v-280H160v480h520v80h-80v80H320Zm120-240h80v-120h120v-80H520v-120h-80v120H320v80h120v120Zm-280 80v-480 480Z",
};

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("viewBox", "0 -960 960 960");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", ICON_PATHS[name]);
  svg.appendChild(path);
  return svg;
}

// A pill button: icon glyph + text label. `variant` is "primary" or "secondary".
function iconButton(variant, iconName, label) {
  const button = document.createElement("button");
  button.className = `btn btn--${variant}`;
  button.append(icon(iconName), document.createTextNode(label));
  return button;
}

async function loadHome(nav = {}) {
  setUrl("/", nav);
  showOnly(homeView);
  const shows = await fetch("/api/shows").then((r) => r.json());
  showList.innerHTML = "";
  for (const show of shows) {
    const li = document.createElement("li");
    li.className = "show-card";

    const open = document.createElement("button");
    open.className = "show-open";
    open.setAttribute("aria-label", `Open ${show.name}`);
    const poster = artworkUrl(show.poster_path);
    if (poster) {
      const img = document.createElement("img");
      img.className = "poster";
      img.loading = "lazy";
      img.alt = "";
      img.src = poster;
      open.appendChild(img);
    } else {
      const placeholder = document.createElement("div");
      placeholder.className = "poster poster--empty";
      placeholder.textContent = show.name;
      open.appendChild(placeholder);
    }
    open.addEventListener("click", () => loadShow(show.id));
    li.appendChild(open);

    const name = document.createElement("div");
    name.className = "show-name";
    name.textContent = show.name;
    name.addEventListener("click", () => loadShow(show.id));
    li.appendChild(name);

    const nextUp = document.createElement("div");
    nextUp.className = "next-up";
    if (show.next_up) {
      const label = document.createElement("span");
      label.className = "next-up__label";
      label.textContent = `Next: ${slotLabel(show.next_up)}`;
      const playButton = iconButton("primary", "playNext", slotLabel(show.next_up));
      playButton.addEventListener("click", (event) => {
        event.stopPropagation();
        currentShowId = show.id;
        currentShowName = show.name;
        loadPlayer({
          id: show.next_up.episode_id,
          display_season: show.next_up.display_season,
          display_episode: show.next_up.display_episode,
          title: show.next_up.title,
          position_seconds: show.next_up.position_seconds,
        });
      });
      nextUp.append(label, playButton);
    } else {
      nextUp.textContent = "All watched";
    }
    li.appendChild(nextUp);

    showList.appendChild(li);
  }
}

// Episodes come back ordered by (season, episode, part); keep that order but
// split them into per-season sections. Grouping key is the sort `season`, so a
// crossover part stays with its local season.
function groupBySeason(episodes) {
  const groups = [];
  for (const episode of episodes) {
    let group = groups[groups.length - 1];
    if (!group || group.season !== episode.season) {
      group = { season: episode.season, episodes: [] };
      groups.push(group);
    }
    group.episodes.push(episode);
  }
  return groups;
}

function renderSeasonHeader(season, meta) {
  const fragment = document.createDocumentFragment();

  const header = document.createElement("header");
  header.className = "season-header";

  const cover = artworkUrl(meta?.poster_path);
  if (cover) {
    const img = document.createElement("img");
    img.className = "season-cover";
    img.loading = "lazy";
    img.alt = "";
    img.src = cover;
    header.appendChild(img);
  }

  const heading = document.createElement("h3");
  heading.className = "season-badge";
  heading.textContent = meta?.name?.trim() || `Season ${season}`;
  header.appendChild(heading);
  fragment.appendChild(header);

  if (meta?.overview) {
    const overview = document.createElement("p");
    overview.className = "overview season-overview";
    overview.textContent = meta.overview;
    fragment.appendChild(overview);
  }
  return fragment;
}

function renderEpisodeRow(episode, showId) {
  const li = document.createElement("li");
  li.className = episode.excluded ? "episode excluded" : "episode";

  const titleBar = document.createElement("div");
  titleBar.className = "title-bar title-bar--episode";
  const main = document.createElement("span");
  main.className = "episode-main";
  const resume =
    !episode.watched && episode.position_seconds > 0
      ? formatTime(episode.position_seconds)
      : "";
  main.append(episodeHeading(episode));
  if (episode.watched) {
    const mark = document.createElement("span");
    mark.className = "episode-flag";
    mark.textContent = "✓ watched";
    main.append(" ", mark);
  } else if (resume) {
    const mark = document.createElement("span");
    mark.className = "episode-flag";
    mark.textContent = `resume ${resume}`;
    main.append(" ", mark);
  }
  main.addEventListener("click", () => loadPlayer(episode));
  titleBar.appendChild(main);
  li.appendChild(titleBar);

  const row = document.createElement("div");
  row.className = "episode-row";

  const still = artworkUrl(episode.still_path);
  if (still) {
    const img = document.createElement("img");
    img.className = "still";
    img.loading = "lazy";
    img.alt = "";
    img.src = still;
    row.appendChild(img);
  } else {
    row.appendChild(
      Object.assign(document.createElement("div"), {
        className: "still still--empty",
      }),
    );
  }

  const body = document.createElement("div");
  body.className = "episode-body";

  if (episode.overview) {
    const overview = document.createElement("p");
    overview.className = "overview";
    overview.textContent = episode.overview;
    body.appendChild(overview);
  }

  const actions = document.createElement("div");
  actions.className = "episode-actions";

  const excludeButton = iconButton(
    "secondary",
    episode.excluded ? "include" : "exclude",
    episode.excluded ? "include" : "exclude",
  );
  excludeButton.addEventListener("click", async (event) => {
    event.stopPropagation();
    await fetch(`/api/episodes/${episode.id}/exclude`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ excluded: !episode.excluded }),
    });
    loadShow(showId, { updateUrl: false });
  });

  const watchedButton = iconButton(
    "secondary",
    episode.watched ? "unwatched" : "watched",
    episode.watched ? "mark unwatched" : "mark watched",
  );
  watchedButton.addEventListener("click", async (event) => {
    event.stopPropagation();
    await fetch(`/api/episodes/${episode.id}/watched`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ watched: !episode.watched }),
    });
    loadShow(showId, { updateUrl: false });
  });

  actions.append(excludeButton, watchedButton);
  body.appendChild(actions);
  row.appendChild(body);
  li.appendChild(row);
  return li;
}

async function loadShow(showId, nav = {}) {
  currentShowId = showId;
  const response = await fetch(`/api/shows/${showId}`);
  if (!response.ok) {
    loadHome({ replace: true });
    return;
  }
  setUrl(`/shows/${showId}`, nav);
  const show = await response.json();
  currentShowName = show.name;
  showTitle.textContent = show.name;
  breadcrumbCurrent.textContent = show.name;

  const poster = artworkUrl(show.poster_path);
  showPoster.hidden = !poster;
  if (poster) showPoster.src = poster;

  showOverview.hidden = !show.overview;
  showOverview.textContent = show.overview ?? "";

  const seasonMeta = new Map(
    (show.seasons ?? []).map((s) => [s.season_number, s]),
  );
  episodeList.innerHTML = "";
  for (const group of groupBySeason(show.episodes)) {
    const section = document.createElement("section");
    section.className = "season";
    section.appendChild(
      renderSeasonHeader(group.season, seasonMeta.get(group.season)),
    );
    const ul = document.createElement("ul");
    for (const episode of group.episodes) {
      ul.appendChild(renderEpisodeRow(episode, showId));
    }
    section.appendChild(ul);
    episodeList.appendChild(section);
  }
  showOnly(showView);
}

function loadPlayer(episode, { autoplay = true, ...nav } = {}) {
  currentEpisodeId = episode.id;
  setUrl(`/shows/${currentShowId}/episodes/${episode.id}`, nav);
  playerTitle.textContent = episodeHeading(episode);
  player.src = `/media/episodes/${episode.id}`;

  player.addEventListener(
    "loadedmetadata",
    () => {
      // Resume from the stored position, but not for an episode that's already
      // finished: its saved position sits at (or past) the end, and seeking
      // there fires `ended` immediately, bouncing us to the next episode.
      const pos = episode.position_seconds;
      const finished =
        episode.watched ||
        (Number.isFinite(player.duration) && pos >= player.duration - FINISHED_MARGIN_SECONDS);
      if (pos > 0 && !finished) {
        player.currentTime = pos;
      }
    },
    { once: true },
  );

  clearInterval(progressTimer);
  progressTimer = setInterval(saveProgress, 10_000);

  player.onended = async () => {
    await saveProgress(true);
    playNextEpisode();
  };

  showOnly(playerView);
  if (autoplay) player.play();
}

async function saveProgress(ended = false) {
  if (currentEpisodeId === null || player.currentTime === 0) return;
  await fetch(`/api/episodes/${currentEpisodeId}/progress`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ position_seconds: player.currentTime, ended }),
  });
}

async function playNextEpisode() {
  const show = await fetch(`/api/shows/${currentShowId}`).then((r) => r.json());
  const currentIndex = show.episodes.findIndex((e) => e.id === currentEpisodeId);
  const next = show.episodes
    .slice(currentIndex + 1)
    .find((e) => !e.excluded && !e.watched);
  if (next) {
    loadPlayer(next);
  } else {
    loadShow(currentShowId, { replace: true });
  }
}

// Resolve an episode (with its stored progress) for a deep link, using the
// existing show endpoint — no dedicated episode endpoint is needed.
async function fetchEpisode(showId, episodeId) {
  const response = await fetch(`/api/shows/${showId}`);
  if (!response.ok) return null;
  const show = await response.json();
  currentShowId = show.id;
  currentShowName = show.name;
  return show.episodes.find((e) => e.id === episodeId) ?? null;
}

// Render whichever view the current URL points at. Called on first load and on
// every history navigation (back/forward).
async function router() {
  const m = location.pathname.match(/^\/shows\/(\d+)(?:\/episodes\/(\d+))?\/?$/);
  if (!m) {
    loadHome({ replace: true });
    return;
  }
  const showId = Number(m[1]);
  if (!m[2]) {
    loadShow(showId, { updateUrl: false });
    return;
  }

  const episodeId = Number(m[2]);
  if (currentEpisodeId === episodeId && !playerView.hidden) return;

  const episode = await fetchEpisode(showId, episodeId);
  if (!episode) {
    loadShow(showId, { replace: true });
    return;
  }
  loadPlayer(episode, { updateUrl: false, autoplay: false });
}

function pad(n) {
  return String(n).padStart(2, "0");
}

function formatTime(totalSeconds) {
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = Math.floor(totalSeconds % 60);
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

document.getElementById("rescan-button").addEventListener("click", async () => {
  await fetch("/api/scan", { method: "POST" });
  loadHome({ updateUrl: false });
});
document.getElementById("back-to-home").addEventListener("click", () => loadHome());
document.getElementById("back-to-show").addEventListener("click", () => {
  clearInterval(progressTimer);
  player.pause();
  loadShow(currentShowId);
});

resetSeriesButton.addEventListener("click", async () => {
  if (
    !window.confirm(
      `Reset watched progress for all episodes of ${currentShowName}? This cannot be undone.`,
    )
  ) {
    return;
  }
  await fetch(`/api/shows/${currentShowId}/reset`, { method: "POST" });
  loadShow(currentShowId, { updateUrl: false });
});

// Space bar toggles play/pause while the player is on screen, in normal or
// fullscreen mode. Skipped when a button has focus so Space still activates it.
window.addEventListener("keydown", (event) => {
  if (event.code !== "Space") return;
  if (playerView.hidden) return;
  if (document.activeElement?.tagName === "BUTTON") return;
  event.preventDefault();
  if (player.paused) player.play();
  else player.pause();
});

window.addEventListener("popstate", () => router());

router();
