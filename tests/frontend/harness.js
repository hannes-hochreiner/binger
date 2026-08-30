// Test harness for driving the binger frontend in a real headless browser.
//
// Spins up the actual binger server against a throwaway SQLite DB and a
// generated TV library, launches headless Chromium, and exposes a tiny
// Chrome DevTools Protocol client (navigate / evaluate / click).
//
// Requires `cargo`, `ffmpeg` and `chromium` on PATH (all provided by the Nix
// dev shell).

const join = (...parts) => parts.join("/");
const REPO_ROOT = new URL("../../", import.meta.url).pathname.replace(
  /\/$/,
  "",
);

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitFor(fn, { tries = 100, interval = 100 } = {}) {
  for (let i = 0; i < tries; i++) {
    try {
      if (await fn()) return;
    } catch {
      // keep polling
    }
    await sleep(interval);
  }
  throw new Error("waitFor: condition never became true");
}

function freePort() {
  const l = Deno.listen({ port: 0 });
  const { port } = l.addr;
  l.close();
  return port;
}

/** Generate `count` tiny VP9/Opus clips of `seconds` length into `dir`. */
async function makeLibrary(
  dir,
  { show = "Test Show", count = 3, seconds = 15 } = {},
) {
  const showDir = join(dir, show);
  await Deno.mkdir(showDir, { recursive: true });
  for (let n = 1; n <= count; n++) {
    const name = `${show}.S01.E${String(n).padStart(2, "0")}.m4v`;
    const cmd = new Deno.Command("ffmpeg", {
      args: [
        "-y",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        `testsrc=duration=${seconds}:size=160x90:rate=10`,
        "-f",
        "lavfi",
        "-i",
        `sine=frequency=220:duration=${seconds}`,
        "-c:v",
        "libvpx-vp9",
        "-b:v",
        "60k",
        "-c:a",
        "libopus",
        "-f",
        "webm",
        join(showDir, name),
      ],
      stdout: "null",
      stderr: "piped",
    });
    const { success, stderr } = await cmd.output();
    if (!success) {
      throw new Error("ffmpeg failed: " + new TextDecoder().decode(stderr));
    }
  }
}

class Cdp {
  #ws;
  #id = 0;
  #pending = new Map();

  #base;

  constructor(ws, base) {
    this.#ws = ws;
    this.#base = base;
    ws.addEventListener("message", (ev) => {
      const m = JSON.parse(ev.data);
      if (m.id && this.#pending.has(m.id)) {
        const { resolve, reject } = this.#pending.get(m.id);
        this.#pending.delete(m.id);
        m.error
          ? reject(new Error(JSON.stringify(m.error)))
          : resolve(m.result);
      }
    });
  }

  send(method, params = {}) {
    const id = ++this.#id;
    return new Promise((resolve, reject) => {
      this.#pending.set(id, { resolve, reject });
      this.#ws.send(JSON.stringify({ id, method, params }));
    });
  }

  async navigate(path) {
    await this.send("Page.navigate", { url: this.#base + path });
    await sleep(700); // let the SPA router + its fetches settle
  }

  async eval(expr) {
    const r = await this.send("Runtime.evaluate", {
      expression: `(async () => (${expr}))()`,
      awaitPromise: true,
      returnByValue: true,
    });
    if (r.exceptionDetails) {
      throw new Error("eval failed: " + JSON.stringify(r.exceptionDetails));
    }
    return r.result.value;
  }

  click(selector) {
    return this.eval(
      `(document.querySelector(${JSON.stringify(selector)}).click(), null)`,
    );
  }
}

/**
 * Start a binger server + headless browser wired together.
 * Returns { base, cdp, api, close }. Call close() in a finally block.
 */
export async function startApp({ library } = {}) {
  const tmp = await Deno.makeTempDir({ prefix: "binger-e2e-" });
  const tvRoot = join(tmp, "tv");
  await makeLibrary(tvRoot, library ?? {});

  const port = freePort();
  const base = `http://localhost:${port}`;

  const server = new Deno.Command("cargo", {
    args: ["run", "--quiet"],
    cwd: REPO_ROOT,
    env: {
      BINGER_TV_ROOT: tvRoot,
      BINGER_DB_PATH: join(tmp, "binger.db"),
      BINGER_PORT: String(port),
    },
    stdout: "null",
    stderr: "null",
  }).spawn();

  const api = {
    get: (path) => fetch(base + path).then((r) => r.json()),
    post: (path, body) =>
      fetch(base + path, {
        method: "POST",
        headers: body ? { "content-type": "application/json" } : {},
        body: body ? JSON.stringify(body) : undefined,
      }),
  };

  await waitFor(async () => (await fetch(base + "/api/shows")).ok);
  await api.post("/api/scan");

  const cdpPort = freePort();
  const browser = new Deno.Command("chromium", {
    args: [
      "--headless=new",
      "--no-sandbox",
      "--disable-gpu",
      "--autoplay-policy=no-user-gesture-required",
      `--remote-debugging-port=${cdpPort}`,
      "--remote-allow-origins=*",
      `--user-data-dir=${join(tmp, "chrome")}`,
      "about:blank",
    ],
    stdout: "null",
    stderr: "null",
  }).spawn();

  let tab;
  await waitFor(async () => {
    const r = await fetch(`http://localhost:${cdpPort}/json/new?${base}/`, {
      method: "PUT",
    });
    if (!r.ok) return false;
    tab = await r.json();
    return true;
  });

  const ws = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((res, rej) => {
    ws.addEventListener("open", res, { once: true });
    ws.addEventListener("error", rej, { once: true });
  });
  const cdp = new Cdp(ws, base);
  await cdp.send("Page.enable");
  await cdp.send("Runtime.enable");

  const close = async () => {
    try {
      ws.close();
    } catch { /* ignore */ }
    try {
      browser.kill("SIGKILL");
    } catch { /* ignore */ }
    try {
      server.kill("SIGKILL");
    } catch { /* ignore */ }
    await browser.status.catch(() => {});
    await server.status.catch(() => {});
    await Deno.remove(tmp, { recursive: true }).catch(() => {});
  };

  return { base, cdp, api, close };
}

/** Snapshot of the visible view + player state, evaluated in the page. */
export const SNAPSHOT = `({
  path: location.pathname,
  view: ['home-view','show-view','player-view']
    .find((id) => !document.getElementById(id).hidden) ?? null,
  playerSrc: document.getElementById('player').getAttribute('src'),
  playerTitle: document.getElementById('player-title').textContent.trim(),
  paused: document.getElementById('player').paused,
  currentTime: document.getElementById('player').currentTime,
})`;

export { sleep, waitFor };
