#!/usr/bin/env node
// Measures the TypeScript and the Rust server the same way: the same data, steps, stand-in agents
// and machine, as release builds. Works on Linux and Windows. How to use it: `node trial/bench.mjs`.
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodeOS from "node:os";
import * as NodePath from "node:path";
import * as NodeSqlite from "node:sqlite";
import * as NodeUtil from "node:util";
import { connect } from "../rust/standins/client.mjs";

const root = NodePath.resolve(import.meta.dirname, "..");
const windows = process.env.OS === "Windows_NT";
const { values: options } = NodeUtil.parseArgs({
  options: {
    data: { type: "string" },
    runs: { type: "string", default: "5" },
    only: { type: "string", default: "typescript,typescript-less,rust" },
    idle: { type: "string", default: "15" },
    stream: { type: "string", default: "8" },
    use: { type: "string", default: "0" },
    rust: {
      type: "string",
      default: NodePath.join(
        root,
        `rust/target/release/slop-factory-server${windows ? ".exe" : ""}`,
      ),
    },
    out: { type: "string" },
    driver: { type: "string", default: "codex" },
  },
});
if (!options.data) {
  console.log(`Usage: node trial/bench.mjs --data <folder with a userdata folder in it> [options]
  Never give it the folder you work in. Make one with rust/bench/make-data.mjs. It is only copied.
  First: cd apps/server && vp pack, and cd rust && cargo build --release
  --runs 5         how often each server runs; the middle result counts
  --only rust      only these: typescript, typescript-less (without what a setting turns off), rust
  --idle 300       seconds of doing nothing (default 15)
  --stream 8       seconds to watch 1, 3 and 10 replies
  --use 60         also measure after this many minutes of use, to find memory that is never freed
  --driver codex   which stand-in answers: codex (one program for all threads) or claudeAgent
  --rust <file>    the Rust server to measure
  --out <file>     also write all numbers as JSON`);
  process.exit(1);
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const middle = (list) => list.toSorted((a, b) => a - b)[Math.floor(list.length / 2)];
const uuid = () => NodeCrypto.randomUUID();
const work = NodeFS.mkdtempSync(NodePath.join(NodeOS.tmpdir(), "slop-bench-"));
const cli = NodePath.join(root, "apps/server/dist/bin.mjs");
const MODELS = { codex: "gpt-6-luna", claudeAgent: "claude-sonnet-5-6" };

// What the settings can turn off of the parts that Rust does not have.
const LESS = {
  enableProviderUpdateChecks: false,
  enableAgentBrowserAccess: false,
  enablePreviewTunnel: false,
  enableAgentDeviceAccess: false,
  enableDeviceSupport: false,
  workflowsEnabled: false,
  mcpGatewayEnabled: false,
  promptSuggestionsEnabled: false,
  backgroundCompactionEnabled: false,
  guestSharingEnabled: false,
  keepAwakeWhileAgentsWork: false,
  automaticGitFetchInterval: 0,
  backgroundActivityProfile: "battery-saver",
};
const OTHER_AGENTS = ["cursor", "grok", "opencode", "antigravity", "kiro", "pi", "muse", "fx"];
const typescript = (base, port) => ({
  command: process.execPath,
  args: [cli, "serve", "--no-browser", "--base-dir", base, "--port", String(port)],
});
const SERVERS = {
  typescript: { port: 16781, start: typescript, settings: {} },
  "typescript-less": { port: 16782, start: typescript, settings: LESS },
  rust: {
    port: 16783,
    start: (base, port) => ({
      command: options.rust,
      args: ["--data-dir", NodePath.join(base, "userdata"), "--port", String(port)],
    }),
    settings: {},
  },
};

/** A program that starts a stand-in, made the way npm makes them. */
function agent(name) {
  const script = NodePath.join(root, "rust/standins", `${name}.mjs`);
  const file = NodePath.join(work, windows ? `${name}.cmd` : name);
  NodeFS.writeFileSync(
    file,
    windows
      ? `@"${process.execPath}" "${script}" %*\r\n`
      : `#!/bin/sh\nexec "${process.execPath}" "${script}" "$@"\n`,
    { mode: 0o755 },
  );
  return file;
}
const agents = { codex: agent("codex"), claudeAgent: agent("claude") };

function prepare(name) {
  const base = NodePath.join(work, name);
  NodeFS.cpSync(NodePath.join(options.data, "userdata"), NodePath.join(base, "userdata"), {
    recursive: true,
  });
  // The accounts only, so that nothing else of the data's settings changes the result.
  const instances = Object.fromEntries(
    Object.entries(agents).map(([driver, binaryPath]) => [
      driver,
      { driver, enabled: true, config: { binaryPath } },
    ]),
  );
  if (name === "typescript-less")
    for (const driver of OTHER_AGENTS) instances[driver] = { driver, enabled: false };
  NodeFS.writeFileSync(
    NodePath.join(base, "userdata/settings.json"),
    JSON.stringify({ ...SERVERS[name].settings, providerInstances: instances }, null, 2),
  );
  return base;
}

/** Every process: its parent, command line, memory in bytes, CPU in ms and bytes written. */
function processes() {
  if (windows) {
    const script =
      "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,CommandLine,WorkingSetSize,PrivatePageCount,KernelModeTime,UserModeTime,WriteTransferCount | ConvertTo-Json -Compress";
    const shown = NodeChildProcess.execFileSync(
      "powershell.exe",
      ["-NoProfile", "-Command", script],
      {
        maxBuffer: 64 * 1024 * 1024,
        encoding: "utf8",
      },
    );
    return JSON.parse(shown).map((entry) => ({
      pid: entry.ProcessId,
      parent: entry.ParentProcessId,
      line: entry.CommandLine ?? entry.Name,
      total: Number(entry.WorkingSetSize),
      own: Number(entry.PrivatePageCount),
      cpu: (Number(entry.KernelModeTime) + Number(entry.UserModeTime)) / 10_000,
      written: Number(entry.WriteTransferCount),
    }));
  }
  const all = [];
  for (const name of NodeFS.readdirSync("/proc")) {
    if (!/^\d+$/.test(name)) continue;
    const read = (file) => NodeFS.readFileSync(`/proc/${name}/${file}`, "utf8");
    try {
      const stat = read("stat").split(") ").at(-1).split(" ");
      const number = (text, field) =>
        Number(new RegExp(`^${field}:\\s+(\\d+)`, "m").exec(text)?.[1] ?? 0);
      const entry = {
        pid: Number(name),
        parent: Number(stat[1]),
        line: read("cmdline").replaceAll("\0", " "),
        cpu: (Number(stat[11]) + Number(stat[12])) * 10,
        memory: () => {
          const rollup = read("smaps_rollup");
          entry.total = number(rollup, "Pss") * 1024;
          // As on Windows: without files that are mapped, which the system can drop at any time.
          entry.own = (number(rollup, "Private_Dirty") + number(rollup, "SwapPss")) * 1024;
          entry.written = number(read("io"), "wchar");
        },
      };
      all.push(entry);
    } catch {}
  }
  return all;
}

/** The server with its helpers, the agents and the shells of terminals, each added up. */
function look(pid) {
  const all = processes();
  const sum = () => ({ own: 0, total: 0, cpu: 0, written: 0, count: 0 });
  const found = { server: sum(), agents: sum(), shells: sum() };
  const visit = (entry, kind) => {
    if (kind === "server" && entry.pid !== pid) {
      if (/standins|codex|claude/i.test(entry.line)) kind = "agents";
      else if (/^\S*\b(bash|zsh|sh|pwsh|powershell|cmd)(\.exe)?\b/i.test(entry.line))
        kind = "shells";
    }
    try {
      entry.memory?.();
      for (const name of ["own", "total", "cpu", "written"]) found[kind][name] += entry[name];
      found[kind].count += 1;
    } catch {}
    for (const child of all) if (child.parent === entry.pid) visit(child, kind);
  };
  const first = all.find((entry) => entry.pid === pid);
  if (!first) throw new Error("the server is gone");
  visit(first, "server");
  return found;
}

const env = { ...process.env, T3CODE_TELEMETRY_ENABLED: "false", T3CODE_NO_BROWSER: "1" };
for (const name of ["T3CODE_HOME", "T3CODE_PORT", "STANDIN_LOG", "CLAUDECODE"]) delete env[name];

async function launch(name, base) {
  const { port, start } = SERVERS[name];
  const { command, args } = start(base, port);
  const begun = performance.now();
  const child = NodeChildProcess.spawn(command, args, {
    env,
    cwd: work,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let said = "";
  child.stdout.on("data", (chunk) => (said = (said + chunk).slice(-20_000)));
  child.stderr.on("data", (chunk) => (said = (said + chunk).slice(-20_000)));
  const ended = new Promise((resolve) => child.once("exit", resolve));
  const stop = async () => {
    child.kill();
    await Promise.race([ended, sleep(15_000).then(() => child.kill("SIGKILL"))]);
    await ended;
  };
  const alive = () => {
    if (child.exitCode !== null) throw new Error(`${name} stopped:\n${said.slice(-2000)}`);
  };
  return { child, port, begun, stop, alive, said: () => said };
}

/** Waits until a server has nothing more to do: 5 seconds in a row with hardly any CPU. */
async function calm(server) {
  let before = look(server.child.pid).server.cpu;
  for (let quiet = 0, tries = 0; quiet < 5; tries++) {
    if (tries > 300) throw new Error("The server is still busy after 5 minutes.");
    await sleep(1_000);
    const now = look(server.child.pid).server.cpu;
    quiet = now - before < 100 ? quiet + 1 : 0;
    before = now;
  }
}

/** Signs in with the one-time link a server prints, as a browser does. */
async function signIn(name, base) {
  const server = await launch(name, base);
  for (let tries = 0; ; tries++) {
    server.alive();
    if (/using defaults/.test(server.said())) throw new Error(`${name} does not take its settings`);
    const credential = /token=([A-Za-z0-9]{8,})/.exec(server.said())?.[1];
    if (credential) {
      const origin = `http://127.0.0.1:${server.port}`;
      const answer = await fetch(`${origin}/api/auth/browser-session`, {
        method: "POST",
        headers: { "content-type": "application/json", origin },
        body: JSON.stringify({ credential }),
      }).catch(() => undefined);
      if (answer?.ok) {
        const cookie = answer.headers.get("set-cookie").split(";")[0];
        // The first start also looks for agents, archives old threads and tidies up, which later
        // starts do not repeat.
        await sleep(6_000);
        await calm(server);
        await server.stop();
        return cookie;
      }
    }
    if (tries > 600) throw new Error(`${name} gave no link:\n${server.said().slice(-2000)}`);
    await sleep(100);
  }
}

const first = (client, tag, payload) =>
  new Promise((resolve, reject) => {
    const begun = performance.now();
    client
      .call(tag, { ...payload, requestCompletionMarker: true }, (value) => {
        if (value.kind === "synchronized") resolve(performance.now() - begun);
      })
      .catch(reject);
  });

async function timed(server, cookie, count, tag, payload) {
  const times = [];
  for (let index = 0; index < count; index++) {
    const client = await connect(server.port, cookie);
    times.push(await first(client, tag, payload));
    client.close();
  }
  return middle(times);
}

/** A thread that this window has open, with what its last message says. */
class Thread {
  constructor(client, project) {
    Object.assign(this, { client, project, id: uuid(), text: "", waiting: undefined });
    this.model = { instanceId: options.driver, model: MODELS[options.driver] };
  }
  watch() {
    this.client
      .call("orchestration.subscribeThread", { threadId: this.id }, (value) => {
        const turns = value.projection?.turnItems ?? [];
        for (const item of turns) this.saw(item);
        const event = value.event ?? value;
        if (event.type === "turn-item.updated") this.saw(event.payload);
      })
      .catch(() => {});
  }
  saw(item) {
    if (item.type === "assistant_message" && item.status === "completed") this.waiting?.(item.text);
    if (item.type === "error") this.failed?.(item.failure?.message ?? item.title);
  }
  /** Sends a message and waits for the last word of the answer. */
  async say(text, last) {
    const begun = performance.now();
    let limit;
    const done = new Promise((resolve, reject) => {
      this.waiting = (said) => said.trimEnd().endsWith(last) && resolve();
      this.failed = (why) => reject(new Error(`No reply to "${text}": ${why}`));
      limit = setTimeout(() => this.failed("nothing for a minute"), 60_000);
    }).finally(() => clearTimeout(limit));
    done.catch(() => {});
    const message = { messageId: uuid(), text, attachments: [] };
    if (!this.open) {
      this.open = true;
      await this.client.call("orchestration.launchThread", {
        commandId: uuid(),
        creationSource: "web",
        threadId: this.id,
        projectId: this.project,
        title: text,
        generateTitle: false,
        modelSelection: this.model,
        runtimeMode: "full-access",
        interactionMode: "default",
        workspaceStrategy: { type: "root" },
        initialMessage: message,
      });
      this.watch();
    } else {
      await this.client.call("orchestration.dispatchCommand", {
        type: "message.dispatch",
        commandId: uuid(),
        threadId: this.id,
        createdBy: "user",
        creationSource: "web",
        ...message,
        modelSelection: this.model,
        dispatchMode: { type: "start_immediately" },
        deliveryIntent: "auto",
      });
    }
    await done;
    return performance.now() - begun;
  }
}

const MB = 1024 * 1024;

/** Looks at the server for a while. CPU is in ms for each second. */
async function watch(server, seconds, out, label) {
  const before = look(server.child.pid);
  const begun = performance.now();
  const seen = [];
  // On Windows each look costs a second of one core, so there are only a few.
  const pause = windows ? Math.max(2_000, (seconds * 1000) / 4) : 500;
  while (performance.now() - begun < seconds * 1000) {
    await sleep(Math.min(pause, seconds * 1000));
    seen.push(look(server.child.pid));
  }
  const spent = (performance.now() - begun) / 1000;
  const last = seen.at(-1);
  out[`${label}: own memory, MB`] = middle(seen.map((one) => one.server.own)) / MB;
  out[`${label}: total memory, MB`] = middle(seen.map((one) => one.server.total)) / MB;
  out[`${label}: CPU, ms per second`] = (last.server.cpu - before.server.cpu) / spent;
  out[`${label}: processes of the server`] = last.server.count;
  if (last.agents.count) {
    out[`${label}: (agents: total memory, MB)`] = middle(seen.map((one) => one.agents.total)) / MB;
  }
  if (last.shells.count) {
    out[`${label}: (shells: total memory, MB)`] = middle(seen.map((one) => one.shells.total)) / MB;
  }
}

async function measure(name, base, cookie, long, minutes) {
  const out = {};
  const server = await launch(name, base);
  try {
    let client;
    for (;;) {
      server.alive();
      try {
        client = await connect(server.port, cookie);
        break;
      } catch {
        await sleep(5);
      }
    }
    await first(client, "orchestration.subscribeShell", {});
    out["start to the first list, ms"] = performance.now() - server.begun;
    await sleep(8_000);
    await watch(server, Number(options.idle), out, "idle");

    out["list of threads, ms"] = await timed(
      server,
      cookie,
      15,
      "orchestration.subscribeShell",
      {},
    );
    out["long thread, last turns, ms"] = await timed(
      server,
      cookie,
      15,
      "orchestration.subscribeThread",
      { threadId: long, acceptBoundedSnapshot: true },
    );
    out["long thread, all of it, ms"] = await timed(
      server,
      cookie,
      5,
      "orchestration.subscribeThread",
      { threadId: long },
    );

    const { projectId } = await client.call("projects.ensureScratch", {});
    const thread = new Thread(client, projectId);
    out["first message, agent starts, ms"] = await thread.say("hi", "hi");
    await sleep(700);
    const before = look(server.child.pid).server.written;
    const times = [];
    for (let index = 0; index < 10; index++) {
      times.push(await thread.say(`hi ${index}`, `hi ${index}`));
      await sleep(300);
    }
    out["message until its last word, ms"] = middle(times);
    out["written for one message, KB"] =
      (look(server.child.pid).server.written - before) / times.length / 1024;

    for (const count of [1, 3, 10]) {
      const seconds = Number(options.stream);
      const threads = Array.from({ length: count }, () => new Thread(client, projectId));
      const words = Math.ceil((seconds + 4) * 40);
      const replies = threads.map((one) => one.say(`stream ${words} 25`, "finished."));
      await sleep(2_000);
      await watch(server, seconds, out, `${count} ${count === 1 ? "reply" : "replies"} streaming`);
      await Promise.all(replies);
      await sleep(1_000);
    }

    const terminal = { threadId: thread.id, terminalId: "bench" };
    await client.call("terminal.open", { ...terminal, cwd: work, cols: 120, rows: 30 });
    let printed = 0;
    client
      .call("terminal.attach", { ...terminal, cwd: work }, (value) => {
        printed += JSON.stringify(value).length;
      })
      .catch(() => {});
    const code =
      "let n=0;const t=setInterval(()=>{let s='';for(let i=0;i<500;i++)s+='line '+n+++' of a long output\\n';process.stdout.write(s);if(n>=150000)clearInterval(t)},20)";
    NodeFS.writeFileSync(NodePath.join(work, "print.cjs"), code);
    await sleep(1_000);
    await client.call("terminal.write", {
      ...terminal,
      data: `node print.cjs\r`,
    });
    await sleep(500);
    await watch(server, 5, out, "terminal printing 25,000 lines a second");
    out["terminal: shown, MB"] = printed / MB;
    await client.call("terminal.close", terminal).catch(() => {});

    if (minutes > 0) {
      await sleep(5_000);
      await watch(server, 10, out, "before the long use");
      const end = Date.now() + minutes * 60_000;
      const users = Array.from({ length: 3 }, () => new Thread(client, projectId));
      await Promise.all(
        users.map(async (user) => {
          for (let turn = 0; Date.now() < end; turn++) {
            await user.say(
              turn % 5 ? `stream 200 10` : "use tools",
              turn % 5 ? "finished." : "two",
            );
            await sleep(500);
          }
        }),
      );
      await sleep(5_000);
      await watch(server, 10, out, `after ${minutes} minutes of use`);
    }
    client.close();
  } finally {
    await server.stop();
  }
  return out;
}

const sizeOf = (path) => {
  const info = NodeFS.statSync(path, { throwIfNoEntry: false });
  if (!info) return 0;
  if (!info.isDirectory()) return info.size;
  return NodeFS.readdirSync(path).reduce((sum, name) => sum + sizeOf(NodePath.join(path, name)), 0);
};

const names = options.only.split(",").filter((name) => SERVERS[name]);
const results = Object.fromEntries(names.map((name) => [name, []]));
try {
  const db = new NodeSqlite.DatabaseSync(NodePath.join(options.data, "userdata/statev2.sqlite"), {
    readOnly: true,
  });
  const long = db
    .prepare(
      "SELECT thread_id AS id FROM orchestration_v2_projection_turn_items GROUP BY 1 ORDER BY count(*) DESC LIMIT 1",
    )
    .get().id;
  db.close();
  const ready = {};
  for (const name of names) {
    const base = prepare(name);
    ready[name] = { base, cookie: await signIn(name, base) };
  }
  for (let run = 1; run <= Number(options.runs); run++) {
    // In turn, so that a slow moment of the machine does not hit one server only.
    for (const name of names) {
      const { base, cookie } = ready[name];
      const minutes = run === 1 ? Number(options.use) : 0;
      results[name].push(await measure(name, base, cookie, long, minutes));
      console.error(`run ${run}: ${name} done`);
    }
  }
  const keys = [...new Set(Object.values(results).flat().flatMap(Object.keys))];
  const shown = (value) => (value >= 100 ? value.toFixed(0) : value.toFixed(1));
  const cell = (list) => {
    const found = list.filter((value) => value !== undefined);
    if (found.length === 0) return "";
    if (found.length === 1) return shown(found[0]);
    return `${shown(middle(found))} (${shown(Math.min(...found))} to ${shown(Math.max(...found))})`;
  };
  const cpu = NodeOS.cpus();
  console.log(
    `${cpu.length} × ${cpu[0].model}, ${Math.round(NodeOS.totalmem() / 1024 ** 3)} GB, ${options.runs} runs: the middle result, then the lowest and highest.\n`,
  );
  console.log(`| | ${names.join(" | ")} |\n| --- |${" --- |".repeat(names.length)}`);
  for (const key of keys)
    console.log(
      `| ${key} | ${names.map((name) => cell(results[name].map((one) => one[key]))).join(" | ")} |`,
    );
  const size = {
    rust: sizeOf(options.rust),
    typescript: sizeOf(NodePath.join(root, "apps/server/dist")) + sizeOf(process.execPath),
  };
  const sizes = names.map((name) => shown((name === "rust" ? size.rust : size.typescript) / MB));
  console.log(`| size on disk, MB | ${sizes.join(" | ")} |`);
  console.log(
    "\nFor TypeScript the size is its bundle with Node, without its native packages. Agents and shells are the same for every server and stand in brackets.",
  );
  if (options.out) NodeFS.writeFileSync(options.out, JSON.stringify(results, null, 2));
} finally {
  NodeFS.rmSync(work, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
}
