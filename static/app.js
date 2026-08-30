const homeView = document.getElementById("home-view");
const showView = document.getElementById("show-view");
const playerView = document.getElementById("player-view");

const showList = document.getElementById("show-list");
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
      label.textContent = `Next: ${slotLabel(show.next_up)}`;
      const playButton = document.createElement("button");
      playButton.textContent = `▶ ${slotLabel(show.next_up)}`;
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

  const text = document.createElement("div");
  const heading = document.createElement("h3");
  heading.textContent = meta?.name?.trim() || `Season ${season}`;
  text.appendChild(heading);
  if (meta?.overview) {
    const overview = document.createElement("p");
    overview.className = "overview";
    overview.textContent = meta.overview;
    text.appendChild(overview);
  }
  header.appendChild(text);
  return header;
}

function renderEpisodeRow(episode, showId) {
  const li = document.createElement("li");
  li.className = episode.excluded ? "excluded" : "";

  const still = artworkUrl(episode.still_path);
  if (still) {
    const img = document.createElement("img");
    img.className = "still";
    img.loading = "lazy";
    img.alt = "";
    img.src = still;
    li.appendChild(img);
  } else {
    li.appendChild(
      Object.assign(document.createElement("div"), {
        className: "still still--empty",
      }),
    );
  }

  const body = document.createElement("div");
  body.className = "episode-body";

  const main = document.createElement("span");
  main.className = "episode-main";
  const watched = episode.watched ? "✓ " : "";
  const resume =
    !episode.watched && episode.position_seconds > 0
      ? ` (${formatTime(episode.position_seconds)})`
      : "";
  main.textContent = `${watched}${slotLabel(episode)} - ${episode.title}${resume}`;
  main.addEventListener("click", () => loadPlayer(episode));
  body.appendChild(main);

  if (episode.overview) {
    const overview = document.createElement("p");
    overview.className = "overview";
    overview.textContent = episode.overview;
    body.appendChild(overview);
  }

  const actions = document.createElement("div");
  actions.className = "episode-actions";

  const excludeButton = document.createElement("button");
  excludeButton.textContent = episode.excluded ? "Include" : "Exclude";
  excludeButton.addEventListener("click", async (event) => {
    event.stopPropagation();
    await fetch(`/api/episodes/${episode.id}/exclude`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ excluded: !episode.excluded }),
    });
    loadShow(showId, { updateUrl: false });
  });

  const watchedButton = document.createElement("button");
  watchedButton.textContent = episode.watched ? "Mark unwatched" : "Mark watched";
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
  li.appendChild(body);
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
  playerTitle.textContent = `S${pad(episode.display_season)}E${pad(episode.display_episode)} - ${episode.title}`;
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
