// Starts the TypeScript and the Rust server on two copies of the same made-up data, with the real
// web app in front of both. `run.mjs` and the scripts in `tries/` use it.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodeHttp from "node:http";
import * as NodeModule from "node:module";
import * as NodeNet from "node:net";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";

const repo = NodePath.resolve(import.meta.dirname, "../..");
// oxlint-disable-next-line t3code/no-global-process-runtime -- A standalone script has no Effect runtime.
const windows = NodeOS.platform() === "win32";
export const root = process.env.COMPARE_ROOT || NodePath.join(NodeOS.tmpdir(), "slop-compare");
export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const VITE = 5933;
// Both names have the same length, so paths and the text around them stay as wide.
export const SIDES = {
  ts: { name: "TypeScript", server: 13973, web: 5971 },
  rs: { name: "Rust", server: 13974, web: 5972 },
  el: { name: "Electron", server: 13975, web: 5973 },
};
/** What today's app is compared with. */
export const second = process.env.COMPARE_WITH === "electron" ? "el" : "rs";
export const folders = (side) => ({
  home: NodePath.join(root, side, "home"),
  data: NodePath.join(root, side, "home", "userdata"),
  project: NodePath.join(root, side, "work", "demo-shop"),
  other: NodePath.join(root, side, "work", "empty-folder"),
});

const children = new Set();
// Also after a crash, because a server that stays would keep the folder and the web app's lock.
process.on("exit", () => {
  for (const child of children) child.kill("SIGKILL");
});
export function start(command, args, options = {}) {
  NodeFS.mkdirSync(NodePath.join(root, "logs"), { recursive: true });
  const log = NodePath.join(root, "logs", `${options.log}.log`);
  const out = NodeFS.openSync(log, options.append ? "a" : "w");
  const child = NodeChildProcess.spawn(command, args, {
    cwd: options.cwd ?? repo,
    env: { ...process.env, ...options.env },
    stdio: ["ignore", out, out],
  });
  children.add(child);
  child.once("exit", () => children.delete(child));
  return Object.assign(child, { log });
}
export async function stop(child, signal = "SIGTERM") {
  if (!child || child.exitCode !== null || child.signalCode !== null) return;
  const gone = new Promise((resolve) => child.once("exit", resolve));
  child.kill(signal);
  const late = setTimeout(() => child.kill("SIGKILL"), 15_000);
  await gone;
  clearTimeout(late);
}
async function until(what, test, limit = 60_000) {
  for (const end = Date.now() + limit; Date.now() < end; await sleep(50)) {
    const found = await test();
    if (found) return found;
  }
  throw new Error(`waited too long for ${what}`);
}
const answers = (port, path = "/") =>
  fetch(`http://127.0.0.1:${port}${path}`).then(
    (response) => response.ok,
    () => false,
  );

/** Starts the built Electron app of the folder ELECTRON_APP, which starts its own server. */
async function startElectron(it) {
  if (!process.env.DISPLAY) {
    const display = `:${70 + (process.pid % 900)}`;
    start("Xvfb", [display, "-screen", "0", "1920x1200x24"], { log: "screen" });
    await until("the screen", () => NodeFS.existsSync(`/tmp/.X11-unix/X${display.slice(1)}`));
    process.env.DISPLAY = display;
  }
  const desktop = NodePath.join(process.env.ELECTRON_APP, "apps/desktop");
  const { _electron } = playwright();
  it.app = await _electron.launch({
    executablePath: NodePath.join(desktop, "node_modules/electron/dist/electron"),
    args: [desktop, "--no-sandbox", `--data-dir=${it.home}`, `--port=${it.server}`],
    cwd: it.project,
    timeout: 60_000,
  });
  it.running = it.app.process();
  children.add(it.running);
  it.running.once("exit", () => children.delete(it.running));
  const log = NodeFS.createWriteStream(NodePath.join(root, "logs/electron.log"), { flags: "a" });
  it.running.stdout?.pipe(log);
  it.running.stderr?.pipe(log);
  // The first window can be the splash.
  it.page = await until("the Electron window", async () => {
    for (const page of it.app.windows())
      if (
        await page
          .locator("[contenteditable=true], main")
          .count()
          .catch(() => 0)
      )
        return page;
  });
  it.context = it.app.context();
  it.context.setDefaultTimeout(5000);
  await it.page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await it.app.evaluate(({ BrowserWindow }, size) => {
    for (const window of BrowserWindow.getAllWindows())
      window.setContentSize(size.width, size.height);
  }, VIEW);
  it.start = `${new URL(it.page.url()).protocol}//${new URL(it.page.url()).host}/`;
  watch(it, it.page);
}
const playwright = () =>
  NodeModule.createRequire(process.env.PLAYWRIGHT_FROM || "/opt/node-tools/")("playwright");

/** Starts one server and gives its pairing code. */
export async function startServer(side, append = false) {
  const { data, home } = folders(side);
  const { server, web } = SIDES[side];
  const program = NodePath.join(
    repo,
    "rust/target/release",
    windows ? "slop-factory-server.exe" : "slop-factory-server",
  );
  // The proxy keeps the address the browser asked for, so the servers see one origin.
  const child =
    side === "ts"
      ? start(
          process.execPath,
          ["apps/server/src/bin.ts", "serve", "--base-dir", home, "--port", String(server)],
          {
            log: "server-ts",
            append,
            env: { T3CODE_TELEMETRY_ENABLED: "false", T3CODE_NO_BROWSER: "1" },
          },
        )
      : start(
          process.env.RUST_SERVER || program,
          [
            "serve",
            "--data-dir",
            data,
            "--port",
            String(server),
            "--web-origin",
            `http://127.0.0.1:${web}`,
          ],
          { log: "server-rs", append },
        );
  const from = append ? NodeFS.statSync(child.log).size : 0;
  await until(`the ${SIDES[side].name} server`, () => {
    if (child.exitCode !== null)
      throw new Error(
        `the ${SIDES[side].name} server stopped:\n${NodeFS.readFileSync(child.log, "utf8").slice(-2000)}`,
      );
    return answers(server, "/.well-known/t3/environment");
  });
  child.code = await until(
    "a pairing link",
    () => {
      // Counted in bytes, because the TypeScript server also prints a QR code.
      const text = NodeFS.readFileSync(child.log).subarray(from).toString("utf8");
      return [...text.matchAll(/pair#token=([\w-]+)/g)].at(-1)?.[1];
    },
    20_000,
  );
  return child;
}
export async function cookieOf(side, code) {
  const response = await fetch(`http://127.0.0.1:${SIDES[side].server}/api/auth/browser-session`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ credential: code }),
  });
  if (!response.ok) throw new Error(`pairing: ${response.status} ${await response.text()}`);
  return response.headers.getSetCookie()[0].split(";")[0];
}

/** One address per server that gives the web app of the one Vite server and that server's answers. */
function startProxy(side) {
  const { server, web } = SIDES[side];
  const target = (url) => (/^\/(api|oauth|\.well-known|ws|mcp)(\/|\?|$)/.test(url) ? server : VITE);
  const proxy = NodeHttp.createServer((request, response) => {
    const forward = NodeHttp.request(
      {
        host: "127.0.0.1",
        port: target(request.url),
        method: request.method,
        path: request.url,
        headers: request.headers,
      },
      (answer) => {
        response.writeHead(answer.statusCode, answer.rawHeaders);
        answer.pipe(response);
      },
    );
    forward.on("error", () => {
      if (response.headersSent) return response.destroy();
      response.writeHead(502).end();
    });
    response.on("close", () => forward.destroy());
    request.pipe(forward);
  });
  proxy.on("upgrade", (request, socket, head) => {
    const forward = NodeNet.connect(target(request.url), "127.0.0.1", () => {
      let text = `${request.method} ${request.url} HTTP/1.1\r\n`;
      for (let index = 0; index < request.rawHeaders.length; index += 2)
        text += `${request.rawHeaders[index]}: ${request.rawHeaders[index + 1]}\r\n`;
      forward.write(`${text}\r\n`);
      forward.write(head);
      forward.pipe(socket).pipe(forward);
    });
    forward.on("error", () => socket.destroy());
    socket.on("error", () => forward.destroy());
  });
  return new Promise((resolve) => proxy.listen(web, "127.0.0.1", () => resolve(proxy)));
}

function git(cwd, ...args) {
  const when = "2026-11-02T10:00:00Z";
  NodeChildProcess.execFileSync("git", args, {
    cwd,
    stdio: "ignore",
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: "Test",
      GIT_AUTHOR_EMAIL: "test@example.com",
      GIT_COMMITTER_NAME: "Test",
      GIT_COMMITTER_EMAIL: "test@example.com",
      GIT_AUTHOR_DATE: when,
      GIT_COMMITTER_DATE: when,
    },
  });
}
const PICTURE = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAA7UlEQVR42u2ZwQ3DMAhFE5Q5eupUPXWCDpMJOk6H6DCdoJGNAWPxuEb6/z9DJBLvt8dnW7lkW7wAAAAAAAAAAICZdXiIfl/Pf4/u59vWazdc5i5y+5HYAHRFt8UYBVBHt8KQ6ekHdWR6+kE1yZB+RFOSpFcrS570On1JlV7hUmkXijn+Xq8yHYg8/i5HvgeWAIifn3ZfRggAAAAAAADXvwYj1eLLCK0CED9FjY6VRiiyCe1exV7imCZ0uYirund65Qj5MSiUJczJSVOC/czVZIqroU75OzI1Rq5bynaS1PfErNMAAAAAAAAAUA7gBy6yVXvfb1a6AAAAAElFTkSuQmCC",
  "base64",
);
const PDF = `%PDF-1.4
1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj
4 0 obj<</Length 44>>stream
BT /F1 24 Tf 40 100 Td (Made-up order) Tj ET
endstream endobj
5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj
trailer<</Root 1 0 R>>
`;
/** A small made-up project with commits, a second branch and uncommitted changes. */
function makeProject(folder, empty) {
  const write = (name, content) => {
    const file = NodePath.join(folder, name);
    NodeFS.mkdirSync(NodePath.dirname(file), { recursive: true });
    NodeFS.writeFileSync(file, content);
  };
  NodeFS.mkdirSync(empty, { recursive: true });
  write(
    "README.md",
    "# Demo shop\n\nA **made-up** shop.\n\n- [x] cart\n- [ ] checkout\n\n![Logo](docs/logo.png)\n\n| Item | Price |\n| --- | --- |\n| Tea | 3 |\n",
  );
  write(
    "src/cart.ts",
    "export const total = (prices: number[]) =>\n  prices.reduce((sum, price) => sum + price, 0);\n",
  );
  write(
    "src/old-name.ts",
    "export const one = 1;\nexport const two = 2;\nexport const three = 3;\n",
  );
  write("src/unused.ts", "export const unused = true;\n");
  write("docs/logo.png", PICTURE);
  write("docs/order.pdf", PDF);
  write("package.json", '{\n  "name": "demo-shop",\n  "scripts": { "dev": "node server.js" }\n}\n');
  write(".gitignore", "node_modules\n");
  git(folder, "init", "-b", "main");
  git(folder, "add", "-A");
  git(folder, "commit", "-m", "Start the shop");
  write("src/checkout.ts", "export function checkout() {\n  return 'paid';\n}\n");
  git(folder, "add", "-A");
  git(folder, "commit", "-m", "Add the checkout");
  git(folder, "branch", "feature/coupons");
  write(
    "src/cart.ts",
    "export const total = (prices: number[], discount = 0) =>\n  prices.reduce((sum, price) => sum + price, 0) - discount;\n",
  );
  git(folder, "mv", "src/old-name.ts", "src/new-name.ts");
  git(folder, "rm", "-q", "src/unused.ts");
  write("notes.txt", "remember the milk\n");
}

function settingsFor() {
  const standin = (name) =>
    name === "claude"
      ? NodePath.join(import.meta.dirname, "claude.mjs")
      : NodePath.join(repo, "rust/standins", `${name}.mjs`);
  return {
    providers: {
      claudeAgent: { enabled: true, binaryPath: standin("claude") },
      codex: { enabled: true, binaryPath: standin("codex") },
    },
    providerInstances: {
      claudeAgent: {
        driver: "claudeAgent",
        enabled: true,
        config: { binaryPath: standin("claude") },
      },
      codex: { driver: "codex", enabled: true, config: { binaryPath: standin("codex") } },
    },
  };
}

/** Makes the data once, with the TypeScript server, and keeps it for later runs. */
async function makeSeed() {
  const seed = NodePath.join(root, "seed");
  if (NodeFS.existsSync(NodePath.join(seed, "done"))) return seed;
  NodeFS.rmSync(seed, { recursive: true, force: true });
  NodeFS.rmSync(NodePath.join(root, "ts"), { recursive: true, force: true });
  const { data, project, other } = folders("ts");
  NodeFS.mkdirSync(data, { recursive: true });
  NodeFS.writeFileSync(
    NodePath.join(data, "settings.json"),
    JSON.stringify(settingsFor(), null, 2),
  );
  makeProject(project, other);
  const server = await startServer("ts");
  const cookie = await cookieOf("ts", server.code);
  const drive = (args, env) =>
    new Promise((resolve, reject) => {
      const child = start(
        process.execPath,
        [
          "rust/standins/drive.mjs",
          String(SIDES.ts.server),
          cookie,
          NodePath.join(data, "statev2.sqlite"),
          NodePath.join(root, "seed-events"),
          ...args,
        ],
        { log: `seed-${env.PROVIDERS}`, env: { WORKERS: "1", ...env } },
      );
      child.once("exit", (code) =>
        code ? reject(new Error(NodeFS.readFileSync(child.log, "utf8"))) : resolve(),
      );
    });
  await drive(["echo"], { PROVIDERS: "claudeAgent" });
  await drive(["tools", "todo", "error", "actions"], {
    PROVIDERS: "claudeAgent",
    PROJECT: project,
  });
  await drive(["echo", "tools", "question"], { PROVIDERS: "codex", PROJECT: project });
  const long = start(
    process.execPath,
    [
      "trial/compare/long-thread.mjs",
      String(SIDES.ts.server),
      cookie,
      NodePath.join(data, "statev2.sqlite"),
      project,
    ],
    { log: "seed-long" },
  );
  await new Promise((resolve) => long.once("exit", resolve));
  if (long.exitCode) throw new Error(NodeFS.readFileSync(long.log, "utf8"));
  await stop(server);
  NodeFS.cpSync(NodePath.join(root, "ts"), seed, { recursive: true });
  NodeFS.writeFileSync(NodePath.join(seed, "done"), "");
  return seed;
}

/** Moves everything that happened in a thread some days back. */
function makeOld(data, title, days) {
  const db = new NodeSqlite.DatabaseSync(NodePath.join(data, "statev2.sqlite"));
  const thread = db
    .prepare("SELECT thread_id AS id FROM orchestration_v2_projection_threads WHERE title = ?")
    .get(title);
  if (!thread) throw new Error(`no thread "${title}" in the made-up data`);
  const earlier = (text) =>
    text.replaceAll(/\d{4}-\d\d-\d\dT[\d:.]+Z/g, (time) =>
      new Date(Date.parse(time) - days * 86_400_000).toISOString(),
    );
  const triggers = db.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'trigger'").all();
  for (const { name } of triggers) db.exec(`DROP TRIGGER "${name}"`);
  for (const { name, key } of db
    .prepare(
      "SELECT m.name, c.name AS key FROM sqlite_master m JOIN pragma_table_info(m.name) c ON c.name IN ('thread_id', 'stream_id') WHERE m.type = 'table'",
    )
    .all()) {
    for (const { name: column } of db
      .prepare(`SELECT name FROM pragma_table_info('${name}')`)
      .all()) {
      const values = db
        .prepare(`SELECT DISTINCT "${column}" AS value FROM "${name}" WHERE "${key}" = ?`)
        .all(thread.id);
      for (const { value } of values)
        if (typeof value === "string" && earlier(value) !== value)
          db.prepare(
            `UPDATE "${name}" SET "${column}" = ? WHERE "${key}" = ? AND "${column}" = ?`,
          ).run(earlier(value), thread.id, value);
    }
  }
  for (const { sql } of triggers) db.exec(sql);
  db.close();
}

/** A copy of the seed for one side, with every path in its database changed to that side's. */
export function copySeed(seed, side) {
  const folder = NodePath.join(root, side);
  NodeFS.rmSync(folder, { recursive: true, force: true });
  NodeFS.cpSync(seed, folder, { recursive: true });
  makeOld(folders(side).data, "give an error", 10);
  makeOld(folders(side).data, "make a todo", 45);
  if (side === "ts") return;
  const db = new NodeSqlite.DatabaseSync(NodePath.join(folders(side).data, "statev2.sqlite"));
  const from = NodePath.join(root, "ts") + NodePath.sep;
  const to = folder + NodePath.sep;
  const inJson = (text) => JSON.stringify(text).slice(1, -1);
  const triggers = db.prepare("SELECT name, sql FROM sqlite_master WHERE type = 'trigger'").all();
  for (const { name } of triggers) db.exec(`DROP TRIGGER "${name}"`);
  db.exec("PRAGMA foreign_keys = OFF");
  for (const { name } of db
    .prepare("SELECT name FROM pragma_table_list WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
    .all()) {
    for (const column of db
      .prepare(`SELECT name FROM pragma_table_xinfo('${name}') WHERE hidden = 0`)
      .all()) {
      const field = `"${column.name}"`;
      for (const [a, b] of new Map([
        [from, to],
        [inJson(from), inJson(to)],
      ])) {
        db.prepare(
          `UPDATE "${name}" SET ${field} = replace(${field}, ?, ?) WHERE typeof(${field}) = 'text' AND instr(${field}, ?)`,
        ).run(a, b, a);
      }
    }
  }
  for (const { sql } of triggers) db.exec(sql);
  db.close();
}

const VIEW = { width: 1440, height: 900 };
/** A browser profile of its own, signed in when it gets the cookies of another one. */
export async function newContext(browser, side, cookies = []) {
  const context = await browser.newContext({
    viewport: VIEW,
    colorScheme: "dark",
    locale: "en-US",
    timezoneId: "UTC",
    reducedMotion: "reduce",
    baseURL: `http://127.0.0.1:${SIDES[side].web}`,
    permissions: ["clipboard-read", "clipboard-write"],
  });
  context.setDefaultTimeout(5000);
  context.setDefaultNavigationTimeout(45_000);
  await context.addCookies(cookies);
  return context;
}
export async function openStage({ sides = ["ts", second], fresh = false } = {}) {
  NodeFS.mkdirSync(root, { recursive: true });
  if (fresh) NodeFS.rmSync(NodePath.join(root, "seed"), { recursive: true, force: true });
  const vite = start(
    process.execPath,
    [
      NodePath.join(NodeFS.realpathSync(NodePath.join(repo, "node_modules/vite-plus")), "bin/vp"),
      "dev",
    ],
    {
      log: "vite",
      cwd: NodePath.join(repo, "apps/web"),
      env: { PORT: String(VITE), T3CODE_SINGLE_ORIGIN_DEV: "1", T3CODE_DEV_WEB_HOST: "127.0.0.1" },
    },
  );
  const seed = await makeSeed();
  for (const side of sides) copySeed(seed, side);
  // A real window shows its scrollbars.
  const browser = await playwright().chromium.launch({ ignoreDefaultArgs: ["--hide-scrollbars"] });
  const stage = { browser, vite, sides: {} };
  await Promise.all([
    until("the web app", () => answers(VITE, "/")),
    ...sides.map(async (side) => {
      if (side === "el") {
        const it = { side, ...SIDES[side], ...folders(side), problems: [], frames: [] };
        stage.sides[side] = it;
        it.restart = async (signal) => {
          await stop(it.running, signal);
          await startElectron(it);
        };
        return startElectron(it);
      }
      const server = await startServer(side);
      const proxy = await startProxy(side);
      const context = await newContext(browser, side);
      const page = await context.newPage();
      const it = (stage.sides[side] = {
        side,
        ...SIDES[side],
        ...folders(side),
        server,
        proxy,
        context,
        page,
        problems: [],
        frames: [],
      });
      watch(it, page);
    }),
  ]);
  stage.close = async () => {
    await browser.close();
    for (const side of Object.values(stage.sides)) {
      side.proxy?.close();
      side.proxy?.closeAllConnections();
    }
    await Promise.all([...children].map((child) => stop(child)));
  };
  return stage;
}

/** Writes down the errors and WebSocket messages of a page. */
export function watch(it, page) {
  page.on("pageerror", (error) => it.problems.push(`error: ${error.message}`));
  page.on("console", (message) => {
    if (message.type() === "error") it.problems.push(`console: ${message.text().slice(0, 600)}`);
  });
  page.on("response", (answer) => {
    if (answer.status() >= 400 && !answer.url().includes("/ws?"))
      it.problems.push(
        `${answer.status()} ${answer.request().method()} ${answer.url().slice(0, 300)}`,
      );
  });
  page.on("websocket", (socket) => {
    if (!socket.url().includes("/ws?")) return;
    let parts = "";
    const add = (from, payload) => {
      let text = String(payload);
      if (text[0] === "\u001e") return void (parts += text.slice(1));
      text = parts + text;
      parts = "";
      try {
        for (const frame of [JSON.parse(text)].flat())
          it.frames.push({ from, at: Date.now(), frame });
      } catch {}
    };
    socket.on("framesent", ({ payload }) => add("app", payload));
    socket.on("framereceived", ({ payload }) => add("server", payload));
  });
}
