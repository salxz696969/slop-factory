import type { ActivityEvent } from "@t3tools/shared/activityLog";
import { formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { type M, msg, T, useGT, useLocale, useMessages } from "gt-react";
import { type ReactNode, useEffect, useState } from "react";

import { flushActivity } from "../../activity/activityLog";
import { readActivity, requestActivity } from "../../activity/activityRequest";
import { requestConfirmDialog } from "../../confirmDialog";
import { useQuietThreadShells } from "../../state/entities";
import { textDirection } from "../../textDirection";
import { Button } from "../ui/button";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { toastManager } from "../ui/toast";
import { commandLabel } from "../settings/KeybindingsSettings.logic";
import { periodStart, summarizeActivity, type TimeTotal } from "./activitySummary";

const SHOWN_ROWS = 6;
const TIMELINE_ROWS = 12;

const PLACE_LABELS: Record<string, string> = {
  settings: msg("Settings"),
  usage: msg("Usage"),
  activity: msg("Activity and ideas"),
  welcome: msg("Welcome"),
  chat: msg("Chat"),
  browser: msg("Browser"),
  files: msg("Files"),
  diff: msg("Changes"),
  terminal: msg("Terminal"),
  "side-chat": msg("Side chat"),
};

const COMMAND_LABELS: Record<string, string> = {
  "layout.chat": msg("Show or hide the chat"),
  "layout.floatChat": msg("Float or dock the chat"),
  "layout.hideChat": msg("Hide or bring back the chat"),
  "layout.browser": msg("Browser"),
  "layout.files": msg("Files"),
  "layout.diff": msg("Changes"),
  "layout.fullScreen": msg("Full screen"),
  "layout.chatWider": msg("Make the chat wider"),
  "layout.chatNarrower": msg("Make the chat narrower"),
  "layout.terminalTaller": msg("Make the terminal taller"),
  "layout.terminalShorter": msg("Make the terminal shorter"),
  "idea.write": msg("Write down an idea"),
  idea: msg("Write down an idea"),
  "side-chat": msg("Start a side chat"),
  "shell-command": msg("Run a command with !"),
};

function plainName(name: string): string {
  const words = name.replace(/[-.:]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

const placeLabel = (name: string, m: M) =>
  PLACE_LABELS[name] ? m(PLACE_LABELS[name]) : plainName(name);

/** Time per project, thread and panel, and what was used most, from the log on this computer. */
export function ActivityOverview() {
  const gt = useGT();
  const m = useMessages();
  const locale = useLocale();
  const [period, setPeriod] = useState<"today" | "week">("today");
  const [log, setLog] = useState<{
    readonly readAt: Date;
    readonly events: ReadonlyArray<ActivityEvent>;
  } | null>(null);
  const [failed, setFailed] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const shells = useQuietThreadShells();

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- reads the log from the server when the page opens
  useEffect(() => {
    let closed = false;
    const readAt = new Date();
    void flushActivity()
      .then(() => readActivity(periodStart("week", readAt)))
      .then(
        (events) => closed || setLog({ readAt, events }),
        () => closed || setFailed(true),
      );
    return () => {
      closed = true;
    };
  }, []);

  const deleteLog = async () => {
    const confirmed = await requestConfirmDialog(
      gt`Delete the whole activity log?\nThis removes every month, not only what is shown here. Your ideas stay.`,
      { variant: "destructive" },
    );
    if (!confirmed) return;
    const deleted = await requestActivity({ op: "clear" }).then(
      () => true,
      () => false,
    );
    if (deleted) setLog({ readAt: new Date(), events: [] });
    else toastManager.add({ type: "error", title: gt`The activity log could not be deleted` });
  };

  if (failed) {
    return (
      <p role="alert" className="py-12 text-center text-sm text-muted-foreground">
        <T>Your activity could not be read. Close this page and open it again.</T>
      </p>
    );
  }
  if (log === null) return null;

  const since = periodStart(period, log.readAt).toISOString();
  const summary = summarizeActivity(log.events.filter((event) => event.at >= since));
  const duration = (seconds: number) =>
    seconds > 0 && seconds < 60 ? gt`under 1m` : formatDuration(seconds * 1000, m);
  const titles = new Map(shells.map((shell) => [shell.id as string, shell.title]));
  const threadTitle = (threadId: string) => titles.get(threadId) ?? gt`An older thread`;
  const clock = new Intl.DateTimeFormat(locale, {
    ...(period === "week" ? { weekday: "short" } : {}),
    hour: "2-digit",
    minute: "2-digit",
  });
  const timeline = showAll ? summary.timeline : summary.timeline.slice(0, TIMELINE_ROWS);

  return (
    <div className="flex flex-col gap-8">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className="flex flex-col gap-1">
          <p className="text-4xl font-semibold tabular-nums">{duration(summary.seconds)}</p>
          <p className="text-xs text-muted-foreground tabular-nums">
            {gt`Messages sent: ${{ messages: summary.messages }} · Threads finished: ${{ finished: summary.finished }}`}
          </p>
        </div>
        <ToggleGroup
          aria-label={gt`Period`}
          variant="segmented"
          value={[period]}
          onValueChange={([next]) => {
            if (next === "today" || next === "week") setPeriod(next);
          }}
        >
          <Toggle value="today">
            <T>Today</T>
          </Toggle>
          <Toggle value="week">
            <T>This week</T>
          </Toggle>
        </ToggleGroup>
      </div>

      {summary.seconds === 0 && summary.shortcuts.length === 0 ? (
        <p className="py-12 text-center text-sm text-muted-foreground">
          <T>Nothing here yet. The app writes down what you do as you use it.</T>
        </p>
      ) : (
        <>
          <div className="grid gap-8 sm:grid-cols-2">
            <TimeBars title={gt`Projects`} rows={summary.projects} duration={duration} />
            <TimeBars
              title={gt`Threads`}
              rows={summary.threads.map((row) => ({ ...row, name: threadTitle(row.key) }))}
              duration={duration}
            />
            <TimeBars
              title={gt`Panels`}
              rows={summary.panels.map((row) => ({ ...row, name: placeLabel(row.name, m) }))}
              duration={duration}
            />
            <Section title={gt`Shortcuts and commands`}>
              {summary.shortcuts.slice(0, SHOWN_ROWS).map((row) => (
                <li
                  key={`${row.name} ${row.keys ?? ""}`}
                  className="flex items-baseline gap-3 text-sm"
                >
                  <span className="min-w-0 flex-1 truncate">
                    {COMMAND_LABELS[row.name]
                      ? m(COMMAND_LABELS[row.name]!)
                      : row.name.includes(".")
                        ? commandLabel(row.name as Parameters<typeof commandLabel>[0], m)
                        : plainName(row.name)}
                  </span>
                  <span className="text-xs text-muted-foreground">{row.keys}</span>
                  <span className="w-8 text-end tabular-nums">{row.count}</span>
                </li>
              ))}
            </Section>
          </div>
          {summary.sites.length > 0 ? (
            <Section title={gt`Sites`}>
              <li className="text-sm wrap-anywhere text-muted-foreground" dir="ltr">
                {summary.sites
                  .slice(0, 12)
                  .map((site) => site.name)
                  .join(" · ")}
              </li>
            </Section>
          ) : null}
          <Section title={gt`Timeline`}>
            {timeline.map((row) => (
              <li
                key={`${row.start} ${row.threadId ?? row.page ?? ""}`}
                className="flex gap-4 text-sm"
              >
                <span className="w-32 shrink-0 text-xs leading-5 text-muted-foreground tabular-nums">
                  {clock.formatRange(row.start, row.end)}
                </span>
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="truncate" dir="auto">
                    {row.page
                      ? placeLabel(row.page, m)
                      : row.threadId
                        ? threadTitle(row.threadId)
                        : gt`New thread`}
                  </span>
                  <span className="truncate text-xs text-muted-foreground">
                    {[
                      row.place,
                      ...row.panels.map((panel) => placeLabel(panel, m)),
                      row.messages > 0 ? gt`Messages: ${{ messages: row.messages }}` : null,
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </span>
                </span>
                <span className="shrink-0 text-xs leading-5 tabular-nums">
                  {duration(row.seconds)}
                </span>
              </li>
            ))}
            {summary.timeline.length > timeline.length ? (
              <li>
                <Button size="xs" variant="ghost-muted" onClick={() => setShowAll(true)}>
                  <T>Show all</T>
                </Button>
              </li>
            ) : null}
          </Section>
        </>
      )}

      <div className="flex flex-wrap items-center justify-between gap-3 border-t pt-4">
        <p className="max-w-md text-xs text-pretty text-muted-foreground">
          <T>
            This stays on your laptop. It never holds what you typed, what a page showed or a full
            web address.
          </T>
        </p>
        <Button size="xs" variant="destructive-outline" onClick={() => void deleteLog()}>
          <T>Delete the log</T>
        </Button>
      </div>
    </div>
  );
}

function Section({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  return (
    <section className="flex min-w-0 flex-col gap-3">
      <h2 className="text-xs font-medium text-muted-foreground">{title}</h2>
      <ul className="flex flex-col gap-2">{children}</ul>
    </section>
  );
}

function TimeBars({
  title,
  rows,
  duration,
}: {
  readonly title: string;
  readonly rows: ReadonlyArray<TimeTotal>;
  readonly duration: (seconds: number) => string;
}) {
  const longest = rows[0]?.seconds ?? 0;
  if (longest === 0) return null;
  return (
    <Section title={title}>
      {rows.slice(0, SHOWN_ROWS).map((row) => (
        <li key={row.key} className="flex flex-col gap-1 text-sm">
          <span className="flex items-baseline gap-3">
            <span className="min-w-0 flex-1 truncate" dir={textDirection(row.name)}>
              {row.name}
            </span>
            <span className="text-xs tabular-nums">{duration(row.seconds)}</span>
          </span>
          <span className="h-1 rounded-full bg-muted">
            <span
              className="block h-full rounded-full bg-primary"
              style={{ width: `${Math.max(2, (row.seconds / longest) * 100)}%` }}
            />
          </span>
        </li>
      ))}
    </Section>
  );
}
