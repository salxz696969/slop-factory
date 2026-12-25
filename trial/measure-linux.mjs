// Does on Linux what measure-windows.ps1 does on Windows: starts the programs and counts what they use.
// Only for trying measure.mjs in the cloud. Linux has no jobs, so a program that lives shorter than a
// sample is missed, and totals are those of the processes that were seen.
import * as NodeChildProcess from "node:child_process";
import * as NodeCrypto from "node:crypto";
import * as NodeFS from "node:fs";
import * as NodeReadline from "node:readline";

const TICK_MS = 10;
const read = (file) => {
  try {
    return NodeFS.readFileSync(file, "utf8");
  } catch {
    return "";
  }
};
const pids = () => NodeFS.readdirSync("/proc").filter((name) => /^\d+$/.test(name));

function look(pid) {
  const stat = read(`/proc/${pid}/stat`);
  if (!stat) return null;
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  if (fields[0] === "Z" || fields[0] === "X") return null;
  return {
    pid: Number(pid),
    parent: Number(fields[1]),
    started: Number(fields[19]),
    cpuMs: (Number(fields[11]) + Number(fields[12])) * TICK_MS,
  };
}

function measure(row) {
  const memory = read(`/proc/${row.pid}/smaps_rollup`);
  const kB = (name) => Number(new RegExp(`^${name}:\\s+(\\d+)`, "m").exec(memory)?.[1] ?? 0) * 1024;
  return {
    ...row,
    privateBytes: kB("Private_Clean") + kB("Private_Dirty") + kB("Swap"),
    workingSet: kB("Rss"),
    writeBytes: Number(/^wchar: (\d+)/m.exec(read(`/proc/${row.pid}/io`))?.[1] ?? 0),
  };
}

export class LinuxSupervisor {
  constructor(env) {
    this.env = env;
    this.urls = {};
    this.ready = Promise.resolve();
    this.jobs = new Map();
  }
  async start(spec, cwd) {
    const mark = `MEASURE_JOB=${NodeCrypto.randomUUID()}`;
    const child = NodeChildProcess.spawn(spec.program, spec.args, {
      cwd: spec.cwd ?? cwd,
      env: { ...this.env, ...spec.env, MEASURE_JOB: mark.slice("MEASURE_JOB=".length) },
      stdio: ["ignore", "pipe", "pipe"],
    });
    const job = { child, mark, printed: [], seen: new Map() };
    this.jobs.set(spec.id, job);
    await new Promise((resolve, reject) => child.once("spawn", resolve).once("error", reject));
    for (const stream of [child.stdout, child.stderr])
      NodeReadline.createInterface({ input: stream }).on("line", (line) => {
        const pairing = /pairingUrl:\s*(\S+)/i.exec(line)?.[1];
        if (pairing) this.urls[spec.id] = pairing;
        else job.printed = [...job.printed, line].slice(-25);
      });
    return { pid: child.pid };
  }
  /** Children of a member belong too, and so does whoever still has the mark after its parent ended. */
  members(job) {
    const all = pids().flatMap((pid) => look(pid) ?? []);
    const inside = new Set();
    for (let grown = true; grown;) {
      grown = false;
      for (const row of all) {
        if (inside.has(row.pid)) continue;
        const known = job.seen.get(`${row.pid}:${row.started}`);
        const belongs =
          known ||
          row.pid === job.child.pid ||
          inside.has(row.parent) ||
          read(`/proc/${row.pid}/environ`).includes(job.mark);
        if (!belongs) continue;
        inside.add(row.pid);
        grown = true;
      }
    }
    return all.filter((row) => inside.has(row.pid));
  }
  snapshot(job) {
    const rows = this.members(job).map(measure);
    for (const row of rows) job.seen.set(`${row.pid}:${row.started}`, row);
    const seen = [...job.seen.values()];
    const sum = (field) => seen.reduce((total, row) => total + row[field], 0);
    return {
      root: job.child.pid,
      active: rows.length,
      total: seen.length,
      cpuMs: sum("cpuMs"),
      writeBytes: sum("writeBytes"),
      rows,
    };
  }
  async call(op, { key, port } = {}) {
    if (op === "printed") return { lines: this.jobs.get(key).printed };
    if (op === "listener") {
      const hex = port.toString(16).toUpperCase().padStart(4, "0");
      const inodes = (read("/proc/net/tcp") + read("/proc/net/tcp6"))
        .split("\n")
        .map((line) => line.trim().split(/\s+/))
        .filter((part) => part[1]?.endsWith(`:${hex}`) && part[3] === "0A")
        .map((part) => `socket:[${part[9]}]`);
      for (const [owner, job] of this.jobs)
        for (const { pid } of this.members(job))
          for (const fd of NodeFS.readdirSync(`/proc/${pid}/fd`))
            try {
              if (inodes.includes(NodeFS.readlinkSync(`/proc/${pid}/fd/${fd}`)))
                return { pid, owner };
            } catch {}
      return { pid: inodes.length ? 1 : 0, owner: null };
    }
    if (op === "stop") {
      for (const job of this.jobs.values()) {
        for (const end = Date.now() + 5000; Date.now() < end;) {
          const left = this.members(job);
          if (!left.length) break;
          for (const { pid } of left)
            try {
              process.kill(pid, "SIGKILL");
            } catch {}
          await new Promise((resolve) => setTimeout(resolve, 50));
        }
      }
      this.jobs.clear();
      return { stopped: true };
    }
    const self = measure(look(process.pid));
    return {
      jobs: [...this.jobs].map(([name, job]) => ({ key: name, snapshot: this.snapshot(job) })),
      pairing: {},
      helper: self,
    };
  }
  async close() {
    await this.call("stop");
  }
}
