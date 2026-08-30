const homeView = document.getElementById("home-view");
const showView = document.getElementById("show-view");
const playerView = document.getElementById("player-view");

const showList = document.getElementById("show-list");
const showTitle = document.getElementById("show-title");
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

async function loadHome(nav = {}) {
  setUrl("/", nav);
  showOnly(homeView);
  const shows = await fetch("/api/shows").then((r) => r.json());
  showList.innerHTML = "";
  for (const show of shows) {
    const li = document.createElement("li");

    const label = show.next_up
      ? `S${pad(show.next_up.display_season)}E${pad(show.next_up.display_episode)}`
      : "all watched";
    const rowText = document.createElement("span");
    rowText.textContent = `${show.name} — ${label}`;
    rowText.addEventListener("click", () => loadShow(show.id));
    li.appendChild(rowText);

    if (show.next_up) {
      const playButton = document.createElement("button");
      playButton.textContent = `▶ S${pad(show.next_up.display_season)}E${pad(show.next_up.display_episode)}`;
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
      li.appendChild(playButton);
    }

    showList.appendChild(li);
  }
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
  episodeList.innerHTML = "";
  for (const episode of show.episodes) {
    const li = document.createElement("li");
    li.className = episode.excluded ? "excluded" : "";

    const main = document.createElement("span");
    main.className = "episode-main";
    const watched = episode.watched ? "✓ " : "";
    const resume =
      !episode.watched && episode.position_seconds > 0
        ? ` (${formatTime(episode.position_seconds)})`
        : "";
    main.textContent = `${watched}S${pad(episode.display_season)}E${pad(episode.display_episode)} - ${episode.title}${resume}`;
    main.addEventListener("click", () => loadPlayer(episode));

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

    li.appendChild(main);
    li.appendChild(excludeButton);
    li.appendChild(watchedButton);
    episodeList.appendChild(li);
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
