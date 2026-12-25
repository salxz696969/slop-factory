// A stand-in for the window of the Tauri version, for tests without Windows: the real server and the
// real web app in Chromium, with a shell that writes down what the app asks and draws where a page
// and its holes would be. It knows nothing about WebView2, so it does not test `src/pages.rs`.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodeModule from "node:module";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";

const { chromium } = NodeModule.createRequire(import.meta.url)("playwright");
const here = import.meta.dirname;
const agents = NodePath.join(here, "../rust/standins");

export async function until(what, look, ms = 10_000) {
  const end = Date.now() + ms;
  let last;
  while (Date.now() < end) {
    try {
      const found = await look();
      if (found) return found;
    } catch (error) {
      last = error;
    }
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error(`Not in time: ${what}${last ? ` (${last.message})` : ""}`);
}

/** Starts the server the way `src/server.rs` does, on a new folder with made-up accounts. */
export async function startServer(port) {
  const work = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-tauri-"));
  const data = NodePath.join(work, "userdata");
  NodeFS.mkdirSync(data);
  const agent = (name) => {
    const file = NodePath.join(work, name);
    const run = `#!/bin/sh\nexec "${process.execPath}" "${NodePath.join(agents, name)}.mjs" "$@"\n`;
    NodeFS.writeFileSync(file, run, { mode: 0o755 });
    return { driver: name === "claude" ? "claudeAgent" : name, config: { binaryPath: file } };
  };
  const providerInstances = {
    codex: { ...agent("codex"), enabled: true },
    claudeAgent: { ...agent("claude"), enabled: true },
  };
  NodeFS.writeFileSync(NodePath.join(data, "settings.json"), JSON.stringify({ providerInstances }));
  const program =
    process.env.SERVER ?? NodePath.join(here, "../rust/target/debug/slop-factory-server");
  const web = process.env.WEB ?? NodePath.join(here, "../apps/web/dist");
  const child = NodeChildProcess.spawn(
    program,
    ["--data-dir", data, "--port", String(port), "--stop-with-input", "yes", "--web-dir", web],
    { stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, HOME: work } },
  );
  const ended = new Promise((resolve) => child.once("exit", resolve));
  let said = "";
  child.stdout.on("data", (part) => (said += part));
  const pairingUrl = await until("the start of the server", () =>
    said.includes("Listening on ") ? /^pairingUrl: (.*)$/m.exec(said)?.[1] : null,
  );
  return {
    origin: `http://127.0.0.1:${port}`,
    pairingUrl,
    ended,
    /** As the window does it: it only lets go of the input. */
    stop: () => child.stdin.end(),
    clean: () => {
      child.kill("SIGKILL");
      NodeFS.rmSync(work, { recursive: true, force: true });
    },
  };
}

/** Runs in the app's page before anything else. */
function insideTheApp(overlay) {
  window.__TAURI_INTERNALS__ = {
    invoke: async (command, payload) => {
      if (command === "page" && payload.action.do === "place") {
        window.drawPage(payload.tab, payload.action.place);
      }
      const answer = await window.askShell(command, payload ?? null);
      if (command === "page_picture") {
        return Uint8Array.from(atob(answer), (sign) => sign.charCodeAt(0)).buffer;
      }
      return command === "pages_ready" ? overlay : answer;
    },
  };
  // Beside the body, so that the app does not take it for something of its own.
  window.drawPage = (tab, { area, shown, covered, holes }) => {
    const id = `page ${tab}`;
    const drawn = document.getElementById(id) ?? document.createElement("div");
    drawn.id = id;
    drawn.className = "drawn-page";
    if (!drawn.isConnected) document.documentElement.append(drawn);
    const scale = window.devicePixelRatio;
    const box = ({ x, y, width, height }) =>
      [x - area.x, y - area.y, width, height].map((part) => part / scale);
    const round = (hole) => {
      const [x, y, width, height] = box(hole);
      const r = hole.radius / scale;
      const arc = (dx, dy) => `a${r} ${r} 0 0 1 ${dx} ${dy}`;
      return `M${x + r} ${y}h${width - 2 * r}${arc(r, r)}v${height - 2 * r}${arc(-r, r)}h${2 * r - width}${arc(-r, -r)}v${2 * r - height}${arc(r, -r)}z`;
    };
    const [, , width, height] = box(area);
    const path = `M0 0h${width}v${height}h${-width}z${holes.map(round).join("")}`;
    drawn.style.cssText = `position:fixed;z-index:2147483647;pointer-events:none;
      left:${area.x / scale}px;top:${area.y / scale}px;width:${width}px;height:${height}px;
      background:repeating-linear-gradient(45deg,#e8f0ff 0 14px,#cfdcf5 14px 28px);
      visibility:${shown && !covered ? "visible" : "hidden"};clip-path:path(evenodd,"${path}")`;
  };
}

/** A blue picture of one pixel. */
const PICTURE =
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPj/HwADAgH/p6KkOwAAAABJRU5ErkJggg==";

export async function openShell({ server, overlay = "holes", scale = 1.25, headless = true }) {
  const browser = await chromium.launch({ headless });
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: scale,
    colorScheme: "dark",
  });
  const asked = [];
  const pages = new Map();
  const tell = (app, told) => app.evaluate((told) => window.slopPages?.(told), told);
  const state = (page) => ({
    navStatus: { kind: "Success", url: page.url, title: `Title of ${page.url}` },
    canGoBack: page.at > 0,
    canGoForward: page.at < page.visited.length - 1,
    zoomFactor: page.zoom,
    audioMuted: page.muted,
    audible: false,
  });
  const goTo = (page, at) => {
    page.at = Math.max(0, Math.min(at, page.visited.length - 1));
    page.url = page.visited[page.at];
  };
  const answer = async (app, command, payload) => {
    asked.push({ app, command, ...payload });
    if (command === "pages_ready") return pages.clear();
    if (command === "page_keys") return void (shell.keys = payload.keys);
    if (command === "page_picture") {
      await new Promise((resolve) => setTimeout(resolve, 120));
      return PICTURE;
    }
    if (command === "clear_profile") return;
    if (command === "thread_window") {
      if (payload.action === "close") await shell.threads.get(payload.name)?.close();
      return;
    }
    const { tab, action } = payload;
    const visit = (url) => {
      const page = pages.get(tab);
      page.visited.splice(page.at + 1, Infinity, url);
      goTo(page, page.visited.length - 1);
    };
    const page = pages.get(tab);
    switch (action.do) {
      case "open":
        pages.set(tab, {
          url: "",
          at: -1,
          visited: [],
          zoom: action.zoom,
          muted: false,
          place: null,
        });
        Object.assign(pages.get(tab), { profile: action.profile });
        visit(action.url);
        break;
      case "adopt":
        pages.set(tab, pages.get(`popup-${action.popup}`));
        pages.delete(`popup-${action.popup}`);
        break;
      case "navigate":
        visit(action.url);
        break;
      case "back":
        goTo(page, page.at - 1);
        break;
      case "forward":
        goTo(page, page.at + 1);
        break;
      case "zoom":
        page.zoom = action.factor;
        break;
      case "mute":
        page.muted = action.muted;
        break;
      case "place":
        if (page) page.place = action.place;
        return;
      case "close":
        pages.delete(tab);
        return;
      default:
        return;
    }
    void tell(app, { type: "state", tab, state: state(pages.get(tab)) });
  };
  await context.exposeBinding("askShell", (source, command, payload) =>
    answer(source.page, command, payload),
  );
  await context.addInitScript(insideTheApp, overlay);
  const shell = {
    browser,
    context,
    asked,
    pages,
    keys: [],
    /** The windows of threads by name, which a check puts here. */
    threads: new Map(),
    tell,
    /** What the app asked of pages, without the places. */
    actions: (kind) =>
      asked.filter(({ command, action }) => command === "page" && action.do === kind),
    app: await context.newPage(),
    shown: () => [...pages].find(([, page]) => page.place?.shown),
  };
  await shell.app.goto(server.pairingUrl);
  return shell;
}
