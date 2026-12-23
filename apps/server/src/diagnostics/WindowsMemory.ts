import type { ServerProcessDiagnosticsEntry } from "@t3tools/contracts";
import * as HostProcess from "@t3tools/shared/HostProcess";
import { windowsPowerShellPath } from "@t3tools/shared/windowsSystem";
import * as Effect from "effect/Effect";
import * as Option from "effect/Option";

import type * as ProcessRunner from "../processRunner.ts";

export interface WindowsMemoryRow {
  readonly pid: number;
  readonly ppid: number;
  readonly bytes: number;
  readonly name: string;
}

type MemoryGroup = "agent" | "terminal" | "server" | "other";

const AGENTS = new Set([
  "claude",
  "codex",
  "cursor-agent",
  "opencode",
  "gemini",
  "grok",
  "kiro-cli",
]);
const SHELLS = new Set(["cmd", "powershell", "pwsh", "bash", "wsl", "openconsole", "conhost"]);
// What starts the server from source: `node` through `cmd` wrappers.
const LAUNCHERS = new Set(["node", "cmd"]);

// Private memory, as Task Manager shows it: adding up working sets would count shared pages once per
// program. The query leaves itself out.
const LIST_MEMORY_SCRIPT =
  "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); " +
  "Get-CimInstance Win32_PerfRawData_PerfProc_Process " +
  "-Property Name,IDProcess,CreatingProcessID,WorkingSetPrivate -ErrorAction Stop | " +
  "Where-Object { $_.IDProcess -gt 0 -and $_.IDProcess -ne $PID } | " +
  "ForEach-Object { '{0}|{1}|{2}|{3}' -f $_.IDProcess, $_.CreatingProcessID, $_.WorkingSetPrivate, $_.Name }";

export function parseWindowsMemoryRows(stdout: string): ReadonlyArray<WindowsMemoryRow> {
  return stdout.split(/\r?\n/).flatMap((line) => {
    const match = /^(\d+)\|(\d+)\|(\d+)\|(.+)$/.exec(line.trim());
    if (!match) return [];
    // Windows numbers programs that share a name: "node", "node#1".
    const name = match[4]!.replace(/#\d+$/, "").trim();
    return name === ""
      ? []
      : [{ pid: Number(match[1]), ppid: Number(match[2]), bytes: Number(match[3]), name }];
  });
}

/** One entry per program and group. `status` carries the group, `childPids` the other instances. */
export function summarizeWindowsMemory(
  rows: ReadonlyArray<WindowsMemoryRow>,
  serverPid: number,
): ReadonlyArray<ServerProcessDiagnosticsEntry> {
  const byPid = new Map(rows.map((row) => [row.pid, row]));
  /** The program, its parent, and so on. Windows reuses ids, so a chain can loop. */
  const ancestry = (pid: number): ReadonlyArray<WindowsMemoryRow> => {
    const chain = new Map<number, WindowsMemoryRow>();
    for (let row = byPid.get(pid); row && !chain.has(row.pid); row = byPid.get(row.ppid)) {
      chain.set(row.pid, row);
    }
    return [...chain.values()];
  };

  const appPids = new Set<number>();
  for (const row of ancestry(serverPid)) {
    if (row.pid !== serverPid && !LAUNCHERS.has(row.name.toLowerCase())) break;
    appPids.add(row.pid);
  }

  const groupOf = (row: WindowsMemoryRow): { group: MemoryGroup; name: string } => {
    const chain = ancestry(row.pid);
    const appIndex = chain.findIndex(({ pid }) => appPids.has(pid));
    if (appIndex === -1) return { group: "other", name: row.name };
    const started = chain.slice(0, appIndex);
    // An agent's own shells and tools count towards the agent.
    const agent = started.find(({ name }) => AGENTS.has(name.toLowerCase()));
    if (agent) return { group: "agent", name: agent.name.toLowerCase() };
    // Vite and other helpers start through shells too, so only the server's own shells count.
    const terminal = started.some(
      ({ name, ppid }) => ppid === serverPid && SHELLS.has(name.toLowerCase()),
    );
    return terminal ? { group: "terminal", name: "terminal" } : { group: "server", name: "server" };
  };

  const totals = new Map<
    string,
    { group: MemoryGroup; name: string; bytes: number; pids: number[] }
  >();
  for (const row of rows) {
    const { group, name } = groupOf(row);
    const key = `${group}:${name.toLowerCase()}`;
    const total = totals.get(key) ?? { group, name, bytes: 0, pids: [] };
    total.bytes += row.bytes;
    total.pids.push(row.pid);
    totals.set(key, total);
  }
  return [...totals.values()]
    .toSorted((left, right) => right.bytes - left.bytes)
    .map(({ group, name, bytes, pids: [pid, ...childPids] }) => ({
      pid: pid!,
      startTimeMs: 0,
      ppid: 0,
      pgid: Option.none(),
      status: group,
      cpuPercent: 0,
      rssBytes: bytes,
      elapsed: "0:00",
      command: name,
      name,
      depth: 0,
      childPids,
    }));
}

/** Memory of every program on this Windows computer, or null when it cannot be read. */
export const readWindowsMemory = Effect.fn("diagnostics.readWindowsMemory")(function* (
  runner: ProcessRunner.ProcessRunner["Service"],
) {
  if ((yield* HostProcess.Platform) !== "win32") return null;
  const result = yield* runner
    .run({
      command: windowsPowerShellPath(yield* HostProcess.Environment),
      args: ["-NoProfile", "-NonInteractive", "-Command", LIST_MEMORY_SCRIPT],
      timeout: "20 seconds",
      maxOutputBytes: 262_144,
      outputMode: "truncate",
      timeoutBehavior: "timedOutResult",
    })
    .pipe(Effect.option);
  if (Option.isNone(result) || result.value.code !== 0 || result.value.stdoutTruncated) return null;
  const rows = parseWindowsMemoryRows(result.value.stdout);
  return rows.length === 0 ? null : summarizeWindowsMemory(rows, process.pid);
});
