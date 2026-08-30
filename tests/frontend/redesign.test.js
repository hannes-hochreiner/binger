import { sleep, startApp } from "./harness.js";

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

// The redesign gives the app the split-complementary palette, the self-hosted
// Noto Sans face, and Material Symbols icons on every action button. These
// tests pin the behaviour that carries user-facing meaning; the purely visual
// treatment is checked by eye.

Deno.test(
  "show view names the current show in the breadcrumb",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/shows/1");
      await sleep(400);
      const current = await cdp.eval(
        `document.getElementById("breadcrumb-current").textContent.trim()`,
      );
      assertEquals(current, "Test Show");
    });
  },
);

Deno.test(
  "episode action buttons pair an icon with a text label",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/shows/1");
      await sleep(400);
      const buttons = await cdp.eval(`
        [...document.querySelectorAll("#episode-list li .episode-actions button")]
          .map((b) => ({
            hasIcon: !!b.querySelector("svg"),
            label: b.textContent.trim(),
          }))
      `);
      assert(buttons.length >= 2, `expected action buttons, got ${buttons.length}`);
      for (const b of buttons) {
        assert(b.hasIcon, `button "${b.label}" is missing its icon`);
        assert(b.label.length > 0, "button is missing its text label");
      }
    });
  },
);

Deno.test(
  "the interface renders in the self-hosted Noto Sans face",
  opts,
  async () => {
    await withApp(async ({ cdp }) => {
      await cdp.navigate("/");
      await cdp.eval(`document.fonts.ready`);
      await sleep(400);
      const family = await cdp.eval(
        `getComputedStyle(document.body).fontFamily`,
      );
      assert(
        /noto sans/i.test(family),
        `body font-family should start with Noto Sans, was "${family}"`,
      );
      const loaded = await cdp.eval(`document.fonts.check('1rem "Noto Sans"')`);
      assertEquals(loaded, true, "Noto Sans web font should be loaded");
    });
  },
);
