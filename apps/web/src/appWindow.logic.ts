import { SCRATCH_PROJECT_SCOPE_KEY } from "@t3tools/client-runtime/state/project-grouping";
import * as Schema from "effect/Schema";

/** The first tab of every window: threads that work across the whole computer. It never closes. */
export const LAPTOP_TAB_KEY = SCRATCH_PROJECT_SCOPE_KEY;

export function withLaptopTab(tabs: readonly string[]): readonly string[] {
  return [...new Set([LAPTOP_TAB_KEY, ...tabs])];
}

const SavedAppWindow = Schema.Struct({
  /** The project tabs, in order. */
  projectKeys: Schema.Array(Schema.String),
  /** The tab on screen. Null, which older versions saved for every project, opens the laptop tab. */
  activeKey: Schema.NullOr(Schema.String),
  /** The thread or draft page each tab last showed. */
  paths: Schema.Record(Schema.String, Schema.String),
  /** When the window closed. A window that died with the app or the computer never records it. */
  closedAt: Schema.NullOr(Schema.Finite),
  /** Set while the entry waits for a window that is about to open. */
  openBy: Schema.NullOr(Schema.Finite),
});
export type SavedAppWindow = typeof SavedAppWindow.Type;
export const SavedAppWindows = Schema.Record(Schema.String, SavedAppWindow);
export type SavedAppWindows = typeof SavedAppWindows.Type;

/** Windows closed this close together were closed as one goodbye, so they come back together. */
const CLOSED_TOGETHER_MS = 120_000;
const RESTORE_WAIT_MS = 180_000;
const MAX_RESTORED_WINDOWS = 8;

export function emptyAppWindow(projectKeys: readonly string[] = []): SavedAppWindow {
  return {
    projectKeys,
    activeKey: projectKeys[0] ?? null,
    paths: {},
    closedAt: null,
    openBy: null,
  };
}

/** The tab to show after closing one: the active one, or the closed one's neighbour. */
export function closeProjectTab(input: {
  readonly tabs: readonly string[];
  readonly activeKey: string | null;
  readonly key: string;
}): { readonly tabs: readonly string[]; readonly activeKey: string | null } {
  const index = input.tabs.indexOf(input.key);
  const tabs = input.tabs.filter((key) => key !== input.key);
  return {
    tabs,
    activeKey:
      input.activeKey === input.key
        ? (tabs[Math.min(index, tabs.length - 1)] ?? null)
        : input.activeKey,
  };
}

/** Ctrl+Right and Ctrl+Left move through the tabs, looping at the ends. */
export function resolveProjectTabShortcut(
  event: Pick<KeyboardEvent, "key" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
): 1 | -1 | null {
  if (!event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return null;
  return event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : null;
}

/** What comes back when the app opens with no window left: the ones open when it last stopped. */
function restorableWindows(saved: SavedAppWindows, now: number) {
  const entries = Object.entries(saved);
  const waiting = entries.filter(([, entry]) => entry.openBy !== null && entry.openBy > now);
  const settled = entries.filter(([, entry]) => entry.openBy === null);
  const died = settled.filter(([, entry]) => entry.closedAt === null);
  const lastClosedAt = Math.max(...settled.map(([, entry]) => entry.closedAt ?? 0));
  const closedTogether = settled.filter(
    ([, entry]) => entry.closedAt !== null && entry.closedAt >= lastClosedAt - CLOSED_TOGETHER_MS,
  );
  return [...waiting, ...(died.length > 0 ? died : closedTogether)].slice(0, MAX_RESTORED_WINDOWS);
}

/**
 * Gives a page that is loading its window: its own after a reload, one waiting to be opened, or a
 * new one. `liveIds` are the windows open now, without this page.
 */
export function claimAppWindow(input: {
  readonly saved: SavedAppWindows;
  readonly ownId: string | null;
  readonly newId: string;
  readonly liveIds: ReadonlySet<string>;
  readonly now: number;
}): { readonly id: string; readonly windows: SavedAppWindows; readonly isNew: boolean } {
  const { saved, ownId, newId, liveIds, now } = input;
  const own = ownId === null ? undefined : saved[ownId];
  if (ownId !== null && own) {
    // Duplicating a tab copies its id, so the copy needs one of its own.
    const id = liveIds.has(ownId) ? newId : ownId;
    return {
      id,
      windows: { ...saved, [id]: { ...own, closedAt: null, openBy: null } },
      isNew: false,
    };
  }

  const firstWindow = liveIds.size === 0;
  const kept = firstWindow
    ? restorableWindows(saved, now).map(
        ([id, entry]) => [id, { ...entry, closedAt: null, openBy: now + RESTORE_WAIT_MS }] as const,
      )
    : Object.entries(saved).flatMap(([id, entry]) => {
        if (liveIds.has(id)) return [[id, entry] as const];
        if (entry.openBy !== null) return entry.openBy > now ? [[id, entry] as const] : [];
        const closedAt = entry.closedAt ?? now;
        return closedAt >= now - CLOSED_TOGETHER_MS ? [[id, { ...entry, closedAt }] as const] : [];
      });
  const waiting = kept.find(([id, entry]) => !liveIds.has(id) && entry.openBy !== null);
  const [id, entry] = waiting ?? [newId, emptyAppWindow()];
  return {
    id,
    windows: { ...Object.fromEntries(kept), [id]: { ...entry, closedAt: null, openBy: null } },
    isNew: waiting === undefined,
  };
}
