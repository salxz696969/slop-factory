import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeOS from "node:os";
import * as NodeNet from "node:net";
import * as NodeChildProcess from "node:child_process";
import * as NodeReadline from "node:readline";
import * as NodeSqlite from "node:sqlite";
import * as NodeCrypto from "node:crypto";
import * as NodeTimersPromises from "node:timers/promises";
import { LinuxSupervisor } from "./measure-linux.mjs";

const { spawn, execFileSync } = NodeChildProcess;
const { createInterface } = NodeReadline;
const { DatabaseSync, backup } = NodeSqlite;
const { randomUUID } = NodeCrypto;
const sleep = NodeTimersPromises.setTimeout;
// oxlint-disable-next-line t3code/no-global-process-runtime -- a plain script without Effect
const platform = NodeOS.platform();
/** Linux is only for trying this script in the cloud. */
const windows = platform === "win32";

const repo = NodePath.resolve(import.meta.dirname, "..");
const MiB = 1024 ** 2;
const GiB = 1024 ** 3;
const roles = ["window", "server", "helpers", "agents", "shells"];
const abort = new AbortController();
let pageFolder;

export function safePath(file) {
  const check = (name) => {
    if (
      name
        .split(/[/\\]+/)
        .some((part) => /^\.(t3|slop-factory-dev)$/i.test(part.trimEnd().replace(/\.+$/, "")))
    )
      throw new Error("Protected data path.");
  };
  check(file);
  const absolute = NodePath.resolve(file);
  check(absolute);
  let parent = absolute;
  const tail = [];
  for (;;) {
    try {
      NodeFS.lstatSync(parent);
      break;
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
    const next = NodePath.dirname(parent);
    if (next === parent) throw new Error("Path has no existing ancestor.");
    tail.unshift(NodePath.basename(parent));
    parent = next;
  }
  const real = NodePath.join(NodeFS.realpathSync.native(parent), ...tail);
  check(real);
  return real;
}

export function parseArgs(args) {
  const options = {
    versions: [],
    runs: undefined,
    quick: false,
    selfCheck: false,
    headless: false,
    matched: false,
  };
  const names = {
    "--version": "versions",
    "--runs": "runs",
    "--data": "data",
    "--save-data": "saveData",
    "--missing": "missing",
    "--config": "config",
    "--app-root": "appRoot",
    "--chrome": "chrome",
    "--out": "out",
  };
  for (let i = 0; i < args.length; i++) {
    const flag = args[i];
    if (flag === "--quick") options.quick = true;
    else if (flag === "--self-check") options.selfCheck = true;
    else if (flag === "--headless") options.headless = true;
    else if (flag === "--matched") options.matched = true;
    else if (flag === "--help") options.help = true;
    else if (names[flag] && args[i + 1] && !args[i + 1].startsWith("--")) {
      const value = args[++i];
      if (flag === "--version") options.versions.push(value);
      else options[names[flag]] = value;
    } else throw new Error("Unknown option or missing value: " + flag);
  }
  options.runs = options.selfCheck ? 2 : Number(options.runs ?? (options.quick ? 1 : 5));
  if (!Number.isSafeInteger(options.runs) || options.runs < 1)
    throw new Error("Invalid run count.");
  if (options.selfCheck && options.versions.length !== 1)
    throw new Error("--self-check needs exactly one --version.");
  return options;
}

export function statistics(values) {
  const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
  if (!sorted.length) return null;
  const middle = Math.floor(sorted.length / 2);
  return {
    n: sorted.length,
    median: (sorted[middle] + sorted[Math.floor((sorted.length - 1) / 2)]) / 2,
    min: sorted[0],
    max: sorted.at(-1),
  };
}

export function roundOrder(versions, round) {
  const offset = round % versions.length;
  const rotated = [...versions.slice(offset), ...versions.slice(0, offset)];
  return Math.floor(round / versions.length) % 2 ? rotated.reverse() : rotated;
}

export function quoteWindows(arg) {
  return (
    '"' +
    String(arg)
      .replace(/(\\*)"/g, '$1$1\\"')
      .replace(/(\\+)$/, "$1$1") +
    '"'
  );
}

function expand(value, variables) {
  if (typeof value === "string")
    return value.replace(/\{(\w+)\}/g, (_, key) => {
      if (!(key in variables)) throw new Error("Unknown configuration variable " + key);
      return variables[key];
    });
  if (Array.isArray(value)) return value.map((item) => expand(item, variables));
  if (value && typeof value === "object")
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key, expand(item, variables)]),
    );
  return value;
}

export function validatePorts(ports) {
  for (const port of Object.values(ports)) {
    if (!Number.isInteger(port) || port < 15000 || port > 15999)
      throw new Error("Ports must be in 15000–15999.");
  }
}

function loopback(url, ports) {
  const parsed = new URL(url);
  if (
    !["http:", "ws:"].includes(parsed.protocol) ||
    parsed.hostname !== "127.0.0.1" ||
    !Object.values(ports).includes(Number(parsed.port)) ||
    parsed.username ||
    parsed.password
  )
    throw new Error("Measurement URL must use a configured loopback port.");
  return url;
}

export function assertMemory(minimum, freeBytes = NodeOS.freemem()) {
  if (freeBytes < minimum * GiB) throw new Error("Free memory below " + minimum + " GiB.");
}

async function waitFor(what, fn, timeout = 120000, delay = 100) {
  const end = performance.now() + timeout;
  while (performance.now() < end) {
    abort.signal.throwIfAborted();
    const result = await fn();
    if (result) return result;
    await sleep(delay, undefined, { signal: abort.signal });
  }
  throw new Error("Timed out waiting for " + what);
}

async function availablePorts(ports) {
  for (const port of new Set(Object.values(ports))) {
    await new Promise((resolve, reject) => {
      const listener = NodeNet.createServer();
      listener.once("error", reject);
      listener.listen({ host: "127.0.0.1", port, exclusive: true }, () => listener.close(resolve));
    });
  }
}

function jsonFile(file) {
  return JSON.parse(readInput(file).replace(/^\uFEFF/, ""));
}

function readInput(file) {
  const resolved = safePath(file);
  if (
    [file, resolved].some((name) =>
      name
        .split(/[/\\]+/)
        .some((part) => /^(\.env.*|secrets|credentials.*|auth\.json)$/i.test(part)),
    )
  )
    throw new Error("Credential and environment files are excluded.");
  return NodeFS.readFileSync(resolved, "utf8");
}

export async function copyDatabase(source, target) {
  const input = NodePath.join(safePath(source), "statev2.sqlite");
  if (NodeFS.lstatSync(input).isSymbolicLink()) throw new Error("Database must be a regular file.");
  const original = safePath(input);
  const destination = safePath(NodePath.join(target, "statev2.sqlite"));
  for (const suffix of ["-wal", "-shm"]) {
    const sidecar = original + suffix;
    if (NodeFS.existsSync(sidecar) && NodeFS.lstatSync(sidecar).isSymbolicLink())
      throw new Error("Database sidecar is a link.");
  }
  if (NodeFS.existsSync(destination)) throw new Error("Data target must be fresh.");
  NodeFS.mkdirSync(target, { recursive: true });
  const staging = NodeFS.mkdtempSync(NodePath.join(target, "sqlite-input-"));
  try {
    const name = NodePath.join(staging, "statev2.sqlite");
    const inputs = [original, original + "-wal"].filter((file) => NodeFS.existsSync(file));
    const stamps = inputs.map((file) => NodeFS.statSync(file));
    for (const file of inputs)
      NodeFS.copyFileSync(file, NodePath.join(staging, NodePath.basename(file)));
    for (const [index, file] of inputs.entries()) {
      const after = NodeFS.statSync(file);
      if (stamps[index].size !== after.size || stamps[index].mtimeMs !== after.mtimeMs)
        throw new Error("Fixture changed while copying. Stop its server first.");
    }
    const db = new DatabaseSync(name, { readOnly: true });
    try {
      await backup(db, destination);
    } finally {
      db.close();
    }
  } finally {
    for (const name of NodeFS.readdirSync(staging)) NodeFS.unlinkSync(NodePath.join(staging, name));
    NodeFS.rmdirSync(staging);
  }
  const attachments = NodePath.join(source, "attachments");
  if (NodeFS.existsSync(attachments)) {
    NodeFS.cpSync(attachments, NodePath.join(target, "attachments"), {
      recursive: true,
      errorOnExist: true,
      filter: (file) =>
        !NodeFS.lstatSync(file).isSymbolicLink() &&
        !/^(\.env.*|credentials|secrets|auth\.json)$/i.test(NodePath.basename(file)),
    });
  }
}

// "My laptop" is the project in the data folder's own "scratch" folder. In a copy at another place the
// app would take it for an ordinary project, so the paths inside the database move with the copy.
export function moveHome(data, home) {
  const db = new DatabaseSync(NodePath.join(data, "statev2.sqlite"));
  try {
    const laptop = db
      .prepare("SELECT workspace_root AS folder FROM projection_projects WHERE deleted_at IS NULL")
      .all()
      .find((row) => NodePath.basename(row.folder) === "scratch");
    if (!laptop) return;
    const old = NodePath.dirname(laptop.folder);
    const inJson = (text) => JSON.stringify(text).slice(1, -1);
    const pairs = [
      [inJson(old), inJson(home)],
      [old, home],
      [old.replaceAll("\\", "/"), home.replaceAll("\\", "/")],
    ];
    db.exec("BEGIN");
    replaceText(db, pairs);
    db.exec("COMMIT; PRAGMA wal_checkpoint(TRUNCATE)");
    NodeFS.mkdirSync(NodePath.join(home, "scratch"), { recursive: true });
  } finally {
    db.close();
  }
}

// make-data.mjs dates everything on 1 October. A server archives threads after a quiet week, and doing
// that for all of them at once would be measured as part of the start. So the threads were last used a
// day ago, and all but the long one and twenty others are in the Archive already.
export function makeEveryday(data, now = Date.now()) {
  const db = new DatabaseSync(NodePath.join(data, "statev2.sqlite"));
  try {
    const day = new Date(now - 24 * 60 * 60 * 1000).toISOString().slice(0, 10);
    db.exec("BEGIN");
    replaceText(db, [["2026-10-01T", day + "T"]]);
    db.prepare(
      `UPDATE orchestration_v2_projection_threads
       SET payload_json = json_set(payload_json, '$.settledOverride', 'settled', '$.settledAt', ?)
       WHERE thread_id LIKE 'bench-%' AND thread_id <> 'bench-long'
         AND CAST(substr(thread_id, 7) AS INTEGER) >= 20`,
    ).run(day + "T12:00:00.000Z");
    db.exec("COMMIT; PRAGMA wal_checkpoint(TRUNCATE)");
  } finally {
    db.close();
  }
}

function replaceText(db, pairs) {
  const quote = (name) => '"' + name.replaceAll('"', '""') + '"';
  const tables = db
    .prepare(
      "SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table' AND name NOT LIKE 'sqlite_%'",
    )
    .all();
  for (const { name: table } of tables) {
    for (const { name } of db.prepare(`PRAGMA table_info(${quote(table)})`).all()) {
      const column = quote(name);
      for (const [from, to] of pairs) {
        if (from === to) continue;
        db.prepare(
          `UPDATE ${quote(table)} SET ${column} = replace(${column}, ?, ?)
           WHERE typeof(${column}) = 'text' AND instr(${column}, ?) > 0`,
        ).run(from, to, from);
      }
    }
  }
}

function childEnvironment(run, variables, settings = {}, source = false) {
  const system = process.env.SystemRoot ?? "C:\\Windows";
  const env = {};
  if (!windows)
    for (const key of ["DISPLAY", "LANG", "LD_LIBRARY_PATH"])
      if (process.env[key]) env[key] = process.env[key];
  for (const key of [
    "SystemRoot",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "OS",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
  ]) {
    if (process.env[key]) env[key] = process.env[key];
  }
  const home = NodePath.join(run, "os-home");
  const local = NodePath.join(home, "AppData", "Local");
  const roaming = NodePath.join(home, "AppData", "Roaming");
  const temp = NodePath.join(run, "tmp");
  const bin = NodePath.join(run, "bin");
  for (const dir of [
    home,
    local,
    roaming,
    temp,
    bin,
    variables.home,
    variables.data,
    variables.profile,
  ])
    NodeFS.mkdirSync(dir, { recursive: true });
  const standinLog = NodePath.join(run, "standins.ndjson");
  const launcher = (provider) => NodePath.join(bin, provider + (windows ? ".cmd" : ""));
  for (const provider of ["claude", "codex"]) {
    const script = NodePath.join(repo, "rust", "standins", provider + ".mjs");
    NodeFS.writeFileSync(
      launcher(provider),
      windows
        ? '@echo off\r\n"' + process.execPath + '" "' + script + '" %*\r\n'
        : '#!/bin/sh\nexec "' + process.execPath + '" "' + script + '" "$@"\n',
      { mode: 0o755 },
    );
  }
  Object.assign(env, {
    HOME: home,
    USERPROFILE: home,
    HOMEDRIVE: NodePath.parse(home).root.slice(0, 2),
    HOMEPATH: home.slice(2),
    APPDATA: roaming,
    LOCALAPPDATA: local,
    TEMP: temp,
    TMP: temp,
    PATH: [
      bin,
      NodePath.dirname(process.execPath),
      ...(windows ? [NodePath.join(system, "System32"), system] : ["/usr/bin", "/bin"]),
    ].join(NodePath.delimiter),
    CODEX_HOME: NodePath.join(home, "codex"),
    CLAUDE_CONFIG_DIR: NodePath.join(home, "claude"),
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: NodePath.join(home, "gitconfig"),
    T3CODE_HOME: variables.home,
    T3CODE_PORT: String(variables.server),
    T3CODE_HOST: "127.0.0.1",
    T3CODE_NO_BROWSER: "true",
    T3CODE_LAN: "false",
    T3CODE_TAILSCALE_SERVE: "false",
    T3CODE_AUTO_BOOTSTRAP_PROJECT_FROM_CWD: "false",
    T3CODE_TELEMETRY_ENABLED: "false",
    T3CODE_DEV_SEED: "0",
    T3CODE_TERMINAL_SHELL: windows ? NodePath.join(system, "System32", "cmd.exe") : "/bin/bash",
    STANDIN_LOG: standinLog,
  });
  // A packed app must not see these: they switch it to development, with a DevTools window.
  if (source)
    Object.assign(env, {
      T3CODE_DEV_WEB_HOST: "127.0.0.1",
      T3CODE_SINGLE_ORIGIN_DEV: "1",
      VITE_DEV_SERVER_URL: variables.origin,
      NODE_ENV: "development",
      // Kept between runs, as in daily use. The unmeasured first run fills it.
      NODE_COMPILE_CACHE: NodePath.join(NodePath.dirname(run), "node-cache"),
    });
  NodeFS.writeFileSync(
    NodePath.join(variables.data, "settings.json"),
    JSON.stringify({
      ...Object.fromEntries(
        Object.entries(settings).filter(([key, value]) => /Enabled$/.test(key) && value === false),
      ),
      defaultModelSelection: { instanceId: "codex", model: "gpt-6-luna" },
      providerInstances: {
        codex: {
          driver: "codex",
          enabled: true,
          usageAccess: "denied",
          config: {
            setupMode: "existing",
            binaryPath: launcher("codex"),
            homePath: env.CODEX_HOME,
          },
        },
        claudeAgent: {
          driver: "claudeAgent",
          enabled: false,
          usageAccess: "denied",
          config: { binaryPath: launcher("claude") },
        },
        devReplay: { driver: "acpRegistry", enabled: false },
        ...Object.fromEntries(
          [
            "cursor",
            "muse",
            "pi",
            "opencode",
            "antigravity",
            "fx",
            "kiro",
            "grok",
            "acpRegistry",
          ].map((driver) => [driver, { driver, enabled: false, usageAccess: "denied" }]),
        ),
      },
    }),
  );
  return env;
}

export class Supervisor {
  constructor(env) {
    const powershell = NodePath.join(
      env.SystemRoot ?? "C:\\Windows",
      "System32",
      "WindowsPowerShell",
      "v1.0",
      "powershell.exe",
    );
    this.child = spawn(
      powershell,
      [
        "-NoProfile",
        "-NonInteractive",
        "-File",
        NodePath.join(repo, "trial", "measure-windows.ps1"),
      ],
      { env, windowsHide: true, stdio: ["pipe", "pipe", "pipe"] },
    );
    this.pending = new Map();
    this.next = 0;
    this.urls = {};
    this.ready = new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => reject(new Error("Windows supervisor did not initialize.")),
        20000,
      );
      const failure = () => {
        clearTimeout(timer);
        const error = new Error("Windows supervisor failed or stopped.");
        reject(error);
        for (const waiter of this.pending.values()) waiter.reject(error);
        this.pending.clear();
      };
      this.child.once("error", failure);
      this.child.once("exit", failure);
      this.child.stdin.on("error", failure);
      this.child.stderr.resume();
      createInterface({ input: this.child.stdout }).on("line", (line) => {
        let frame;
        try {
          frame = JSON.parse(line);
        } catch {
          return;
        }
        if (frame.ready) {
          clearTimeout(timer);
          resolve();
        }
        const waiter = this.pending.get(frame.id);
        if (waiter) {
          this.pending.delete(frame.id);
          if (frame.error) waiter.reject(new Error(frame.error));
          else waiter.resolve(frame.result);
        }
      });
    });
  }
  async call(op, payload = {}) {
    await this.ready;
    const id = this.next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error("Windows supervisor timed out."));
      }, 20000);
      this.pending.set(id, {
        resolve: (value) => {
          clearTimeout(timer);
          resolve(value);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      this.child.stdin.write(JSON.stringify({ id, op, ...payload }) + "\n");
    });
  }
  start(spec, cwd) {
    return this.call("start", {
      key: spec.id,
      program: spec.program,
      command: [spec.program, ...spec.args].map(quoteWindows).join(" "),
      cwd: spec.cwd ?? cwd,
      env: spec.env ?? {},
    });
  }
  async close() {
    const child = this.child;
    if (!child.pid || child.exitCode !== null || child.signalCode !== null) return;
    const exited = new Promise((resolve) => child.once("exit", resolve));
    try {
      await this.call("stop");
    } catch {
      /* Job handles close with the supervisor. */
    }
    child.stdin.end();
    const finished = await Promise.race([exited.then(() => true), sleep(3000).then(() => false)]);
    if (!finished) {
      child.kill();
      await exited;
    }
  }
}

// Keep identities and final observed counters after exit. Job membership is authoritative.
export function classifySamples(
  jobs,
  specifications,
  history,
  agentPids = new Set(),
  shellPids = new Set(),
  serverPids = new Set(),
) {
  const current = new Set();
  for (const { key, snapshot } of jobs) {
    const spec = specifications.find((item) => item.id === key);
    for (const row of snapshot.rows) {
      const identity = key + ":" + row.pid + ":" + row.started;
      current.add(identity);
      const old = history.get(identity);
      history.set(identity, {
        ...row,
        key,
        identity,
        role:
          old?.role ??
          (row.pid === snapshot.root ? spec.role : spec.role === "window" ? "window" : "helpers"),
      });
    }
  }
  const byPid = new Map();
  for (const row of history.values()) {
    const key = row.key + ":" + row.pid;
    if (!byPid.has(key)) byPid.set(key, []);
    byPid.get(key).push(row);
  }
  const parentOf = (row) =>
    (byPid.get(row.key + ":" + row.parent) ?? [])
      .filter((item) => item.started <= row.started)
      .sort((a, b) => b.started - a.started)[0];
  for (let changed = true; changed;) {
    changed = false;
    for (const row of history.values()) {
      if (!current.has(row.identity)) continue;
      const parent = parentOf(row);
      const role = agentPids.has(row.pid)
        ? "agents"
        : shellPids.has(row.pid)
          ? "shells"
          : serverPids.has(row.pid)
            ? "server"
            : ["agents", "shells"].includes(parent?.role)
              ? parent.role
              : ["server", "helpers"].includes(parent?.role) && row.role === "window"
                ? "helpers"
                : row.role;
      if (row.role !== role) {
        row.role = role;
        changed = true;
      }
    }
  }
  const groups = Object.fromEntries(
    [...roles, "server family", "all"].map((role) => [
      role,
      { privateBytes: 0, workingSet: 0, cpuMs: 0, writeBytes: 0, count: 0 },
    ]),
  );
  for (const row of history.values()) {
    const keys = [row.role, "all"];
    if (row.role === "server" || row.role === "helpers") {
      const seen = new Set();
      for (
        let ancestor = row;
        ancestor && !seen.has(ancestor.identity);
        ancestor = parentOf(ancestor)
      ) {
        seen.add(ancestor.identity);
        if (ancestor.role === "server") {
          keys.push("server family");
          break;
        }
      }
      if (
        !keys.includes("server family") &&
        specifications.some((spec) => spec.id === row.key && spec.role === "server")
      )
        keys.push("server family");
    }
    for (const key of keys) {
      const group = groups[key];
      group.cpuMs += row.cpuMs;
      group.writeBytes += row.writeBytes;
      if (current.has(row.identity)) {
        group.privateBytes += row.privateBytes;
        group.workingSet += row.workingSet;
        group.count++;
      }
    }
  }
  return {
    groups,
    processes: [...history.values()].filter((row) => current.has(row.identity)),
    exact: {
      cpuMs: jobs.reduce((sum, job) => sum + job.snapshot.cpuMs, 0),
      writeBytes: jobs.reduce((sum, job) => sum + job.snapshot.writeBytes, 0),
      processesStarted: jobs.reduce((sum, job) => sum + job.snapshot.total, 0),
      processesActive: jobs.reduce((sum, job) => sum + job.snapshot.active, 0),
    },
  };
}

function standinPids(file, into, cursor) {
  if (!NodeFS.existsSync(file)) return;
  const length = NodeFS.statSync(file).size - cursor.offset;
  if (length <= 0) return;
  const buffer = Buffer.alloc(length);
  const fd = NodeFS.openSync(file, "r");
  let read;
  try {
    read = NodeFS.readSync(fd, buffer, 0, length, cursor.offset);
  } finally {
    NodeFS.closeSync(fd);
  }
  cursor.offset += read;
  const lines = (cursor.rest + buffer.subarray(0, read).toString("utf8")).split("\n");
  cursor.rest = lines.pop();
  for (const line of lines) {
    try {
      const row = JSON.parse(line);
      if (row.kind === "start" && row.value.args.includes("app-server")) into.add(row.pid);
    } catch {}
  }
}

async function fetchJson(url, options = {}) {
  const response = await fetch(url, {
    ...options,
    signal: AbortSignal.any([abort.signal, AbortSignal.timeout(1500)]),
    redirect: "error",
  });
  if (!response.ok) throw new Error("HTTP " + response.status);
  return response.json();
}

async function probe(url) {
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(1000), redirect: "error" });
    await response.body?.cancel();
    return response.ok;
  } catch {
    return false;
  }
}

class DevTools {
  constructor(socket) {
    this.socket = socket;
    this.pending = new Map();
    this.next = 0;
  }
  static async open(url) {
    const socket = new WebSocket(url);
    const cdp = new DevTools(socket);
    await socketReady(socket);
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      const waiter = cdp.pending.get(message.id);
      if (!waiter) return;
      cdp.pending.delete(message.id);
      if (message.error) waiter.reject(new Error("DevTools command failed"));
      else waiter.resolve(message.result);
    };
    return cdp;
  }
  call(method, params = {}) {
    const id = this.next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error("DevTools timeout"));
      }, 10000);
      this.pending.set(id, {
        resolve: (result) => {
          clearTimeout(timer);
          resolve(result);
        },
        reject: (error) => {
          clearTimeout(timer);
          reject(error);
        },
      });
      this.socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async eval(expression) {
    const result = await this.call("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
    });
    if (result.exceptionDetails) throw new Error("Browser evaluation failed.");
    return result.result.value;
  }
  close() {
    this.socket.close();
  }
}

async function socketReady(socket) {
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      socket.close();
      reject(new Error("WebSocket connection timed out."));
    }, 10000);
    socket.onopen = () => {
      clearTimeout(timer);
      resolve();
    };
    socket.onerror = () => {
      clearTimeout(timer);
      reject(new Error("WebSocket connection failed."));
    };
  });
}

function visible(selector) {
  return (
    "[...document.querySelectorAll(" +
    JSON.stringify(selector) +
    ")].some(e => e.getBoundingClientRect().width > 0 && e.getBoundingClientRect().height > 0)"
  );
}

// A packed app keeps the address of the open thread behind a #.
const shownPath = "(location.hash.startsWith('#/') ? location.hash.slice(1) : location.pathname)";

async function openUi(version, pairing, times, started, longMessages) {
  const ui = version.ui;
  if (ui.kind === "http") {
    await waitFor(
      "visible list",
      async () =>
        (await fetchJson(loopback(ui.ready, version.ports)).catch(() => null))?.visible === true,
    );
    times.listMs = performance.now() - started;
    const begin = performance.now();
    await fetchJson(loopback(ui.open, version.ports), { method: "POST" });
    await waitFor(
      "visible long thread",
      async () =>
        (await fetchJson(loopback(ui.state, version.ports)).catch(() => null))?.visible === true,
    );
    times.longMs = performance.now() - begin;
    return null;
  }
  const debug = loopback(ui.debug, version.ports);
  const target = await waitFor("Chrome target", async () => {
    const list = await fetchJson(debug + "/json/list").catch(() => []);
    return list.find(
      (item) =>
        item.type === "page" && item.webSocketDebuggerUrl && !item.url.startsWith("devtools:"),
    );
  });
  const cdp = await DevTools.open(loopback(target.webSocketDebuggerUrl, version.ports));
  try {
    if (pairing) await cdp.call("Page.navigate", { url: loopback(pairing, version.ports) });
    await waitFor("visible thread list", () =>
      cdp.eval(visible(ui.listSelector)).catch(() => false),
    );
    times.listMs = performance.now() - started;
    const identity = await waitFor("environment id", () =>
      fetchJson(version.serverReady).catch(() => null),
    );
    const environment = identity.environmentId ?? identity.id;
    const begin = performance.now();
    await navigateThread(cdp, environment, "bench-long", ui.longSelector);
    const rendered = `${shownPath}.endsWith('/bench-long') && [...document.querySelectorAll(${JSON.stringify(ui.messageSelector)})].some(e => e.getBoundingClientRect().height > 0 && ${JSON.stringify(longMessages)}.includes(e.getAttribute('data-message-id')))`;
    await waitFor("rendered long thread", () => cdp.eval(rendered).catch(() => false), 30000);
    times.longMs = performance.now() - begin;
    return cdp;
  } catch (error) {
    await savePage(cdp).catch(() => {});
    cdp.close();
    throw error;
  }
}

// What the page showed when it did not get as far as expected.
async function savePage(cdp) {
  if (!pageFolder) return;
  const name = NodePath.join(pageFolder, "failed-page-" + Date.now());
  const text = await cdp.eval(
    "location.pathname + '\\n' + document.body.innerText.slice(0, 3000) + '\\n' + [...document.querySelectorAll('[data-thread-item]')].slice(0, 5).map(e => e.outerHTML.slice(0, 200)).join('\\n')",
  );
  NodeFS.writeFileSync(name + ".txt", text.replace(/token=\S+/g, "token=..."));
  const { data } = await cdp.call("Page.captureScreenshot", { format: "jpeg", quality: 60 });
  NodeFS.writeFileSync(name + ".jpg", Buffer.from(data, "base64"));
}

async function navigateThread(
  cdp,
  environment,
  thread,
  selector = `[data-thread-item$="${thread}"]`,
) {
  await cdp.eval(`(() => {
    const row = document.querySelector(${JSON.stringify(selector)})?.querySelector('[data-sidebar-row], a[href]');
    if (row && row.getBoundingClientRect().height) row.click();
    else {
      const path = ${JSON.stringify("/" + encodeURIComponent(environment) + "/" + encodeURIComponent(thread))};
      if (location.hash.startsWith("#/")) location.hash = path;
      else {
        history.pushState(null, "", path);
        dispatchEvent(new PopStateEvent("popstate"));
      }
    }
  })()`);
}

async function cookiePair(url, port) {
  const credential = new URLSearchParams(new URL(url).hash.slice(1)).get("token");
  const origin = new URL(url).origin;
  const response = await fetch("http://127.0.0.1:" + port + "/api/auth/browser-session", {
    method: "POST",
    headers: { "content-type": "application/json", origin },
    body: JSON.stringify({ credential }),
    signal: AbortSignal.timeout(5000),
  });
  if (!response.ok) throw new Error("Fresh pairing failed.");
  return response.headers
    .getSetCookie()
    .map((cookie) => cookie.split(";")[0])
    .join("; ");
}

// The existing bench connection uses a bearer header. Here a fresh browser cookie is used,
// with the framing from standins/drive.mjs for large replies.
async function rpc(port, login, origin) {
  const socket = new WebSocket("ws://127.0.0.1:" + port + "/ws?orchestrationProtocol=2", {
    headers: { ...login, origin },
  });
  const pending = new Map();
  let next = 0;
  await socketReady(socket);
  socket.onmessage = ({ data }) => {
    for (const frame of [JSON.parse(data)].flat()) {
      const request = pending.get(String(frame.requestId));
      if (!request) continue;
      if (frame._tag === "Chunk") {
        for (const value of frame.values) request.onValue?.(value);
        socket.send(JSON.stringify({ _tag: "Ack", requestId: frame.requestId }));
      }
      if (frame._tag === "Exit") {
        pending.delete(String(frame.requestId));
        if (frame.exit._tag === "Success") request.resolve(frame.exit.value);
        else request.reject(new Error("RPC " + request.tag + " failed."));
      }
    }
  };
  return {
    call(tag, payload) {
      const id = String(next++);
      return new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          reject(new Error("RPC timeout: " + tag));
        }, 15000);
        pending.set(id, {
          tag,
          resolve: (value) => {
            clearTimeout(timer);
            resolve(value);
          },
          reject: (error) => {
            clearTimeout(timer);
            reject(error);
          },
        });
        socket.send(JSON.stringify({ _tag: "Request", id, tag, payload, headers: [] }));
      });
    },
    watch(tag, payload, onValue) {
      const id = String(next++);
      pending.set(id, { tag, onValue, resolve() {}, reject() {} });
      socket.send(JSON.stringify({ _tag: "Request", id, tag, payload, headers: [] }));
      return () => {
        pending.delete(id);
        socket.send(JSON.stringify({ _tag: "Interrupt", requestId: id }));
      };
    },
    close() {
      for (const request of pending.values())
        request.reject(new Error("Workload connection closed."));
      pending.clear();
      socket.close();
    },
  };
}

async function launchThread(client, projectId, text) {
  const threadId = randomUUID();
  await client.call("orchestration.launchThread", {
    commandId: randomUUID(),
    creationSource: "web",
    threadId,
    projectId,
    title: "Measurement reply",
    generateTitle: false,
    modelSelection: { instanceId: "codex", model: "gpt-6-luna" },
    runtimeMode: "full-access",
    interactionMode: "default",
    workspaceStrategy: { type: "root" },
    initialMessage: { messageId: randomUUID(), text, attachments: [] },
  });
  return threadId;
}

function runState(db, threadId) {
  const row = db
    .prepare(
      "SELECT payload_json FROM orchestration_v2_projection_runs WHERE thread_id = ? ORDER BY ordinal DESC LIMIT 1",
    )
    .get(threadId);
  return row ? JSON.parse(row.payload_json).status : null;
}

function mirrorSource(installed, target) {
  const files = execFileSync("git", ["-C", installed, "ls-files", "-z"], {
    encoding: "utf8",
    maxBuffer: 16 * MiB,
    env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" },
  }).split("\0");
  const moduleRoots = new Set(["", "apps/server", "apps/web"]);
  for (const file of files) {
    if (
      !file ||
      /(^|\/)(\.env[^/]*|\.git|\.git-credentials|\.npmrc|\.yarnrc[^/]*|\.netrc|\.pypirc|\.ssh|\.aws|\.codex|\.claude|\.t3|\.slop-factory-dev|auth\.json)(\/|$)/i.test(
        file,
      )
    )
      continue;
    // The app has tracked source code in folders with these names. Anything else there stays out.
    if (/(^|\/)(secrets|credentials)(\/|$)/i.test(file) && !/\.tsx?$/.test(file)) continue;
    if (!/^(apps\/(server|web)\/|packages\/|scripts\/|[^/]+$)/.test(file)) continue;
    const source = NodePath.join(installed, file);
    if (!NodeFS.existsSync(source) || !NodeFS.lstatSync(source).isFile()) continue;
    const destination = NodePath.join(target, file);
    NodeFS.mkdirSync(NodePath.dirname(destination), { recursive: true });
    NodeFS.copyFileSync(source, destination);
    if (/^packages\/[^/]+\/package\.json$/.test(file)) moduleRoots.add(NodePath.dirname(file));
  }
  function linkPackage(source, destination) {
    if (!NodeFS.existsSync(source)) return;
    const real = safePath(source);
    const relative = NodePath.relative(installed, real);
    const local =
      !relative.startsWith("..") &&
      !NodePath.isAbsolute(relative) &&
      !relative.split(NodePath.sep).includes("node_modules");
    const to = local ? NodePath.join(target, relative) : real;
    if (NodeFS.statSync(real).isDirectory()) NodeFS.symlinkSync(to, destination, "junction");
    else NodeFS.copyFileSync(real, destination);
  }
  for (const directory of moduleRoots) {
    const source = NodePath.join(installed, directory, "node_modules");
    if (!NodeFS.existsSync(source)) continue;
    const destination = NodePath.join(target, directory, "node_modules");
    NodeFS.mkdirSync(destination, { recursive: true });
    for (const item of NodeFS.readdirSync(source)) {
      if (item.startsWith(".")) continue;
      if (item.startsWith("@")) {
        NodeFS.mkdirSync(NodePath.join(destination, item), { recursive: true });
        for (const name of NodeFS.readdirSync(NodePath.join(source, item)))
          linkPackage(NodePath.join(source, item, name), NodePath.join(destination, item, name));
      } else linkPackage(NodePath.join(source, item), NodePath.join(destination, item));
    }
  }
  NodeFS.writeFileSync(
    NodePath.join(target, "apps/web/measure-vite.mjs"),
    'import { createServer } from "vite";\n' +
      'const server = await createServer({ root: import.meta.dirname, configFile: import.meta.dirname + "/vite.config.ts", envDir: false, cacheDir: process.env.TEMP + "/vite-cache", server: { host: "127.0.0.1", port: Number(process.env.PORT), strictPort: true } });\n' +
      "await server.listen();\n",
  );
}

function fileSize(root) {
  if (!NodeFS.existsSync(root)) return null;
  const stat = NodeFS.lstatSync(root);
  if (stat.isSymbolicLink()) return null;
  if (stat.isFile()) return stat.size;
  if (!stat.isDirectory()) return 0;
  let size = 0;
  for (const name of NodeFS.readdirSync(root)) {
    if (/^(\.env.*|credentials|secrets|auth\.json|\.git|\.t3|\.slop-factory-dev)$/i.test(name))
      continue;
    const bytes = fileSize(NodePath.join(root, name));
    if (bytes !== null) size += bytes;
  }
  return size;
}

function programSizes(version, cache) {
  return Object.fromEntries(
    Object.entries(version.programSize ?? {}).map(([part, paths]) => {
      const sizes = paths.map((file) => {
        if (!cache.has(file)) cache.set(file, fileSize(file));
        return cache.get(file);
      });
      return [
        part,
        sizes.some((size) => size === null) ? null : sizes.reduce((sum, size) => sum + size, 0),
      ];
    }),
  );
}

function variablesFor(run, version, common) {
  validatePorts(version.ports);
  return {
    ...common,
    ...version.ports,
    home: NodePath.join(run, "home"),
    data: NodePath.join(run, "home", "userdata"),
    profile: NodePath.join(run, "profile"),
    origin: "http://127.0.0.1:" + version.ports.web,
  };
}

async function startRun(run, rawVersion, common, result, options, seed = false) {
  assertMemory(2.5);
  const variables = variablesFor(run, rawVersion, common);
  const version = expand(rawVersion, variables);
  const specs = seed
    ? version.processes.filter((spec) => spec.role === "server")
    : version.processes;
  for (const spec of specs) {
    if (!windows && spec.program === common.chrome) spec.args.push("--no-sandbox");
    safePath(spec.program);
    if (!NodeFS.existsSync(spec.program)) throw new Error("Program is not there.");
    if (
      spec.role === "window" &&
      options.headless &&
      version.ui.kind === "cdp" &&
      spec.program === common.chrome
    )
      spec.args.push("--headless=new");
  }
  await availablePorts(version.ports);
  const env = childEnvironment(run, variables, version.settings, version.source);
  // The one of the start before names a process that is gone.
  if (version.runtimeFile) NodeFS.rmSync(version.runtimeFile, { force: true });
  const supervisor = windows ? new Supervisor(env) : new LinuxSupervisor(env);
  // The packed programs have their server inside the job of the window.
  const serverJob = (specs.find((spec) => spec.role === "server") ?? specs[0]).id;
  const history = new Map();
  const agentPids = new Set();
  const standinCursor = { offset: 0, rest: "" };
  const shellPids = new Set();
  const serverPids = new Set();
  let phase = "startup";
  let samplingError;
  let sampleTask;
  let serverAnswer;
  let ended = false;
  let sampling = true;
  let cdp;
  let client;
  let db;
  const times = (result.times = {});
  let started = performance.now();
  const driverCpu = process.cpuUsage();
  let sampleQueue = Promise.resolve();
  function sample() {
    const task = sampleQueue.then(captureSample);
    sampleQueue = task.catch(() => {});
    return task;
  }
  async function captureSample() {
    const before = performance.now();
    const capturedPhase = phase;
    const raw = await supervisor.call("sample");
    Object.assign(supervisor.urls, raw.pairing);
    ended = raw.jobs.some((job) => job.key === serverJob && job.snapshot.active === 0);
    standinPids(env.STANDIN_LOG, agentPids, standinCursor);
    const classified = classifySamples(raw.jobs, specs, history, agentPids, shellPids, serverPids);
    const usage = process.cpuUsage(driverCpu);
    const item = {
      atMs: performance.now() - started,
      phase: capturedPhase,
      freeBytes: NodeOS.freemem(),
      captureMs: performance.now() - before,
      helper: raw.helper,
      driver: { ...process.memoryUsage(), cpuMs: (usage.user + usage.system) / 1000 },
      ...classified,
    };
    result.samples.push(item);
    if (item.freeBytes < GiB) {
      samplingError = new Error("Stopped because free memory fell below 1 GiB.");
      sampling = false;
      abort.abort(samplingError);
      await supervisor.call("stop");
      throw samplingError;
    }
    return item;
  }
  async function health() {
    if (samplingError) throw samplingError;
    if (!sampling) throw new Error("Run stopped.");
    abort.signal.throwIfAborted();
    assertMemory(1);
  }
  async function timedPhase(name, action) {
    await health();
    phase = name;
    const before = await sample();
    const begin = performance.now();
    const measurement = { status: "ok" };
    try {
      Object.assign(measurement, await action());
    } catch (error) {
      measurement.status = "unavailable";
      measurement.reason = error.message;
      await health();
    }
    const after = await sample();
    measurement.elapsedMs = performance.now() - begin;
    measurement.cpuMs = after.exact.cpuMs - before.exact.cpuMs;
    measurement.writeBytes = after.exact.writeBytes - before.exact.writeBytes;
    result.phases[name] = measurement;
    if (measurement.status !== "ok") {
      delete measurement.cpuMs;
      delete measurement.writeBytes;
    }
    return measurement;
  }
  async function waitHealthy(ms) {
    const end = performance.now() + ms;
    while (performance.now() < end) {
      await health();
      await sleep(Math.min(250, end - performance.now()), undefined, { signal: abort.signal });
    }
  }

  try {
    await supervisor.ready;
    assertMemory(2.5);
    const roots = {};
    const launch = (started = performance.now());
    serverAnswer = waitFor(
      "server answer",
      async () => {
        await health();
        if (ended) throw new Error("The server ended before it answered");
        return probe(loopback(version.serverReady, version.ports));
      },
      seed ? 300000 : 120000,
    ).then(
      () => ({ ms: performance.now() - launch }),
      (error) => ({ error }),
    );
    for (const spec of specs) {
      abort.signal.throwIfAborted();
      assertMemory(1);
      roots[spec.id] = (await supervisor.start(spec, run)).pid;
    }
    result.roots = roots;
    sampleTask = (async () => {
      while (sampling) {
        await sample();
        await sleep(1000);
      }
    })().catch((error) => {
      samplingError = error;
    });
    const answer = await serverAnswer;
    if (answer.error) {
      const printed = await supervisor.call("printed", { key: specs[0].id }).catch(() => null);
      const lines = (printed?.lines ?? [])
        .map((line) => line.replace(/token=\S+/g, "token=..."))
        .slice(-12)
        .join(" / ");
      throw new Error(answer.error.message + (lines && ": " + lines));
    }
    times.serverMs = answer.ms;
    const backend = await supervisor.call("listener", { port: version.ports.server });
    if (!backend.owner) throw new Error("Server port is not owned by the launched app.");
    if (specs.find((spec) => spec.id === backend.owner)?.role === "window") {
      if (roots[backend.owner] === backend.pid) result.combinedWindowServer = true;
      else serverPids.add(backend.pid);
    }
    if (version.runtimeFile) {
      const runtime = await waitFor(
        "isolated runtime file",
        () => NodeFS.existsSync(version.runtimeFile) && jsonFile(version.runtimeFile),
      );
      if (runtime.port !== version.ports.server || runtime.pid !== roots.server)
        throw new Error("Server runtime identity did not match the isolated launch.");
    }
    let pairing;
    if (version.pairingProcess) {
      pairing = await waitFor("fresh pairing URL", async () => {
        await health();
        return supervisor.urls[version.pairingProcess];
      });
      loopback(pairing, version.ports);
    }
    let cookie;
    if (seed) {
      cookie = await cookiePair(pairing, version.ports.server);
    } else {
      if (version.webReady)
        await waitFor("web server", async () => {
          await health();
          return probe(loopback(version.webReady, version.ports));
        });
      for (const port of new Set([version.ports.web, version.ports.debug])) {
        await waitFor(
          "owned UI listener",
          async () => {
            await health();
            const listening = await supervisor.call("listener", { port });
            if (listening.pid && !listening.owner)
              throw new Error("UI port is not owned by the launched app.");
            return listening.owner;
          },
          120000,
          250,
        );
      }
      cdp = await openUi(version, pairing, times, launch, options.longMessages);
      if (cdp) {
        const { cookies } = await cdp.call("Network.getCookies", { urls: [variables.origin] });
        cookie = cookies.map((item) => item.name + "=" + item.value).join("; ");
      }
      if (version.ui.session) {
        cookie = (await fetchJson(loopback(version.ui.session, version.ports))).cookie;
      }
    }
    let login = cookie ? { cookie } : undefined;
    if (cdp && version.ui.bearer) {
      const token = await cdp.eval(version.ui.bearer);
      if (token) login = { authorization: "Bearer " + token };
    }
    if (login) client = await rpc(version.ports.server, login, variables.origin);
    db = new DatabaseSync(NodePath.join(variables.data, "statev2.sqlite"), {
      readOnly: true,
      timeout: 5000,
    });

    if (seed) {
      const { projectId } = await client.call("projects.ensureScratch", {});
      const id = await launchThread(client, projectId, "stream 40 20");
      await waitFor(
        "finished seed reply",
        async () => {
          await health();
          return runState(db, id) === "completed";
        },
        45000,
      );
      await sample();
      if (![...agentPids].some((pid) => [...history.values()].some((row) => row.pid === pid)))
        throw new Error("Seed stand-in execution was not verified.");
      return variables.data;
    }

    if (options.onlyStart) return;
    const startup = await sample();
    result.phases.startup = {
      status: "ok",
      elapsedMs: startup.atMs,
      cpuMs: startup.exact.cpuMs,
      writeBytes: startup.exact.writeBytes,
    };
    if (!cdp) result.repliesNotDrawn = true;
    await timedPhase("idle", async () => {
      await waitHealthy(options.quick ? 12000 : 300000);
    });
    const identity = await waitFor("environment id", () =>
      fetchJson(version.serverReady).catch(() => null),
    );
    const stream = async (count) => {
      if (!client) throw new Error("No authenticated workload connection.");
      const { projectId } = await client.call("projects.ensureScratch", {});
      const begin = performance.now();
      const ids = await Promise.all(
        Array.from({ length: count }, () => launchThread(client, projectId, "stream 300 30")),
      );
      if (cdp) await navigateThread(cdp, identity.environmentId ?? identity.id, ids[0]);
      const running = new Set();
      let maxConcurrent = 0;
      let firstFinishedMs = null;
      await waitFor(
        "all streamed replies to finish",
        async () => {
          await health();
          const states = ids.map((id) => runState(db, id));
          states.forEach((state, index) => {
            if (state === "running") running.add(ids[index]);
          });
          maxConcurrent = Math.max(
            maxConcurrent,
            states.filter((state) => state === "running").length,
          );
          if (states.some((state) => ["failed", "interrupted", "cancelled"].includes(state)))
            throw new Error("A streamed reply failed.");
          if (firstFinishedMs === null && states.includes("completed"))
            firstFinishedMs = performance.now() - begin;
          return states.every((state) => state === "completed");
        },
        60000,
        100,
      );
      const lastFinishedMs = performance.now() - begin;
      let visibleReplyMs;
      if (cdp) {
        await waitFor(
          "last word rendered",
          () =>
            cdp.eval(
              shownPath +
                ".endsWith('/" +
                ids[0] +
                "') && [...document.querySelectorAll('[data-message-role=assistant]')].some(e => e.getBoundingClientRect().height > 0 && e.textContent.includes('finished.'))",
            ),
          15000,
        );
        visibleReplyMs = performance.now() - begin;
      }
      await sample();
      if (
        running.size !== count ||
        maxConcurrent !== count ||
        ![...history.values()].some((row) => row.role === "agents")
      )
        throw new Error("Requested concurrency or stand-in process was not observed.");
      return { messages: count, firstFinishedMs, lastFinishedMs, visibleReplyMs, maxConcurrent };
    };
    let streamAvailable = true;
    for (const count of options.quick ? [1] : [1, 3, 10]) {
      if (!streamAvailable) {
        result.phases["stream-" + count] = {
          status: "unavailable",
          reason: "Earlier streaming workload failed.",
        };
        continue;
      }
      const measured = await timedPhase("stream-" + count, () => stream(count));
      streamAvailable = measured.status === "ok";
      if (
        !streamAvailable &&
        db
          .prepare(
            "SELECT count(*) AS n FROM orchestration_v2_projection_runs WHERE status IN ('preparing','starting','running','waiting','queued')",
          )
          .get().n
      ) {
        result.error = "A failed stream left active replies; subsequent phases were stopped.";
        result.status = "partial";
        return;
      }
    }
    if (!options.quick) {
      await timedPhase("terminal", async () => {
        if (!client) throw new Error("No authenticated workload connection.");
        const input = { threadId: "bench-long", terminalId: "measure-terminal" };
        const cwd = NodePath.join(run, "terminal-workspace");
        NodeFS.mkdirSync(cwd);
        const terminal = await client.call("terminal.open", {
          ...input,
          cwd,
          cols: 100,
          rows: 30,
          env: { T3CODE_TERMINAL_SHELL: env.T3CODE_TERMINAL_SHELL },
        });
        if (!terminal?.pid) throw new Error("Terminal did not identify its shell.");
        shellPids.add(terminal.pid);
        let output = "";
        let attached = false;
        const unwatch = client.watch("terminal.observe", input, (event) => {
          if (event.type === "snapshot") attached = true;
          if (event.type === "output") output = (output + event.data).slice(-65536);
        });
        try {
          const observation = await sample();
          if (
            !observation.processes.some((row) => row.pid === terminal.pid && row.role === "shells")
          )
            throw new Error("Terminal shell is outside the supervised process tree.");
          await waitFor("terminal observer", () => attached, 5000);
          await client.call("terminal.write", {
            ...input,
            data: windows
              ? "for /L %i in (1,1,10000) do @echo measurement-%i\r"
              : "for i in $(seq 10000); do echo measurement-$i; done\r",
          });
          await waitFor(
            "terminal output",
            async () => {
              await health();
              return output.includes("measurement-10000");
            },
            30000,
          );
          return { lines: 10000 };
        } finally {
          unwatch();
          await client.call("terminal.close", input);
        }
      });
      await timedPhase(streamAvailable ? "hour" : "hour-idle", async () => {
        const end = performance.now() + 3600000;
        let messages = 0;
        while (performance.now() < end) {
          await health();
          if (streamAvailable && end - performance.now() > 60000) {
            await stream(1);
            messages++;
          }
          await waitHealthy(Math.min(60000, Math.max(0, end - performance.now())));
        }
        return { messages };
      });
    }
    result.status = Object.values(result.phases).some((entry) => entry.status !== "ok")
      ? "partial"
      : "ok";
  } finally {
    sampling = false;
    cdp?.close();
    client?.close();
    db?.close();
    await supervisor.close();
    await sampleTask;
    await serverAnswer;
  }
}

function summarizeRun(result) {
  const out = {};
  for (const [name, value] of Object.entries(result.times ?? {})) out[name] = value;
  for (const [name, value] of Object.entries(result.sizes ?? {}))
    out["disk " + name + " MiB"] = value === null ? null : value / MiB;
  for (const [phase, entry] of Object.entries(result.phases ?? {})) {
    if (entry.status !== "ok") continue;
    const samples = result.samples.filter((sample) => sample.phase === phase);
    if (!samples.length) continue;
    const complete = samples.filter(
      (sample) => sample.processes.length === sample.exact.processesActive,
    );
    for (const role of [...roles, "server family", "all"]) {
      if (result.combinedWindowServer && ["server", "server family"].includes(role)) continue;
      for (const [field, unit] of [
        ["privateBytes", "private MiB"],
        ["workingSet", "working set MiB"],
      ]) {
        const values = complete.map((sample) => sample.groups[role][field] / MiB);
        out[phase + " " + role + " " + unit] = statistics(values)?.median ?? null;
        out[phase + " " + role + " peak " + unit] = values.length ? Math.max(...values) : null;
      }
      const first = samples[0].groups[role],
        last = samples.at(-1).groups[role];
      out[phase + " " + role + " sampled CPU ms"] = last.cpuMs - first.cpuMs;
      out[phase + " " + role + " sampled write MiB"] = (last.writeBytes - first.writeBytes) / MiB;
    }
    out[phase + " total CPU ms"] = entry.cpuMs;
    out[phase + " total CPU ms/s"] = entry.cpuMs / (entry.elapsedMs / 1000);
    out[phase + " total write MiB"] = entry.writeBytes / MiB;
    out[phase + " complete memory samples %"] = (complete.length / samples.length) * 100;
    if (entry.messages) out[phase + " write bytes/message"] = entry.writeBytes / entry.messages;
    if (entry.lastFinishedMs !== undefined) out[phase + " last reply ms"] = entry.lastFinishedMs;
    if (entry.visibleReplyMs !== undefined)
      out[phase + " last visible word ms"] = entry.visibleReplyMs;
    if (phase === "hour" || phase === "hour-idle")
      for (const role of [...roles, "all"]) {
        const head = complete.slice(0, 5),
          tail = complete.slice(-5);
        if (!head.length) continue;
        out[phase + " " + role + " private change MiB"] =
          (statistics(tail.map((s) => s.groups[role].privateBytes)).median -
            statistics(head.map((s) => s.groups[role].privateBytes)).median) /
          MiB;
      }
  }
  if (result.samples.length) {
    out["sampler private MiB"] = statistics(
      result.samples.map((s) => s.helper.privateBytes / MiB),
    ).median;
    out["sampler working set MiB"] = statistics(
      result.samples.map((s) => s.helper.workingSet / MiB),
    ).median;
    out["sampler capture ms"] = statistics(result.samples.map((s) => s.captureMs)).median;
    const first = result.samples[0],
      last = result.samples.at(-1);
    out["sampler CPU ms/s"] =
      (last.helper.cpuMs - first.helper.cpuMs) / ((last.atMs - first.atMs) / 1000);
    out["driver CPU ms/s"] =
      (last.driver.cpuMs - first.driver.cpuMs) / ((last.atMs - first.atMs) / 1000);
    out["driver working set MiB"] = statistics(
      result.samples.map((s) => s.driver.rss / MiB),
    ).median;
    out["minimum free MiB"] = Math.min(...result.samples.map((s) => s.freeBytes)) / MiB;
  }
  return out;
}

export function markdown(report) {
  const esc = (text) => String(text).replaceAll("|", "\\|").replace(/\r?\n/g, " ");
  const keys = [...new Set(report.runs.flatMap((run) => Object.keys(run.metrics ?? {})))];
  const lines = [
    "# Measurement",
    "",
    "Middle [lowest–highest], with the count of valid runs. Each column refers to its missing-features entry below.",
    "",
    "| Metric | " +
      report.versions
        .map(
          (version) =>
            esc(version.label) +
            " (" +
            esc(version.mode) +
            ") — " +
            esc(version.id) +
            ": " +
            esc(version.missing.length <= 120 ? version.missing : "details below"),
        )
        .join(" | ") +
      " |",
    "| --- | " + report.versions.map(() => "---:").join(" | ") + " |",
  ];
  for (const key of keys) {
    const cells = report.versions.map((version) => {
      if (version.status !== "ready") return esc(version.status);
      const stats = statistics(
        report.runs.filter((run) => run.version === version.id).map((run) => run.metrics?.[key]),
      );
      if (!stats) return "unavailable";
      const fmt = (value) => value.toLocaleString("en-US", { maximumFractionDigits: 2 });
      return (
        fmt(stats.median) +
        " [" +
        fmt(stats.min) +
        "–" +
        fmt(stats.max) +
        "] (" +
        stats.n +
        ") · " +
        esc(version.id)
      );
    });
    lines.push("| " + esc(key) + " | " + cells.join(" | ") + " |");
  }
  if (!keys.length)
    lines.push(
      "| Result | " + report.versions.map((version) => esc(version.status)).join(" | ") + " |",
    );
  if (report.error) lines.push("", "Run stopped: " + esc(report.error));
  if (report.cleanupError) lines.push("", "Temporary file cleanup: " + esc(report.cleanupError));
  lines.push("", "## Missing features", "");
  for (const version of report.versions) lines.push("### " + version.id, "", version.missing, "");
  lines.push("", "## Programs", "");
  for (const version of report.versions)
    lines.push("- " + version.id + ": " + (version.build ?? "commit not known"));
  lines.push("", "## Run status", "");
  for (const run of report.runs) {
    lines.push(
      "- " +
        run.version +
        " round " +
        run.round +
        ": " +
        run.status +
        (run.combinedWindowServer ? " (window and server share one process)" : "") +
        (run.repliesNotDrawn
          ? " (its window stayed on the long thread, so drawing the replies is not in its numbers)"
          : "") +
        (run.error ? " — " + esc(run.error) : ""),
    );
    for (const [phase, measurement] of Object.entries(run.phases ?? {})) {
      if (measurement.status !== "ok") lines.push("  - " + phase + ": " + esc(measurement.reason));
    }
  }
  if (report.selfCheck) {
    lines.push(
      "",
      "## Self-check",
      "",
      "| Metric | Absolute difference | Difference relative to the middle |",
      "| --- | ---: | ---: |",
    );
    const [first, second] = report.runs;
    if (
      !first ||
      !second ||
      !keys.some(
        (key) => Number.isFinite(first.metrics?.[key]) && Number.isFinite(second.metrics?.[key]),
      )
    )
      lines.push("| Insufficient comparable measurements | — | — |");
    for (const key of keys) {
      const a = first?.metrics?.[key],
        b = second?.metrics?.[key];
      if (!Number.isFinite(a) || !Number.isFinite(b)) continue;
      const delta = Math.abs(a - b);
      const middle = (Math.abs(a) + Math.abs(b)) / 2;
      lines.push(
        "| " +
          esc(key) +
          " | " +
          delta.toFixed(2) +
          " | " +
          (middle ? ((delta / middle) * 100).toFixed(1) + "%" : "0%") +
          " |",
      );
    }
  }
  return lines.join("\n") + "\n";
}

function missingNotes(file) {
  if (!file) return {};
  const ext = NodePath.extname(file);
  if (ext === ".json") return jsonFile(file);
  return { rust: readInput(file).trim() };
}

export function saveReport(report, output) {
  const file = NodePath.join(output, "measure.json");
  const temp = file + ".tmp";
  const fd = NodeFS.openSync(temp, "w");
  try {
    const { runs, ...header } = report;
    NodeFS.writeSync(fd, JSON.stringify(header, null, 2).slice(0, -1) + ',\n"runs": [\n');
    for (const [index, run] of runs.entries()) {
      const { samples, sampleFile, ...meta } = run;
      if (index) NodeFS.writeSync(fd, ",\n");
      NodeFS.writeSync(fd, JSON.stringify(meta).slice(0, -1) + ',"samples":');
      if (sampleFile) {
        const input = NodeFS.openSync(sampleFile, "r");
        try {
          const buffer = Buffer.alloc(65536);
          let read;
          while ((read = NodeFS.readSync(input, buffer, 0, buffer.length, null)) > 0)
            NodeFS.writeSync(fd, buffer, 0, read);
        } finally {
          NodeFS.closeSync(input);
        }
      } else NodeFS.writeSync(fd, JSON.stringify(samples ?? []));
      NodeFS.writeSync(fd, "}");
    }
    NodeFS.writeSync(fd, "\n]}\n");
  } finally {
    NodeFS.closeSync(fd);
  }
  NodeFS.renameSync(temp, file);
  NodeFS.writeFileSync(NodePath.join(output, "measure.md"), markdown(report));
}

/** The commit a program was made from, as the file beside it says, and that of the web app's source. */
function buildOf(file, source) {
  const program =
    file && NodeFS.existsSync(file) ? /\b[0-9a-f]{40}\b/.exec(readInput(file))?.[0] : undefined;
  if (!source) return program;
  const web = NodeChildProcess.spawnSync("git", ["-C", source, "rev-parse", "HEAD"], {
    encoding: "utf8",
  }).stdout?.trim();
  return [program && "server " + program, web && "source " + web].filter(Boolean).join(", ");
}

function removeOwned(root, folder) {
  if (!NodeFS.existsSync(folder)) return;
  const resolved = safePath(folder);
  const relative = NodePath.relative(root, resolved);
  if (!relative || relative.startsWith("..") || NodePath.isAbsolute(relative))
    throw new Error("Cleanup target is outside the trial folder.");
  NodeFS.rmSync(resolved, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

async function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log(
      "node trial/measure.mjs [--version typescript|rust|electron|rust-only] [--quick] [--runs N] [--self-check] [--matched] [--data synthetic-folder] [--save-data new-folder] [--missing file] [--app-root checkout] [--chrome exe] [--config JSON] [--out new-folder] [--headless]",
    );
    return;
  }
  if (!windows && platform !== "linux") throw new Error("The measurement runner needs Windows.");
  const explicitData = opts.data ? safePath(opts.data) : null;
  const root = safePath(
    NodeFS.mkdtempSync(NodePath.join(safePath(NodeOS.tmpdir()), "slop-measure-")),
  );
  const output = opts.out ? safePath(opts.out) : NodePath.join(root, "report");
  const contained = (parent) => {
    const relative = NodePath.relative(parent, output);
    return relative && !relative.startsWith("..") && !NodePath.isAbsolute(relative);
  };
  if (!contained(repo) && !contained(safePath(NodeOS.tmpdir())))
    throw new Error("Report folder must be in this worktree or temporary storage.");
  NodeFS.mkdirSync(output);
  pageFolder = output;
  const chrome =
    opts.chrome ??
    [process.env.ProgramFiles, process.env["ProgramFiles(x86)"], process.env.LOCALAPPDATA]
      .filter(Boolean)
      .map((dir) => NodePath.join(dir, "Google", "Chrome", "Application", "chrome.exe"))
      .find((file) => NodeFS.existsSync(file));
  const installed = safePath(
    opts.appRoot ??
      (NodeFS.existsSync(NodePath.join(repo, "node_modules"))
        ? repo
        : NodePath.resolve(repo, "../../..", "slop-factory")),
  );
  const common = {
    repo,
    node: process.execPath,
    chrome: chrome ?? NodePath.join(root, "chrome-not-installed.exe"),
    chromeDir: chrome ? NodePath.dirname(chrome) : NodePath.join(root, "chrome-not-installed"),
    app: NodePath.join(root, "source"),
    installed,
    electronApp: process.env.ELECTRON_APP ?? repo,
    rustUi: process.env.RUST_UI ?? NodePath.join(repo, "rust-ui"),
  };
  const config = jsonFile(opts.config ?? NodePath.join(repo, "trial", "measure-versions.json"));
  for (const version of Object.values(config)) {
    version.processes = version.processes.map(({ linux, ...spec }) =>
      windows ? spec : { ...spec, ...linux },
    );
    if (!windows && version.linux) Object.assign(version, version.linux);
    // Linux runs programs that were built there, and the file beside the fetched one is about that one.
    if (!windows) delete version.build;
  }
  const selected = opts.versions.length ? [...new Set(opts.versions)] : Object.keys(config);
  const missing = missingNotes(opts.missing);
  if (opts.matched && selected.includes("typescript") && !opts.selfCheck) {
    config["typescript-matched"] = {
      ...config.typescript,
      label: "TypeScript with optional features off",
      settings: {
        promptSuggestionsEnabled: false,
        workflowsEnabled: false,
        backgroundCompactionEnabled: false,
        mcpGatewayEnabled: false,
        guestSharingEnabled: false,
      },
    };
    missing["typescript-matched"] =
      "Prompt suggestions, workflows, background compaction, MCP gateway and guest sharing disabled.";
    selected.push("typescript-matched");
  }
  const report = {
    format: 1,
    quick: opts.quick,
    selfCheck: opts.selfCheck,
    requestedRuns: opts.runs,
    versions: [],
    runs: [],
    machine: {
      platform,
      node: process.version,
      logicalCpus: NodeOS.cpus().length,
      memoryBytes: NodeOS.totalmem(),
    },
  };
  let sourceNeeded = false;
  for (const id of selected) {
    if (!/^[a-z][a-z0-9-]*$/.test(id)) throw new Error("Invalid version id.");
    const version = config[id];
    if (!version) throw new Error("Unknown version: " + id);
    const vars = variablesFor(root, version, common);
    const specs = expand(version.processes, vars);
    const absent =
      expand(version.required ?? [], vars).some((file) => !NodeFS.existsSync(safePath(file))) ||
      specs.some((spec) => {
        const relative = NodePath.relative(common.app, spec.program);
        const mirrored = !relative.startsWith("..") && !NodePath.isAbsolute(relative);
        return !NodeFS.existsSync(
          safePath(mirrored ? NodePath.join(installed, relative) : spec.program),
        );
      });
    const status = absent ? "not there" : version.pending ? "configuration pending" : "ready";
    const notes = missing[id];
    report.versions.push({
      id,
      label: version.label,
      mode: version.mode,
      status,
      build: buildOf(
        version.build && expand(version.build, vars),
        version.source ? installed : null,
      ),
      missing: Array.isArray(notes)
        ? notes.join("; ")
        : (notes ?? (id === "typescript" ? "reference" : "missing features not supplied")),
    });
    if (status === "ready" && version.source) sourceNeeded = true;
  }
  saveReport(report, output);
  if (!report.versions.some((version) => version.status === "ready")) {
    console.log("No requested program is available. Report: " + output);
    return;
  }
  try {
    assertMemory(2.5);
    if (Number(process.versions.node.split(".")[0]) < 26)
      throw new Error("The measurement runner needs Node 26 or later.");
    if (sourceNeeded || !opts.data) mirrorSource(installed, common.app);
    let source = explicitData;
    if (source && !NodeFS.existsSync(NodePath.join(source, "statev2.sqlite")))
      source = safePath(NodePath.join(source, "userdata"));
    // Without data this run makes the first thread. It also fills Node's compile cache, which goes
    // by the path of the source copy, so today's app needs it with data that was kept as well.
    const warm = report.versions.some((v) => v.id.startsWith("typescript") && v.status === "ready");
    const seed = NodePath.join(root, "seed");
    const first =
      !source || warm
        ? await startRun(seed, config.typescript, common, { samples: [], phases: {} }, opts, true)
        : null;
    if (!source) {
      const data = first;
      const stage = NodePath.join(root, "fixture-input");
      await copyDatabase(data, stage);
      NodeFS.mkdirSync(NodePath.join(stage, "secrets"));
      const generated = NodePath.join(root, "fixture");
      execFileSync(
        process.execPath,
        [NodePath.join(repo, "rust/bench/make-data.mjs"), stage, generated],
        { cwd: root, stdio: "ignore" },
      );
      source = NodePath.join(generated, "userdata");
      makeEveryday(source);
      if (opts.saveData) {
        const kept = safePath(opts.saveData);
        await copyDatabase(source, NodePath.join(kept, "userdata"));
        moveHome(NodePath.join(kept, "userdata"), kept);
      }
    }
    const reference = NodePath.join(root, "reference");
    await copyDatabase(source, reference);
    const db = new DatabaseSync(NodePath.join(reference, "statev2.sqlite"), { readOnly: true });
    try {
      const long = db
        .prepare(
          "SELECT count(*) AS n FROM orchestration_v2_projection_runs WHERE thread_id = 'bench-long'",
        )
        .get().n;
      if (long < 100)
        throw new Error("Fixture must have a bench-long thread with at least 100 turns.");
      if (
        db
          .prepare(
            "SELECT count(*) AS n FROM orchestration_v2_projection_runs WHERE status IN ('preparing','starting','running','waiting','queued')",
          )
          .get().n
      )
        throw new Error("Fixture contains active replies. Use a finished synthetic fixture.");
      report.fixture = {
        longTurns: long,
        threads: db.prepare("SELECT count(*) AS n FROM orchestration_v2_projection_threads").get()
          .n,
      };
      opts.longMessages = db
        .prepare(
          "SELECT message_id FROM orchestration_v2_projection_messages WHERE thread_id = 'bench-long' ORDER BY created_at DESC LIMIT 40",
        )
        .all()
        .map((row) => row.message_id);
      if (!opts.longMessages.length) throw new Error("Long thread has no messages.");
      const workspaces = db
        .prepare(
          "SELECT workspace_root AS folder FROM projection_projects WHERE deleted_at IS NULL UNION SELECT worktree_path AS folder FROM projection_threads WHERE deleted_at IS NULL AND worktree_path IS NOT NULL",
        )
        .all();
      for (const row of workspaces) {
        const resolved = safePath(row.folder);
        const allowed = NodePath.relative(opts.data ? NodePath.dirname(source) : root, resolved);
        if (allowed.startsWith("..") || NodePath.isAbsolute(allowed))
          throw new Error("Fixture contains a project outside its synthetic trial folder.");
      }
    } finally {
      db.close();
    }
    const sizeCache = new Map();
    const sizes = Object.fromEntries(
      report.versions
        .filter((v) => v.status === "ready")
        .map((v) => [
          v.id,
          programSizes(expand(config[v.id], variablesFor(root, config[v.id], common)), sizeCache),
        ]),
    );
    for (let round = 0; round < opts.runs; round++) {
      for (const id of roundOrder(
        report.versions.filter((v) => v.status === "ready").map((v) => v.id),
        round,
      )) {
        abort.signal.throwIfAborted();
        assertMemory(2.5);
        const run = NodePath.join(root, id + "-" + (round + 1));
        const version = config[id];
        const vars = variablesFor(run, version, common);
        await copyDatabase(reference, vars.data);
        moveHome(vars.data, vars.home);
        const entry = {
          version: id,
          round: round + 1,
          status: "failed",
          samples: [],
          phases: {},
          sizes: sizes[id],
        };
        report.runs.push(entry);
        console.log("Measuring " + id + ", round " + entry.round);
        try {
          await startRun(run, version, common, entry, opts);
          // The first start has a new window profile and empty caches. This one is what daily use is like.
          // Opening the long thread does not count here: some windows remember that it was open.
          const later = { samples: [], phases: {} };
          await startRun(run, version, common, later, { ...opts, onlyStart: true }).then(
            () =>
              Object.assign(entry.times, {
                "later start serverMs": later.times.serverMs,
                "later start listMs": later.times.listMs,
              }),
            (error) =>
              (entry.phases["later start"] = { status: "unavailable", reason: error.message }),
          );
        } catch (error) {
          entry.error = error.message;
        }
        entry.metrics = summarizeRun(entry);
        entry.sampleFile = NodePath.join(root, id + "-" + (round + 1) + "-samples.json");
        NodeFS.writeFileSync(entry.sampleFile, JSON.stringify(entry.samples));
        delete entry.samples;
        saveReport(report, output);
        removeOwned(root, run);
        if (abort.signal.aborted || NodeOS.freemem() < GiB) throw new Error("Measurement stopped.");
      }
    }
  } catch (error) {
    report.error = error.message;
    process.exitCode = 1;
  } finally {
    for (const name of ["reference", "fixture", "fixture-input", "seed", "source", "node-cache"]) {
      try {
        removeOwned(root, NodePath.join(root, name));
      } catch (error) {
        report.cleanupError = error.message;
        process.exitCode = 1;
      }
    }
    saveReport(report, output);
    for (const run of report.runs) if (run.sampleFile) NodeFS.unlinkSync(run.sampleFile);
    console.log("Report: " + output);
  }
  if (report.runs.some((run) => run.status !== "ok")) process.exitCode = 1;
}

if (import.meta.main) {
  for (const signal of ["SIGINT", "SIGTERM"])
    process.on(signal, () => abort.abort(new Error("Interrupted.")));
  try {
    await main();
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
