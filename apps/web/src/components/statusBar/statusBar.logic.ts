import type { ServerProcessDiagnosticsEntry, ServerProviderUsageWindow } from "@t3tools/contracts";
import { remainingPercent } from "@t3tools/shared/usageLimits";

import { nextPoolReset, type ThreadDetailsLimits } from "../chat/ThreadDetailsUsage.logic";

export const RAM_WARNING_PERCENT = 90;

// The dark theme's success, warning and error tones, as numbers so they can be mixed.
const GREEN = [0, 188, 125] as const;
const YELLOW = [255, 185, 0] as const;
const RED = [255, 100, 103] as const;

/** Green when empty, yellow at half, red when full. */
export function ringColor(usedPercent: number): string {
  const used = Math.min(100, Math.max(0, usedPercent));
  const [from, to, share] = used <= 50 ? [GREEN, YELLOW, used / 50] : [YELLOW, RED, used / 50 - 1];
  const mixed = from.map((value, index) => Math.round(value + (to[index]! - value) * share));
  return `rgb(${mixed.join(" ")})`;
}

/** Time left in the short form a terminal shows: "6d", "4h30m", "12m". */
export function formatTimeLeft(ms: number): string {
  const minutes = Math.max(0, Math.ceil(ms / 60_000));
  if (minutes >= 24 * 60) return `${Math.floor(minutes / (24 * 60))}d`;
  const hours = Math.floor(minutes / 60);
  return hours > 0 ? `${hours}h${String(minutes % 60).padStart(2, "0")}m` : `${minutes}m`;
}

export interface UsageRingReading {
  readonly key: string;
  readonly kind: ServerProviderUsageWindow["kind"];
  readonly label: string;
  readonly usedPercent: number;
  readonly timeLeft: string | null;
}

/** The session limit, then the weekly one; the first two limits for agents that have neither. */
export function usageRings(
  limits: ThreadDetailsLimits | null,
  now: number,
): ReadonlyArray<UsageRingReading> {
  if (limits === null) return [];
  const windows = limits.kind === "pool" ? limits.windows : limits.limits.windows;
  const readings = windows.map((window) => {
    const pooled = "members" in window;
    const resetsAt = pooled
      ? (nextPoolReset(window, now)?.at ?? null)
      : window.resetsAt
        ? Date.parse(window.resetsAt)
        : null;
    return {
      id: window.id,
      kind: window.kind,
      reading: {
        key: `${window.kind}:${window.id}`,
        kind: window.kind,
        label: window.label,
        usedPercent: 100 - (pooled ? window.remainingPercent : remainingPercent(window)),
        timeLeft: resetsAt !== null && resetsAt > now ? formatTimeLeft(resetsAt - now) : null,
      },
    };
  });
  const session = readings.find(({ kind }) => kind === "session");
  // Claude also has weekly limits for one model; `seven_day` is the general one.
  const weekly =
    readings.find(({ id }) => id === "seven_day") ?? readings.find(({ kind }) => kind === "weekly");
  const shown = [session, weekly].filter((entry) => entry !== undefined);
  return (shown.length > 0 ? shown : readings.slice(0, 2)).map(({ reading }) => reading);
}

export interface MemoryRow {
  readonly key: string;
  readonly kind: "agent" | "terminal" | "server" | "chrome" | "program" | "rest";
  readonly name: string;
  readonly bytes: number;
}

const SHOWN_PROGRAMS = 4;

/** Slop Factory's own parts, then Chrome, the largest other programs and one row for the rest. */
export function memoryRows(
  entries: ReadonlyArray<ServerProcessDiagnosticsEntry>,
  usedBytes: number,
): { readonly own: ReadonlyArray<MemoryRow>; readonly others: ReadonlyArray<MemoryRow> } {
  const rows = entries.map((entry): MemoryRow => {
    const name = entry.name ?? entry.command;
    const kind =
      entry.status === "agent" || entry.status === "terminal" || entry.status === "server"
        ? entry.status
        : name.toLowerCase() === "chrome"
          ? "chrome"
          : "program";
    return { key: `${kind}:${name}`, kind, name, bytes: entry.rssBytes };
  });
  const own = rows.filter(({ kind }) => kind !== "program" && kind !== "chrome");
  const others = [
    ...rows.filter(({ kind }) => kind === "chrome"),
    ...rows.filter(({ kind }) => kind === "program").slice(0, SHOWN_PROGRAMS),
  ];
  const rest = usedBytes - [...own, ...others].reduce((total, { bytes }) => total + bytes, 0);
  return {
    own,
    others: rest > 0 ? [...others, { key: "rest", kind: "rest", name: "", bytes: rest }] : others,
  };
}
