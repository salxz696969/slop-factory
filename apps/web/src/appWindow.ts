import { create } from "zustand";

import {
  claimAppWindow,
  emptyAppWindow,
  LAPTOP_TAB_KEY,
  type SavedAppWindow,
  SavedAppWindows,
  withLaptopTab,
} from "./appWindow.logic";
import { isElectron } from "./env";
import { readLocalStorageValue, writeLocalStorageValue } from "./hooks/useLocalStorage";
import { randomUUID } from "./lib/utils";
import { useUiStateStore } from "./uiStateStore";

const WINDOWS_KEY = "t3code:app-windows:v2";
const WINDOW_ID_KEY = "t3code:app-window-id";
const CLAIM_LOCK = "t3code:app-windows";
const WINDOW_LOCK_PREFIX = "t3code:app-window:";
const CLAIM_TIMEOUT_MS = 3_000;
const RELOAD_WAIT_MS = 700;
const NEW_WINDOW_WAIT_MS = 60_000;
const NO_WINDOWS: SavedAppWindows = {};

/** What only this window knows. Every window shares the server, and each shows its own projects. */
export const useAppWindowStore = create<{
  /** A new window or tab asks which project it is for. */
  readonly choosingProject: boolean;
  /** The open tabs, the laptop's first. The one on screen is the sidebar's project scope. */
  readonly projectTabs: readonly string[];
  /** Threads in this window's projects that wait for the user. */
  readonly waitingThreads: number;
}>(() => ({ choosingProject: false, projectTabs: [LAPTOP_TAB_KEY], waitingThreads: 0 }));

let windowId: string | null = null;
let restoredPath: string | null = null;
const pathByProjectKey = new Map<string, string>();

const readWindows = () => readLocalStorageValue(WINDOWS_KEY, NO_WINDOWS, SavedAppWindows);
const writeWindows = (update: (windows: SavedAppWindows) => SavedAppWindows) =>
  writeLocalStorageValue(WINDOWS_KEY, update, NO_WINDOWS, SavedAppWindows);

function saveWindow(patch: Partial<SavedAppWindow>): void {
  const id = windowId;
  if (id === null) return;
  writeWindows((windows) => ({
    ...windows,
    [id]: { ...(windows[id] ?? emptyAppWindow()), ...patch },
  }));
}

/** Held until the page is gone, so the other windows can tell which ones are still open. */
function holdWindowLock(id: string): Promise<void> {
  return new Promise((resolve) => {
    void navigator.locks.request(WINDOW_LOCK_PREFIX + id, () => {
      resolve();
      return new Promise<never>(() => {});
    });
  });
}

/** A reloaded page can arrive before the browser has released the lock of the page it replaces. */
async function waitForReplacedPage(id: string): Promise<void> {
  await navigator.locks
    .request(WINDOW_LOCK_PREFIX + id, { signal: AbortSignal.timeout(RELOAD_WAIT_MS) }, () => {})
    .catch(() => undefined);
}

async function claim(): Promise<void> {
  const ownId = window.sessionStorage.getItem(WINDOW_ID_KEY);
  if (ownId !== null) await waitForReplacedPage(ownId);
  const { held = [] } = await navigator.locks.query();
  const liveIds = new Set(
    held.flatMap(({ name }) =>
      name?.startsWith(WINDOW_LOCK_PREFIX) ? [name.slice(WINDOW_LOCK_PREFIX.length)] : [],
    ),
  );
  const saved = readWindows();
  const claimed = claimAppWindow({
    saved,
    ownId,
    newId: randomUUID(),
    liveIds,
    now: Date.now(),
  });
  const firstEver = claimed.isNew && Object.keys(saved).length === 0;
  await holdWindowLock(claimed.id);
  windowId = claimed.id;
  window.sessionStorage.setItem(WINDOW_ID_KEY, claimed.id);
  void window.slopFactoryWindows?.place(claimed.id).catch(() => undefined);
  writeWindows(() => claimed.windows);
  if (isElectron && ownId === null && liveIds.size === 0) {
    // Nothing but the app itself can open the other windows that were open last time.
    for (const { openBy } of Object.values(claimed.windows)) {
      if (openBy !== null) openWindow();
    }
  }

  const entry = claimed.windows[claimed.id] ?? emptyAppWindow();
  const firstEverKeys = useUiStateStore.getState().sidebarProjectScopeKeys;
  const opened = firstEver ? firstEverKeys : entry.projectKeys;
  const tabs = withLaptopTab(opened);
  const activeKey = (firstEver ? opened[0] : entry.activeKey) ?? LAPTOP_TAB_KEY;
  for (const [key, path] of Object.entries(entry.paths)) pathByProjectKey.set(key, path);
  useAppWindowStore.setState({
    projectTabs: tabs,
    choosingProject: claimed.isNew && opened.length === 0,
  });
  useUiStateStore.getState().setSidebarProjectScopeKeys([activeKey]);
  saveWindow({ projectKeys: tabs, activeKey });
  // Electron keeps the page after the #.
  const { hash, pathname } = window.location;
  if (isElectron ? hash === "" || hash === "#/" : ["/", "/pair"].includes(pathname)) {
    restoredPath = entry.paths[activeKey] ?? null;
  }
}

/** Tabs never mix projects, so a choice of none or several becomes one tab. Returns whether it did. */
function showOneTab(keys: readonly string[]): boolean {
  if (keys.length === 1) return false;
  useUiStateStore.getState().setSidebarProjectScopeKeys([keys.at(-1) ?? LAPTOP_TAB_KEY]);
  return true;
}

/** Finds out which window this page is, before the first route loads. */
export async function startAppWindow(): Promise<void> {
  // The browser offers locks only on this computer or over HTTPS. Elsewhere there is one window.
  if (navigator.locks) {
    await navigator.locks
      .request(CLAIM_LOCK, { signal: AbortSignal.timeout(CLAIM_TIMEOUT_MS) }, claim)
      .catch((error: unknown) => console.error("Could not tell the app windows apart.", error));
  }
  const { sidebarProjectScopeKeys } = useUiStateStore.getState();
  useAppWindowStore.setState((state) => ({
    projectTabs: withLaptopTab([...state.projectTabs, ...sidebarProjectScopeKeys]),
  }));
  showOneTab(sidebarProjectScopeKeys);
  // Whatever picks a project, such as a link or the palette, opens it as a tab.
  useUiStateStore.subscribe((state, previous) => {
    const keys = state.sidebarProjectScopeKeys;
    if (keys === previous.sidebarProjectScopeKeys || showOneTab(keys)) return;
    const projectTabs = withLaptopTab([...useAppWindowStore.getState().projectTabs, ...keys]);
    useAppWindowStore.setState({ projectTabs, choosingProject: false });
    saveWindow({
      projectKeys: projectTabs,
      activeKey: keys[0] ?? LAPTOP_TAB_KEY,
    });
  });
  window.addEventListener("pagehide", () => saveWindow({ closedAt: Date.now() }));
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) saveWindow({ closedAt: null });
  });
}

/** Notes the page a tab shows, so the tab opens there next time. */
export function rememberProjectPath(projectKey: string | null, path: string): void {
  // Opening a thread instead of picking a project ends the choice.
  if (useAppWindowStore.getState().choosingProject) {
    useAppWindowStore.setState({ choosingProject: false });
  }
  const key = projectKey ?? LAPTOP_TAB_KEY;
  if (pathByProjectKey.get(key) === path) return;
  pathByProjectKey.set(key, path);
  saveWindow({ paths: Object.fromEntries(pathByProjectKey) });
}

/** Shows a project's tab and returns the page to open for it. */
export function showProjectTab(projectKey: string): string {
  useUiStateStore.getState().setSidebarProjectScopeKeys([projectKey]);
  // Leaving a new tab for the one it covered changes no scope, so this ends the choice.
  useAppWindowStore.setState({ choosingProject: false });
  return pathByProjectKey.get(projectKey) ?? "/";
}

/** Closes the new tab and returns the page of the tab it covered. */
export function closeNewTab(): string {
  const [coveredKey] = useUiStateStore.getState().sidebarProjectScopeKeys;
  return showProjectTab(coveredKey ?? LAPTOP_TAB_KEY);
}

export function setProjectTabs(tabs: readonly string[]): void {
  const projectTabs = withLaptopTab(tabs);
  useAppWindowStore.setState({ projectTabs });
  saveWindow({ projectKeys: projectTabs });
}

/** The page this window had open last time, once. */
export function takeRestoredPath(): string | null {
  const path = restoredPath;
  restoredPath = null;
  return path;
}

/** Opens another window of the app. Without projects, it asks which one it is for. */
export function openAppWindow(projectKeys: readonly string[] = []): void {
  if (projectKeys.length > 0) {
    writeWindows((windows) => ({
      ...windows,
      [randomUUID()]: {
        ...emptyAppWindow(projectKeys),
        openBy: Date.now() + NEW_WINDOW_WAIT_MS,
      },
    }));
  }
  openWindow();
}

function openWindow(): void {
  if (window.slopFactoryWindows) {
    void window.slopFactoryWindows.open().catch(() => undefined);
    return;
  }
  const { outerWidth, outerHeight, screenX, screenY } = window;
  // Without `noopener` the new page would copy this window's session, and so its identity.
  window.open(
    "/",
    "_blank",
    `popup,noopener,width=${outerWidth},height=${outerHeight},left=${screenX + 32},top=${screenY + 32}`,
  );
}

/** Ctrl+Shift+N opens a window. Matched by position, so it works on every keyboard layout. */
export function isNewWindowShortcut(
  event: Pick<KeyboardEvent, "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
): boolean {
  return (
    event.code === "KeyN" && event.shiftKey && event.ctrlKey && !event.altKey && !event.metaKey
  );
}

/** Ctrl+T opens a tab, matched by position too. */
export function isNewTabShortcut(
  event: Pick<KeyboardEvent, "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
): boolean {
  return (
    event.code === "KeyT" && event.ctrlKey && !event.shiftKey && !event.altKey && !event.metaKey
  );
}
