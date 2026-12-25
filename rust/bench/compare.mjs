// Times the TypeScript and the Rust server on the same data (`make-data.mjs` makes it), as release builds:
//   node bench/compare.mjs <new folder> [runs]
// Memory and CPU cover a server and every process it starts, and are read from /proc: only on Linux.
import * as NodeChildProcess from "node:child_process";
import * as NodeFS from "node:fs";
import * as NodePath from "node:path";
import * as NodeTimersPromises from "node:timers/promises";
import * as NodeUtil from "node:util";

const [folder, runs = "5"] = process.argv.slice(2);
const rust = NodePath.resolve(import.meta.dirname, "..");
const cli = NodePath.resolve(rust, "../apps/server/dist/bin.mjs");
const env = { ...process.env, T3CODE_TELEMETRY_ENABLED: "false", T3CODE_NO_BROWSER: "1" };
const run = NodeUtil.promisify(NodeChildProcess.execFile);
const linux = NodeFS.existsSync("/proc/self/stat");
const LONG = "bench-long";

const servers = {
  TypeScript: {
    port: 16773,
    command: process.execPath,
    args: (base) => [cli, "serve", "--base-dir", base, "--port", "16773"],
  },
  Rust: {
    port: 16774,
    command: NodePath.join(
      rust,
      "target/release",
      NodePath.sep === "\\" ? "slop-factory-server.exe" : "slop-factory-server",
    ),
    args: (base) => ["--data-dir", NodePath.join(base, "userdata"), "--port", "16774"],
  },
};

const issued = await run(
  process.execPath,
  [cli, "auth", "session", "issue", "--base-dir", folder, "--token-only"],
  { env },
);
const token = issued.stdout.split("\n").find((line) => line.startsWith("ey"));
const headers = { authorization: `Bearer ${token}` };

function family(root) {
  const parents = new Map();
  for (const name of NodeFS.readdirSync("/proc")) {
    if (!/^\d+$/.test(name)) continue;
    try {
      parents.set(
        Number(name),
        Number(NodeFS.readFileSync(`/proc/${name}/stat`, "utf8").split(") ").at(-1).split(" ")[1]),
      );
    } catch {}
  }
  const found = new Set([root]);
  for (let size = 0; size !== found.size;) {
    size = found.size;
    for (const [pid, parent] of parents) if (found.has(parent)) found.add(pid);
  }
  return [...found];
}
// Proportional memory, so pages that processes share count once.
const memory = (pid) =>
  !linux
    ? NaN
    : family(pid).reduce((total, id) => {
        try {
          return (
            total +
            Number(
              /^Pss:\s+(\d+)/m.exec(NodeFS.readFileSync(`/proc/${id}/smaps_rollup`, "utf8"))[1],
            ) /
              1024
          );
        } catch {
          return total;
        }
      }, 0);
const cpuMs = (pid) =>
  !linux
    ? NaN
    : family(pid).reduce((total, id) => {
        try {
          const fields = NodeFS.readFileSync(`/proc/${id}/stat`, "utf8")
            .split(") ")
            .at(-1)
            .split(" ");
          return total + (Number(fields[11]) + Number(fields[12])) * 10;
        } catch {
          return total;
        }
      }, 0);

/** Opens a stream and resolves when its first answer is complete. The answer is not parsed. */
function open(port, tag, payload, onFrame) {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`ws://127.0.0.1:${port}/ws?orchestrationProtocol=2&frameParts=1`, {
      headers,
    });
    let start = 0;
    socket.onopen = () => {
      start = performance.now();
      socket.send(
        JSON.stringify({
          _tag: "Request",
          id: 0,
          tag,
          payload: { ...payload, requestCompletionMarker: true },
          headers: [],
        }),
      );
    };
    socket.onerror = () => reject(new Error(`${tag}: no connection`));
    socket.onmessage = ({ data }) => {
      if (data[0] === "\u001e") return;
      if (data.startsWith('{"_tag":"Exit"')) return reject(new Error(data.slice(0, 400)));
      if (data.endsWith("}]}")) socket.send('{"_tag":"Ack","requestId":0}');
      if (data.includes('"kind":"synchronized"'))
        resolve({ ms: performance.now() - start, socket });
      onFrame?.(data);
    };
  });
}
async function time(port, tag, payload) {
  const { ms, socket } = await open(port, tag, payload);
  socket.close();
  return ms;
}
const list = (port) => time(port, "orchestration.subscribeShell", {});
const recent = (port) =>
  time(port, "orchestration.subscribeThread", { threadId: LONG, acceptBoundedSnapshot: true });
const whole = (port) => time(port, "orchestration.subscribeThread", { threadId: LONG });
const median = (values) => values.toSorted((a, b) => a - b)[Math.floor(values.length / 2)];
async function repeat(count, action) {
  const values = [];
  for (let index = 0; index < count; index += 1) values.push(await action());
  return median(values);
}

async function start(name, base) {
  const { command, args, port } = servers[name];
  const begun = performance.now();
  const child = NodeChildProcess.spawn(command, args(base), {
    env,
    cwd: NodePath.dirname(cli),
    stdio: "ignore",
  });
  for (;;) {
    if (child.exitCode !== null) throw new Error(`${name} stopped`);
    try {
      await list(port);
      return { child, port, ready: performance.now() - begun };
    } catch {
      await NodeTimersPromises.setTimeout(5);
    }
  }
}
async function stop(child) {
  const gone = new Promise((resolve) => child.once("exit", resolve));
  child.kill();
  await gone;
}

async function measure(name, base) {
  const { child, port, ready } = await start(name, base);
  await NodeTimersPromises.setTimeout(8_000);
  const result = { "start to first full list, ms": ready, "memory idle, MB": memory(child.pid) };
  const idleBefore = cpuMs(child.pid);
  await NodeTimersPromises.setTimeout(4_000);
  result["CPU idle, ms per second"] = (cpuMs(child.pid) - idleBefore) / 4;
  await repeat(3, () => list(port));
  result["list 305 threads, ms"] = await repeat(15, () => list(port));
  await repeat(3, () => recent(port));
  result["open long thread, last turns, ms"] = await repeat(15, () => recent(port));
  result["open long thread, all of it, ms"] = await repeat(5, () => whole(port));
  let answers = 0;
  let peak = 0;
  const cpuBefore = cpuMs(child.pid);
  const end = performance.now() + 5_000;
  const client = async () => {
    while (performance.now() < end) {
      await list(port);
      await recent(port);
      answers += 2;
    }
  };
  const watch = (async () => {
    while (performance.now() < end) {
      peak = Math.max(peak, memory(child.pid));
      await NodeTimersPromises.setTimeout(250);
    }
  })();
  await Promise.all([watch, ...Array.from({ length: 8 }, client)]);
  result["8 clients: answers per second"] = answers / 5;
  result["8 clients: CPU ms per answer"] = (cpuMs(child.pid) - cpuBefore) / answers;
  result["8 clients: peak memory, MB"] = peak;
  await stop(child);
  return result;
}

/** CPU a server spends while one turn streams to `viewers` open windows. */
async function streaming(base, viewers, follower) {
  const writer = await start("TypeScript", base);
  const reader = follower ? await start("Rust", base) : writer;
  await NodeTimersPromises.setTimeout(6_000);
  let events = 0;
  const sockets = await Promise.all(
    Array.from({ length: viewers }, () =>
      open(
        reader.port,
        "orchestration.subscribeThread",
        { threadId: LONG, acceptBoundedSnapshot: true },
        (data) => {
          events += data.split('"kind":"event"').length - 1;
        },
      ),
    ),
  );
  const before = cpuMs(reader.child.pid);
  await run(process.execPath, [cli, "thread", "send", LONG, "go on", "--base-dir", base], { env });
  await NodeTimersPromises.setTimeout(9_000);
  const spent = cpuMs(reader.child.pid) - before;
  for (const { socket } of sockets) socket.close();
  if (follower) await stop(reader.child);
  await stop(writer.child);
  return { spent, events: viewers ? events / viewers : 0 };
}

const results = { TypeScript: [], Rust: [] };
const bases = {};
for (const name of Object.keys(servers)) {
  bases[name] = NodePath.join(folder, `run-${name}`);
  NodeFS.rmSync(bases[name], { recursive: true, force: true });
  NodeFS.cpSync(NodePath.join(folder, "userdata"), NodePath.join(bases[name], "userdata"), {
    recursive: true,
  });
}
for (let index = 0; index < Number(runs); index += 1) {
  for (const name of Object.keys(servers)) {
    results[name].push(await measure(name, bases[name]));
    console.error(`run ${index + 1}: ${name} done`);
  }
}
const spread = (values, digits) => {
  const shown = (value) => value.toFixed(digits);
  return `${shown(median(values))} (${shown(Math.min(...values))} to ${shown(Math.max(...values))})`;
};
console.log(
  `| Median of ${runs} runs (lowest to highest) | TypeScript | Rust |\n| --- | --- | --- |`,
);
for (const key of Object.keys(results.Rust[0])) {
  const cells = Object.values(results).map((list) => {
    const values = list.map((entry) => entry[key]);
    return spread(values, Math.max(...values) < 20 ? 1 : 0);
  });
  console.log(`| ${key} | ${cells.join(" | ")} |`);
}

if (linux) {
  const none = [],
    ts = [],
    rs = [];
  let seen;
  for (let index = 0; index < 3; index += 1) {
    none.push((await streaming(bases.TypeScript, 0, false)).spent);
    seen = await streaming(bases.TypeScript, 10, false);
    ts.push(seen.spent);
    const follower = await streaming(bases.TypeScript, 10, true);
    rs.push(follower.spent);
    console.error(`stream ${index + 1}: ${seen.events} and ${follower.events} events per window`);
  }
  console.log(
    `\nCPU ms during one streamed turn: TypeScript with no window ${spread(none, 0)}, TypeScript with 10 windows ${spread(ts, 0)}, Rust with 10 windows ${spread(rs, 0)}`,
  );
}
