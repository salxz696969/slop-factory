// The web app and the Rust window on one server with the same made-up data. Start it with
// `trial/compare/sandbox.sh node trial/look/stage.mjs`, then put `name.mjs` in the folder `look` of the compare
// folder: the body of an async function that gets the `tools` below. What it says with `out` lands in `name.out`.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import { folders, openStage, root, SIDES, sleep, start, stop } from "../compare/stage.mjs";
import { signIn } from "../compare/steps.mjs";

const repo = NodePath.resolve(import.meta.dirname, "../..");
const run = (command, ...args) =>
  NodeChildProcess.execFileSync(command, args.map(String), { encoding: "utf8" }).trim();
const jobs = NodePath.join(root, "look");
NodeFS.rmSync(jobs, { recursive: true, force: true });
NodeFS.mkdirSync(jobs, { recursive: true });
// The data is made anew, so a sign-in from before is of no use.
NodeFS.rmSync(NodePath.join(root, "rust-window"), { recursive: true, force: true });

process.env.DISPLAY = ":77";
start("Xvfb", [":77", "-screen", "0", "1440x900x24"], { log: "screen" });
const stage = await openStage({ sides: ["ts"] });
const it = stage.sides.ts;
await signIn(it);
await it.page.emulateMedia({ colorScheme: "dark", reducedMotion: "no-preference" });
const { page } = it;

const rust = {
  /** Starts the window anew. `size` is as in `--size`. */
  async start(size = "1440x900", program = process.env.RUST_WINDOW, ...more) {
    await stop(rust.child);
    const state = NodePath.join(root, "rust-window");
    if (!NodeFS.existsSync(NodePath.join(state, "window.json"))) {
      const pair = run(
        process.execPath,
        "apps/server/src/bin.ts",
        "pair",
        "--base-dir",
        folders("ts").home,
      );
      rust.link = /pair#token=([\w-]+)/.exec(pair)?.[1];
    }
    const address = `http://127.0.0.1:${SIDES.ts.server}`;
    const server = rust.link ? `${address}/pair#token=${rust.link}` : address;
    rust.link = undefined;
    program ??= NodePath.join(repo, "rust-ui/target/debug/slop-factory");
    rust.child = start(
      program,
      ["--server", server, "--state-dir", state, "--size", size, ...more],
      { log: "rust-window" },
    );
    for (let tries = 0; tries < 100; tries += 1) {
      await sleep(100);
      try {
        rust.window = run("xdotool", "search", "--onlyvisible", "--name", "Slop Factory")
          .split("\n")
          .at(-1);
        break;
      } catch {}
    }
    run("xdotool", "windowmove", rust.window, 0, 0);
    run("xdotool", "windowfocus", rust.window);
    await sleep(1500);
  },
  move: (x, y) => run("xdotool", "mousemove", x, y),
  click: (x, y, button = 1) => run("xdotool", "mousemove", x, y, "click", button),
  key: (...keys) => run("xdotool", "key", ...keys),
  type: (text) => run("xdotool", "type", "--delay", 5, text),
  shot: (file) => run("import", "-window", "root", file),
};
const file = (name) => NodePath.join(jobs, name);
const tools = {
  page,
  rust,
  sleep,
  stage,
  it,
  root,
  /** One picture of each, `<name>-web.png` and `<name>-rust.png`. */
  async both(name) {
    await page.screenshot({ path: file(`${name}-web.png`) });
    rust.shot(file(`${name}-rust.png`));
  },
  /** Pictures of the Rust window for some milliseconds after `act`, from the X server. */
  async film(name, act, milliseconds = 400, area = "1440x900") {
    const child = NodeChildProcess.spawn("ffmpeg", [
      "-y",
      "-loglevel",
      "error",
      "-f",
      "x11grab",
      "-framerate",
      "60",
      "-video_size",
      area,
      "-draw_mouse",
      "0",
      "-i",
      ":77",
      "-t",
      String(1 + milliseconds / 1000),
      file(`${name}-%03d.png`),
    ]);
    const ended = new Promise((resolve) => child.once("exit", resolve));
    await sleep(500);
    await act();
    await ended;
  },
};
console.log("ready");
let count = 0;
async function work(name) {
  const from = file(name);
  const code = NodeFS.readFileSync(from, "utf8");
  NodeFS.renameSync(from, file(`${name}.${++count}.done`));
  const lines = [];
  const out = (...parts) =>
    lines.push(parts.map((one) => (typeof one === "string" ? one : JSON.stringify(one))).join(" "));
  try {
    const AsyncFunction = (async () => {}).constructor;
    const names = [...Object.keys(tools), "out"];
    await new AsyncFunction(...names, code)(...Object.values(tools), out);
  } catch (error) {
    out(String(error.stack));
  }
  NodeFS.writeFileSync(file(`${name}.tmp`), `${lines.join("\n")}\n`);
  NodeFS.renameSync(file(`${name}.tmp`), from.replace(/\.mjs$/, ".out"));
}
let running = true;
process.on("SIGTERM", () => (running = false));
while (running) {
  for (const name of NodeFS.readdirSync(jobs).filter((name) => name.endsWith(".mjs")))
    await work(name);
  await sleep(50);
}
await stage.close();
process.exit(0);
