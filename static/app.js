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

function showOnly(view) {
  for (const v of [homeView, showView, playerView]) {
    v.hidden = v !== view;
  }
}

async function loadHome() {
  showOnly(homeView);
  const shows = await fetch("/api/shows").then((r) => r.json());
  showList.innerHTML = "";
  for (const show of shows) {
    const li = document.createElement("li");

    const nextUpPartLabel =
      show.next_up && show.next_up.part > 1 ? ` (part ${show.next_up.part})` : "";
    const label = show.next_up
      ? `S${pad(show.next_up.season)}E${pad(show.next_up.episode)}${nextUpPartLabel}`
      : "all watched";
    const rowText = document.createElement("span");
    rowText.textContent = `${show.name} — ${label}`;
    rowText.addEventListener("click", () => loadShow(show.id));
    li.appendChild(rowText);

    if (show.next_up) {
      const playButton = document.createElement("button");
      playButton.textContent = `▶ S${pad(show.next_up.season)}E${pad(show.next_up.episode)}${nextUpPartLabel}`;
      playButton.addEventListener("click", (event) => {
        event.stopPropagation();
        currentShowId = show.id;
        loadPlayer({
          id: show.next_up.episode_id,
          season: show.next_up.season,
          episode: show.next_up.episode,
          part: show.next_up.part,
          title: show.next_up.title,
          position_seconds: show.next_up.position_seconds,
        });
      });
      li.appendChild(playButton);
    }

    showList.appendChild(li);
  }
}

async function loadShow(showId) {
  currentShowId = showId;
  const show = await fetch(`/api/shows/${showId}`).then((r) => r.json());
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
    const partLabel = episode.part > 1 ? ` (part ${episode.part})` : "";
    main.textContent = `${watched}S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}${partLabel}${resume}`;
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
      loadShow(showId);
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
      loadShow(showId);
    });

    li.appendChild(main);
    li.appendChild(excludeButton);
    li.appendChild(watchedButton);
    episodeList.appendChild(li);
  }
  showOnly(showView);
}

function loadPlayer(episode) {
  currentEpisodeId = episode.id;
  const partLabel = episode.part > 1 ? ` (part ${episode.part})` : "";
  playerTitle.textContent = `S${pad(episode.season)}E${pad(episode.episode)} - ${episode.title}${partLabel}`;
  player.src = `/media/episodes/${episode.id}`;

  player.addEventListener(
    "loadedmetadata",
    () => {
      if (episode.position_seconds > 0) {
        player.currentTime = episode.position_seconds;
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
  player.play();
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
  const next = show.episodes.find((e) => !e.excluded && !e.watched);
  if (next) {
    loadPlayer(next);
  } else {
    loadShow(currentShowId);
  }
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
  loadHome();
});
document.getElementById("back-to-home").addEventListener("click", loadHome);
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
  loadShow(currentShowId);
});

loadHome();
