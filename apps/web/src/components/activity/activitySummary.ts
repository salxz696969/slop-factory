import type { ActivityEvent } from "@t3tools/shared/activityLog";

const MINUTE = 60_000;
/** Two stretches in one thread this close together read as one. */
const JOIN_GAP = 5 * MINUTE;

export interface TimeTotal {
  readonly key: string;
  readonly name: string;
  readonly threadId?: string;
  readonly seconds: number;
}

export interface TimelineRow {
  readonly start: number;
  readonly end: number;
  readonly place: string | undefined;
  readonly page: string | undefined;
  readonly threadId: string | undefined;
  readonly panels: ReadonlyArray<string>;
  readonly seconds: number;
  readonly messages: number;
}

export interface ActivitySummary {
  readonly seconds: number;
  readonly messages: number;
  readonly finished: number;
  readonly projects: ReadonlyArray<TimeTotal>;
  readonly threads: ReadonlyArray<TimeTotal>;
  readonly panels: ReadonlyArray<TimeTotal>;
  readonly sites: ReadonlyArray<{ readonly name: string; readonly count: number }>;
  readonly shortcuts: ReadonlyArray<{
    readonly name: string;
    readonly keys: string | undefined;
    readonly count: number;
  }>;
  /** Newest first. */
  readonly timeline: ReadonlyArray<TimelineRow>;
}

/** Midnight today, or on Monday of this week, on this computer's clock. */
export function periodStart(period: "today" | "week", now: Date): Date {
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  if (period === "week") start.setDate(start.getDate() - ((start.getDay() + 6) % 7));
  return start;
}

const byMost = <Row>(rows: Iterable<Row>, size: (row: Row) => number) =>
  [...rows].toSorted((left, right) => size(right) - size(left));

export function summarizeActivity(events: ReadonlyArray<ActivityEvent>): ActivitySummary {
  const projects = new Map<string, TimeTotal>();
  const threads = new Map<string, TimeTotal>();
  const panels = new Map<string, TimeTotal>();
  const sites = new Map<string, number>();
  const shortcuts = new Map<string, { name: string; keys: string | undefined; count: number }>();
  const timeline: TimelineRow[] = [];
  const addTime = (totals: Map<string, TimeTotal>, row: TimeTotal) => {
    const seconds = (totals.get(row.key)?.seconds ?? 0) + row.seconds;
    totals.set(row.key, { ...row, seconds });
  };
  let seconds = 0;
  let messages = 0;
  let finished = 0;

  // Two windows and the server write to one log, so its lines are only nearly in order.
  for (const event of events.toSorted((left, right) => left.at.localeCompare(right.at))) {
    switch (event.type) {
      case "time": {
        seconds += event.seconds;
        const { project, threadId, panel } = event;
        if (project) {
          addTime(projects, { key: project, name: project, seconds: event.seconds });
        }
        if (threadId) {
          addTime(threads, {
            key: threadId,
            name: project ?? "",
            threadId,
            seconds: event.seconds,
          });
        }
        if (panel) addTime(panels, { key: panel, name: panel, seconds: event.seconds });

        const end = Date.parse(event.at);
        const start = end - event.seconds * 1000;
        const last = timeline.at(-1);
        const continues =
          last !== undefined &&
          last.threadId === threadId &&
          last.place === project &&
          last.page === event.page &&
          start - last.end < JOIN_GAP;
        const row: TimelineRow = continues
          ? {
              ...last,
              end: Math.max(end, last.end),
              seconds: last.seconds + event.seconds,
              panels: panel && !last.panels.includes(panel) ? [...last.panels, panel] : last.panels,
            }
          : {
              start,
              end,
              place: project,
              page: event.page,
              threadId,
              panels: panel ? [panel] : [],
              seconds: event.seconds,
              messages: 0,
            };
        if (continues) timeline[timeline.length - 1] = row;
        else timeline.push(row);
        break;
      }
      case "message":
        messages += 1;
        break;
      case "thread":
        if (event.action === "finished") finished += 1;
        break;
      case "site":
        sites.set(event.host, (sites.get(event.host) ?? 0) + 1);
        break;
      case "command": {
        const key = `${event.name} ${event.keys ?? ""}`;
        const count = (shortcuts.get(key)?.count ?? 0) + 1;
        shortcuts.set(key, { name: event.name, keys: event.keys, count });
        break;
      }
    }
  }

  // A message is sent within the stretch it belongs to, which is logged when it ends.
  const sentAt = events.flatMap((event) =>
    event.type === "message" ? [{ at: Date.parse(event.at), threadId: event.threadId }] : [],
  );
  const rows = timeline
    .map((row) => ({
      ...row,
      messages: sentAt.filter(
        ({ at, threadId }) => threadId === row.threadId && at >= row.start && at <= row.end,
      ).length,
    }))
    .filter((row) => row.seconds >= 60 || row.messages > 0);

  return {
    seconds,
    messages,
    finished,
    projects: byMost(projects.values(), (row) => row.seconds),
    threads: byMost(threads.values(), (row) => row.seconds),
    panels: byMost(panels.values(), (row) => row.seconds),
    sites: byMost(
      [...sites].map(([name, count]) => ({ name, count })),
      (row) => row.count,
    ),
    shortcuts: byMost(shortcuts.values(), (row) => row.count),
    timeline: rows.toReversed(),
  };
}
