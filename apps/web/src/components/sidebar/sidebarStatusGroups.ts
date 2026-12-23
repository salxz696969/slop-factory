import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import { isThreadWorking } from "@t3tools/client-runtime/state/thread-inbox";
import { resolveThreadListRowStatus } from "@t3tools/client-runtime/state/thread-status";

export const SIDEBAR_STATUS_GROUP_IDS = ["input", "working", "done"] as const;
export type SidebarStatusGroupId = (typeof SIDEBAR_STATUS_GROUP_IDS)[number];

export interface SidebarStatusGroup {
  readonly id: SidebarStatusGroupId;
  readonly collapsed: boolean;
  /** Every thread in the group, with the older ones that have not loaded yet. */
  readonly count: number;
  readonly threads: readonly EnvironmentThreadShell[];
  /** A collapsed group still lists the open thread, so the user can see where they are. */
  readonly visibleThreads: readonly EnvironmentThreadShell[];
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

/**
 * Splits threads by status, keeping their order, with pinned threads first in each group.
 * Threads the server has settled come last in Done.
 */
export function groupSidebarThreadsByStatus(input: {
  readonly threads: readonly EnvironmentThreadShell[];
  readonly settledThreads: readonly EnvironmentThreadShell[];
  readonly settledCount: number;
  readonly collapsedIds: readonly string[];
  readonly openThreadKey: string | null;
  readonly keyOf: (thread: EnvironmentThreadShell) => string;
  readonly lastVisitedAtOf: (thread: EnvironmentThreadShell) => string | null | undefined;
}): readonly SidebarStatusGroup[] {
  const threadsById: Record<SidebarStatusGroupId, EnvironmentThreadShell[]> = {
    input: [],
    working: [],
    done: [],
  };
  for (const thread of input.threads) {
    threadsById[resolveSidebarStatusGroupId(thread, input.lastVisitedAtOf(thread))].push(thread);
  }
  return SIDEBAR_STATUS_GROUP_IDS.map((id) => {
    const all = threadsById[id];
    const threads = [
      ...all.filter((thread) => thread.pinnedAt != null),
      ...all.filter((thread) => thread.pinnedAt == null),
      ...(id === "done" ? input.settledThreads : []),
    ];
    const collapsed = input.collapsedIds.includes(id);
    return {
      id,
      collapsed,
      count: all.length + (id === "done" ? input.settledCount : 0),
      threads,
      visibleThreads: collapsed
        ? threads.filter((thread) => input.keyOf(thread) === input.openThreadKey)
        : threads,
    };
  });
}

/** The next or previous thread of a group. It loops, and starts at an end from outside the group. */
export function adjacentStatusGroupThread(input: {
  readonly threads: readonly EnvironmentThreadShell[];
  readonly openThreadKey: string | null;
  readonly direction: "previous" | "next";
  readonly keyOf: (thread: EnvironmentThreadShell) => string;
}): EnvironmentThreadShell | null {
  const { threads, direction } = input;
  const open = threads.findIndex((thread) => input.keyOf(thread) === input.openThreadKey);
  if (open === -1) return threads.at(direction === "next" ? 0 : -1) ?? null;
  const step = direction === "next" ? 1 : -1;
  return threads[(open + step + threads.length) % threads.length] ?? null;
}

export type SidebarGroupShortcut =
  | { readonly kind: "select"; readonly id: SidebarStatusGroupId }
  | { readonly kind: "cycle"; readonly direction: "previous" | "next" };

/** Alt+1/2/3 select a group; Ctrl+Tab and Ctrl+Shift+Tab move through the selected one. */
export function resolveSidebarGroupShortcut(
  event: Pick<KeyboardEvent, "code" | "key" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
): SidebarGroupShortcut | null {
  if (event.metaKey) return null;
  if (event.key === "Tab" && event.ctrlKey && !event.altKey) {
    return { kind: "cycle", direction: event.shiftKey ? "previous" : "next" };
  }
  if (!event.altKey || event.ctrlKey || event.shiftKey) return null;
  // Matched by position, since Alt changes the typed character on some layouts.
  const id = SIDEBAR_STATUS_GROUP_IDS[["Digit1", "Digit2", "Digit3"].indexOf(event.code)];
  return id === undefined ? null : { kind: "select", id };
}
