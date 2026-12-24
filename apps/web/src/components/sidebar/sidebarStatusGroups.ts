import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import { isThreadWorking } from "@t3tools/client-runtime/state/thread-inbox";
import { resolveThreadListRowStatus } from "@t3tools/client-runtime/state/thread-status";

const SIDEBAR_STATUS_GROUP_IDS = ["done", "input", "working", "archive"] as const;
export type SidebarStatusGroupId = (typeof SIDEBAR_STATUS_GROUP_IDS)[number];

/** Recently done starts this short, so Needs my input and Working stay in view below it. */
const RECENTLY_DONE_COUNT = 4;

export interface SidebarStatusGroup {
  readonly id: SidebarStatusGroupId;
  readonly collapsed: boolean;
  /** Every thread in the group, with the older ones that have not loaded yet. */
  readonly count: number;
  readonly threads: readonly EnvironmentThreadShell[];
  /** A collapsed or shortened group still lists the open thread, so the user can see where they are. */
  readonly visibleThreads: readonly EnvironmentThreadShell[];
  /** How many threads its Show more row reveals or hides again. Zero leaves the row out. */
  readonly moreCount: number;
}

export function resolveSidebarStatusGroupId(
  thread: EnvironmentThreadShell,
  lastVisitedAt: string | null | undefined = thread.lastVisitedAt,
): SidebarStatusGroupId {
  const status = resolveThreadListRowStatus({ ...thread, lastVisitedAt });
  switch (status) {
    case "approval":
    case "input":
    case "action":
    case "request":
    case "failed":
    case "limited":
      return "input";
    case "preparing":
    case "working":
      return "working";
  }
  if (isThreadWorking(thread)) return "working";
  return thread.interactionMode === "plan" && thread.hasActionableProposedPlan ? "input" : "done";
}

const finishedAt = (thread: EnvironmentThreadShell) =>
  Date.parse(thread.latestRun?.completedAt ?? thread.createdAt);

/**
 * Splits threads by status, with pinned threads first in each group. Recently done lists the last
 * finished first; the other groups keep the given order. Archive holds the threads that are
 * settled, by the user or by the server after a week without activity.
 */
export function groupSidebarThreadsByStatus(input: {
  readonly threads: readonly EnvironmentThreadShell[];
  readonly settledThreads: readonly EnvironmentThreadShell[];
  readonly settledCount: number;
  readonly collapsedIds: readonly string[];
  readonly showAllDone: boolean;
  readonly openThreadKey: string | null;
  readonly keyOf: (thread: EnvironmentThreadShell) => string;
  readonly lastVisitedAtOf: (thread: EnvironmentThreadShell) => string | null | undefined;
}): readonly SidebarStatusGroup[] {
  const threadsById: Record<SidebarStatusGroupId, EnvironmentThreadShell[]> = {
    input: [],
    working: [],
    done: [],
    archive: [...input.settledThreads],
  };
  for (const thread of input.threads) {
    threadsById[resolveSidebarStatusGroupId(thread, input.lastVisitedAtOf(thread))].push(thread);
  }
  threadsById.done.sort((a, b) => finishedAt(b) - finishedAt(a));
  return SIDEBAR_STATUS_GROUP_IDS.map((id) => {
    const all = threadsById[id];
    const threads = [
      ...all.filter((thread) => thread.pinnedAt != null),
      ...all.filter((thread) => thread.pinnedAt == null),
    ];
    const collapsed = input.collapsedIds.includes(id);
    const isOpen = (thread: EnvironmentThreadShell) => input.keyOf(thread) === input.openThreadKey;
    const shortThreads =
      id === "done"
        ? threads.filter((thread, index) => index < RECENTLY_DONE_COUNT || isOpen(thread))
        : threads;
    return {
      id,
      collapsed,
      count: id === "archive" ? input.settledCount : all.length,
      threads,
      visibleThreads: collapsed
        ? threads.filter(isOpen)
        : input.showAllDone
          ? threads
          : shortThreads,
      moreCount: collapsed ? 0 : threads.length - shortThreads.length,
    };
  });
}

export type SidebarGroupShortcut =
  | { readonly kind: "select"; readonly id: SidebarStatusGroupId }
  | { readonly kind: "cycle"; readonly direction: "previous" | "next" };

/** Alt+Shift+1 to Alt+Shift+4 select a group; Ctrl+Tab and Ctrl+Shift+Tab move through the selected one. */
export function resolveSidebarGroupShortcut(
  event: Pick<KeyboardEvent, "code" | "key" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
): SidebarGroupShortcut | null {
  if (event.metaKey) return null;
  if (event.key === "Tab" && event.ctrlKey && !event.altKey) {
    return { kind: "cycle", direction: event.shiftKey ? "previous" : "next" };
  }
  if (!event.altKey || event.ctrlKey || !event.shiftKey) return null;
  // Matched by position, since Alt changes the typed character on some layouts.
  const id = SIDEBAR_STATUS_GROUP_IDS[["Digit1", "Digit2", "Digit3", "Digit4"].indexOf(event.code)];
  return id === undefined ? null : { kind: "select", id };
}
