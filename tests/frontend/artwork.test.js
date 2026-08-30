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

async function withApp(fn) {
  const app = await startApp({ library: { count: 3, seconds: 15 } });
  try {
    await fn(app);
  } finally {
    await app.close();
  }
}

const opts = { sanitizeOps: false, sanitizeResources: false };

// The e2e harness runs with no TMDB key, so every description/artwork field is
// null. These tests pin the "no metadata" fallback: the richer layout must
// still render and stay navigable.

Deno.test(
  "home shows one card per show even without artwork",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/");
      const cardCount = await cdp.eval(
        `document.querySelectorAll("#show-list .show-card").length`,
      );
      assertEquals(cardCount, 1, "one card for the single test show");

      const name = await cdp.eval(
        `document.querySelector("#show-list .show-card .show-name").textContent.trim()`,
      );
      assertEquals(name, "Test Show");
    });
  },
);

Deno.test(
  "clicking a show card opens the show view",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/");
      await cdp.click("#show-list .show-card .show-open");
      await sleep(700);
      const s = await cdp.eval(SNAPSHOT);
      assertEquals(s.view, "show-view");
      assertEquals(s.path, "/shows/1");
    });
  },
);

Deno.test(
  "show view groups episodes under a season heading and rows still play",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/shows/1");

      const headings = await cdp.eval(
        `[...document.querySelectorAll("#episode-list .season-header h3")].map(h => h.textContent.trim())`,
      );
      assertEquals(headings.length, 1, "one season section");
      assert(
        headings[0].includes("1"),
        `season heading should name season 1, was "${headings[0]}"`,
      );

      const rows = await cdp.eval(
        `document.querySelectorAll("#episode-list li .episode-main").length`,
      );
      assertEquals(rows, 3, "three episode rows");

      await cdp.click("#episode-list li .episode-main");
      await sleep(1200);
      assertEquals((await cdp.eval(SNAPSHOT)).view, "player-view");
    });
  },
);
