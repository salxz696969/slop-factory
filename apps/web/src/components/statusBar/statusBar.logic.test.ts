import type { ServerProviderUsageWindow } from "@t3tools/contracts";
import * as Option from "effect/Option";
import { describe, expect, it } from "vite-plus/test";

import { formatTimeLeft, memoryRows, ringColor, usageRings } from "./statusBar.logic";

const now = Date.parse("2026-05-05T10:00:00.000Z");

describe("status bar", () => {
  it("fades from green through yellow to red", () => {
    expect([0, 50, 100, 140].map(ringColor)).toEqual([
      "rgb(0 188 125)",
      "rgb(255 185 0)",
      "rgb(255 100 103)",
      "rgb(255 100 103)",
    ]);
  });

  it("shortens the time left", () => {
    const minute = 60_000;
    expect([12, 270, 65, 24 * 60, 6.9 * 24 * 60].map((m) => formatTimeLeft(m * minute))).toEqual([
      "12m",
      "4h30m",
      "1h05m",
      "1d",
      "6d",
    ]);
  });

  it("shows the session limit, then the general weekly limit", () => {
    const windows: ServerProviderUsageWindow[] = [
      { id: "seven_day_opus", kind: "weekly", label: "Opus", usedPercent: 90 },
      {
        id: "seven_day",
        kind: "weekly",
        label: "Weekly",
        usedPercent: 40,
        resetsAt: "2026-05-11T12:00:00.000Z",
      },
      {
        id: "five_hour",
        kind: "session",
        label: "Session",
        usedPercent: 12,
        resetsAt: "2026-05-05T14:30:00.000Z",
      },
    ];
    const rings = usageRings(
      { kind: "instance", limits: { checkedAt: "2026-05-05T10:00:00.000Z", windows } },
      now,
    );
    expect(rings.map(({ label, usedPercent, timeLeft }) => [label, usedPercent, timeLeft])).toEqual(
      [
        ["Session", 12, "4h30m"],
        ["Weekly", 40, "6d"],
      ],
    );
  });

  it("puts everything it does not list in one last row", () => {
    const entry = (status: string, name: string, rssBytes: number) => ({
      pid: 1,
      startTimeMs: 0,
      ppid: 0,
      pgid: Option.none(),
      status,
      cpuPercent: 0,
      rssBytes,
      elapsed: "0:00",
      command: name,
      name,
      depth: 0,
      childPids: [],
    });
    const { own, others } = memoryRows(
      [
        entry("agent", "claude", 30),
        ...["a", "b", "c", "d", "e"].map((name) => entry("other", name, 10)),
        entry("other", "chrome", 5),
      ],
      100,
    );
    expect(own.map(({ kind, bytes }) => [kind, bytes])).toEqual([["agent", 30]]);
    expect(others.map(({ kind, bytes }) => [kind, bytes])).toEqual([
      ["chrome", 5],
      ["program", 10],
      ["program", 10],
      ["program", 10],
      ["program", 10],
      ["rest", 25],
    ]);
  });
});
