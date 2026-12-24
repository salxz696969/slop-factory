/** This window's thread visits, most recent first. Lives in memory only. */
let visits: readonly string[] = [];

export function readThreadVisits(): readonly string[] {
  return visits;
}

export function recordThreadVisit(threadKey: string): void {
  visits = [threadKey, ...visits.filter((key) => key !== threadKey)];
}

/** The threads the sidebar's Ctrl+Tab moves through, and what the list calls them. */
export interface ThreadSwitcherSource {
  readonly keys: readonly string[];
  readonly heading: string | null;
}

type ThreadSwitcherOpener = (
  event: KeyboardEvent,
  backwards: boolean,
  source: ThreadSwitcherSource,
) => void;

let threadSwitcherOpener: ThreadSwitcherOpener | null = null;

export function setThreadSwitcherOpener(opener: ThreadSwitcherOpener | null): void {
  threadSwitcherOpener = opener;
}

export const openThreadSwitcher: ThreadSwitcherOpener = (event, backwards, source) =>
  threadSwitcherOpener?.(event, backwards, source);

let switcherOpen = false;
const switcherOpenListeners = new Set<() => void>();

export function isRecentThreadSwitcherOpen(): boolean {
  return switcherOpen;
}

export function setRecentThreadSwitcherOpen(open: boolean): void {
  if (open === switcherOpen) return;
  switcherOpen = open;
  for (const listener of switcherOpenListeners) listener();
}

export function subscribeToRecentThreadSwitcherOpen(listener: () => void): () => void {
  switcherOpenListeners.add(listener);
  return () => switcherOpenListeners.delete(listener);
}
