import { sleep, SNAPSHOT, startApp } from "./harness.js";

const assert = (cond, msg) => {
  if (!cond) throw new Error(msg ?? "assertion failed");
};
const assertEquals = (actual, expected, msg) => {
  if (actual !== expected) {
    throw new Error(
      `${msg ?? "assertion failed"}: expected ${
        JSON.stringify(expected)
      }, got ${JSON.stringify(actual)}`,
    );
  }
};

// All scenarios share one library: 3 episodes, 60s each (longer than the
// server's 30s "watched" threshold so mid-episode progress isn't auto-watched).
async function withApp(fn) {
  const app = await startApp({ library: { count: 3, seconds: 60 } });
  try {
    await fn(app);
  } finally {
    await app.close();
  }
}

// External processes (cargo, chromium) and a WebSocket are managed by hand.
const opts = { sanitizeOps: false, sanitizeResources: false };

Deno.test(
  "clicking a finished episode replays it from the start, not the next one",
  opts,
  async () => {
    await withApp(async ({ cdp, api }) => {
      // Episode 1 finished: progress stored at the very end (as saveProgress does
      // when playback ends), which also marks it watched on the server.
      await api.post("/api/episodes/1/progress", {
        position_seconds: 60.0,
        ended: true,
      });

      await cdp.navigate("/shows/1");
      await cdp.click("#episode-list li .episode-main"); // first episode
      await sleep(1500);

      const s = await cdp.eval(SNAPSHOT);
      assertEquals(s.view, "player-view");
      assertEquals(
        s.playerSrc,
        "/media/episodes/1",
        "stayed on the clicked episode",
      );
      assert(
        s.currentTime < 3,
        `should start near the beginning, was at ${s.currentTime}`,
      );
    });
  },
);

Deno.test(
  "resuming an unfinished episode still seeks to the stored position",
  opts,
  async () => {
    await withApp(async ({ cdp, api }) => {
      await api.post("/api/episodes/2/progress", {
        position_seconds: 20.0,
        ended: false,
      });

      await cdp.navigate("/shows/1/episodes/2");
      await sleep(1500);

      const s = await cdp.eval(SNAPSHOT);
      assertEquals(s.playerSrc, "/media/episodes/2");
      assert(
        s.currentTime > 18 && s.currentTime < 30,
        `should resume around 20s, was at ${s.currentTime}`,
      );
    });
  },
);

Deno.test(
  "the space bar toggles play/pause on the episode page",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/shows/1");
      await cdp.click("#episode-list li .episode-main"); // first episode, autoplays
      await sleep(1500);

      const pressSpace = `(() => {
        window.dispatchEvent(
          new KeyboardEvent("keydown", { key: " ", code: "Space", bubbles: true }),
        );
        return null;
      })()`;

      assertEquals(
        (await cdp.eval(SNAPSHOT)).paused,
        false,
        "episode is playing to start with",
      );

      await cdp.eval(pressSpace);
      await sleep(200);
      assertEquals(
        (await cdp.eval(SNAPSHOT)).paused,
        true,
        "space bar paused playback",
      );

      await cdp.eval(pressSpace);
      await sleep(200);
      assertEquals(
        (await cdp.eval(SNAPSHOT)).paused,
        false,
        "space bar resumed playback",
      );
    });
  },
);

Deno.test(
  "auto-advance plays the episode that sequentially follows the current one",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      // Episode 1 is left unwatched, so the old "first unwatched in the show"
      // logic would jump back to it when episode 2 ends. It must go to episode 3.
      await cdp.navigate("/shows/1/episodes/2");
      await sleep(1200);
      await cdp.eval(
        `(() => { const p = document.getElementById('player'); p.currentTime = p.duration - 1; p.play(); return null; })()`,
      );

      await sleep(4000); // let it hit the end and auto-advance

      const s = await cdp.eval(SNAPSHOT);
      assertEquals(
        s.playerSrc,
        "/media/episodes/3",
        "advanced to the next episode in order",
      );
    });
  },
);
