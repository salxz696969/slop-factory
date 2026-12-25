// Keeps today's app and the Rust only window open on two copies of the same made-up data.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import {
  copySeed,
  folders,
  newContext,
  openStage,
  root,
  sleep,
  start,
  stop,
  watch,
} from "./stage.mjs";
import { signIn, tools } from "./steps.mjs";

const USAGE = `For Linux with Xvfb, xdotool and ImageMagick:
  trial/compare/sandbox.sh env RUST_WINDOW=<built program of rust-ui> node trial/compare/rust-window.mjs
Then put name.mjs in the folder "jobs" of the compare folder:
  export default async ({ web, page, ui, both, sleep, log }) => { ... }
Its output lands in name.out, its pictures in "pairs": today's app left, the Rust window right.`;
if (!process.env.RUST_WINDOW) {
  console.error(USAGE);
  process.exit(1);
}
const DISPLAY = ":77";
const env = { ...process.env, DISPLAY };
const run = (command, ...args) =>
  new Promise((resolve, reject) =>
    NodeChildProcess.execFile(command, args, { env, timeout: 20_000 }, (error, out) =>
      error ? reject(error) : resolve(out.trim()),
    ),
  );
const pairs = NodePath.join(root, "pairs");
const jobs = NodePath.join(root, "jobs");
for (const folder of [pairs, jobs]) {
  NodeFS.rmSync(folder, { recursive: true, force: true });
  NodeFS.mkdirSync(folder, { recursive: true });
}
start("Xvfb", [DISPLAY, "-screen", "0", "1920x1200x24"], { log: "screen" });
const stage = await openStage({ sides: ["ts"], fresh: process.argv.includes("--fresh") });
copySeed(NodePath.join(root, "seed"), "rs");
const main = stage.sides.ts;
await signIn(main);

const ui = {
  ...folders("rs"),
  sleep,
  child: undefined,
  id: undefined,
  async open(...more) {
    ui.child = start(
      process.env.RUST_WINDOW,
      ["--data-dir", ui.data, "--port", "14073", "--size", "1440x900", ...more],
      { log: "window", append: true, env },
    );
    for (const end = Date.now() + 20_000; Date.now() < end; await sleep(200)) {
      ui.id = (await ui.windows()).at(-1);
      if (ui.id) break;
    }
    await ui.focus();
  },
  windows: () =>
    run("xdotool", "search", "--onlyvisible", "--name", "Slop Factory").then(
      (text) => text.split("\n").filter(Boolean),
      () => [],
    ),
  focus: () => run("xdotool", "windowfocus", "--sync", ui.id).catch(() => undefined),
  /** Keys in the words of xdotool, such as ctrl+shift+p. */
  async key(...keys) {
    for (const key of keys) {
      await run("xdotool", "key", "--clearmodifiers", key);
      await sleep(120);
    }
  },
  type: (text, delay = 12) => run("xdotool", "type", "--delay", String(delay), "--", text),
  move: (x, y) => run("xdotool", "mousemove", "--window", ui.id, String(x), String(y)),
  async click(x, y, button = 1) {
    await ui.move(x, y);
    await sleep(150);
    await run("xdotool", "click", String(button));
    await sleep(200);
  },
  scroll: (count) =>
    run(
      "xdotool",
      "click",
      "--repeat",
      String(Math.abs(count)),
      "--delay",
      "30",
      count > 0 ? "5" : "4",
    ),
  shot: (file, id = ui.id) => run("import", "-window", id, file),
  stop: (signal) => stop(ui.child, signal),
};
await ui.open();
console.log("ready");

/** The profile of the web app that the scripts share, unless one asks for a new one. */
let web;
async function freshWeb() {
  await web?.context.close();
  const context = await newContext(stage.browser, "ts", await main.context.cookies());
  const page = await context.newPage();
  const it = { ...main, context, page, problems: [], frames: [], looks: [] };
  watch(it, page);
  await page.goto("/");
  await page.getByRole("banner", { name: "Projects in this window" }).waitFor({ timeout: 45_000 });
  web = Object.assign(tools(it), { it, page, context, project: main.project, data: main.data });
  return web;
}
await freshWeb();
const names = { Control: "ctrl", Shift: "shift", Alt: "alt", Enter: "Return", ArrowUp: "Up" };
Object.assign(names, { ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right" });
Object.assign(names, { Backspace: "BackSpace", ",": "comma", ".": "period", "/": "slash" });
Object.assign(names, { "[": "bracketleft", "]": "bracketright", "\\": "backslash", " ": "space" });
Object.assign(names, {
  PageUp: "Prior",
  PageDown: "Next",
  "`": "grave",
  "=": "equal",
  "-": "minus",
});
const both = {
  async look(name, wait = 700) {
    await sleep(wait);
    const files = ["web", "rust"].map((side) => NodePath.join(pairs, `${name}-${side}.png`));
    await Promise.all([
      web.page.screenshot({ path: files[0], animations: "disabled" }),
      ui.shot(files[1]),
    ]);
    await run("convert", ...files, "+append", NodePath.join(pairs, `${name}.png`));
  },
  /** Keys in the words of Playwright, such as Control+Shift+p. */
  async key(...keys) {
    for (const key of keys)
      await Promise.all([
        web.page.keyboard.press(key),
        ui.key(key.replaceAll(/[^+]+/g, (part) => names[part] ?? part)),
      ]);
  },
  type: (text) => Promise.all([web.page.keyboard.type(text, { delay: 12 }), ui.type(text)]),
  /** Clicks something of the web app, and the same place of the Rust window. */
  async click(locator, button = "left") {
    const box = await locator.first().boundingBox();
    if (!box) throw new Error(`not on the screen: ${locator}`);
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    await locator.first().click({ button });
    await ui.click(Math.round(x), Math.round(y), button === "left" ? 1 : 3);
    return [Math.round(x), Math.round(y)];
  },
  /** Clicks the same place in both. */
  async at(x, y, button = "left") {
    await web.page.mouse.click(x, y, { button });
    await ui.click(x, y, button === "left" ? 1 : 3);
  },
  async hover(x, y) {
    await web.page.mouse.move(x, y);
    await ui.move(x, y);
  },
};

let running = true;
process.on("SIGTERM", () => (running = false));
let count = 0;
while (running) {
  await sleep(100);
  const name = NodeFS.readdirSync(jobs).find((file) => file.endsWith(".mjs"));
  if (!name) continue;
  const work = NodePath.join(jobs, `${name}.${++count}.run`);
  NodeFS.renameSync(NodePath.join(jobs, name), work);
  const out = [];
  const log = (...values) =>
    out.push(values.map((it) => (typeof it === "string" ? it : JSON.stringify(it))).join(" "));
  web.it.problems.length = 0;
  try {
    const code = Buffer.from(`${NodeFS.readFileSync(work, "utf8")}\n// ${count}`);
    const script = await import(`data:text/javascript;base64,${code.toString("base64")}`);
    await script.default({ web, page: web.page, ui, both, sleep, log, freshWeb, stage, run });
  } catch (error) {
    log(`FAILED ${String(error.stack).slice(0, 900)}`);
    await both.look(`failed-${name.replace(".mjs", "")}`, 0).catch(() => undefined);
  }
  NodeFS.writeFileSync(NodePath.join(jobs, name.replace(/\.mjs$/, ".tmp")), `${out.join("\n")}\n`);
  NodeFS.renameSync(
    NodePath.join(jobs, name.replace(/\.mjs$/, ".tmp")),
    NodePath.join(jobs, name.replace(/\.mjs$/, ".out")),
  );
}
await ui.stop();
await stage.close();
process.exit(0);
