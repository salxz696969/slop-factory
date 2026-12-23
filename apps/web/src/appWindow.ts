import type { AnyRouter } from "@tanstack/react-router";
import { create } from "zustand";

import {
  claimAppWindow,
  emptyAppWindow,
  type SavedAppWindow,
  SavedAppWindows,
} from "./appWindow.logic";
import { isElectron } from "./env";
import { readLocalStorageValue, writeLocalStorageValue } from "./hooks/useLocalStorage";
import { randomUUID } from "./lib/utils";
import { resolveThreadRouteTarget } from "./threadRoutes";
import { useUiStateStore } from "./uiStateStore";

const WINDOWS_KEY = "t3code:app-windows:v1";
const WINDOW_ID_KEY = "t3code:app-window-id";
const CLAIM_LOCK = "t3code:app-windows";
const WINDOW_LOCK_PREFIX = "t3code:app-window:";
const CLAIM_TIMEOUT_MS = 3_000;
const RELOAD_WAIT_MS = 700;
const NEW_WINDOW_WAIT_MS = 60_000;
const NO_WINDOWS: SavedAppWindows = {};

/** What only this window knows. Every window shares the server, and each shows its own projects. */
export const useAppWindowStore = create<{
  /** A new window asks which project it is for. */
  readonly choosingProject: boolean;
  /** Threads in this window's projects that wait for the user. */
  readonly waitingThreads: number;
}>(() => ({ choosingProject: false, waitingThreads: 0 }));

let windowId: string | null = null;
let restoredPath: string | null = null;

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
  writeWindows(() => claimed.windows);

  const entry = claimed.windows[claimed.id] ?? emptyAppWindow();
  const projectKeys = firstEver
    ? useUiStateStore.getState().sidebarProjectScopeKeys
    : entry.projectKeys;
  useUiStateStore.getState().setSidebarProjectScopeKeys(projectKeys);
  saveWindow({ projectKeys });
  useAppWindowStore.setState({ choosingProject: claimed.isNew && projectKeys.length === 0 });
  if (["/", "/pair"].includes(window.location.pathname)) restoredPath = entry.path;
}

/** Finds out which window this page is, before the first route loads. */
export async function startAppWindow(router: AnyRouter): Promise<void> {
  // The browser offers locks only on this computer or over HTTPS. Elsewhere there is one window.
  if (isElectron || !navigator.locks) return;
  try {
    await navigator.locks.request(
      CLAIM_LOCK,
      { signal: AbortSignal.timeout(CLAIM_TIMEOUT_MS) },
      claim,
    );
  } catch (error) {
    console.error("Could not tell the app windows apart.", error);
    return;
  }
  useUiStateStore.subscribe((state, previous) => {
    if (state.sidebarProjectScopeKeys === previous.sidebarProjectScopeKeys) return;
    saveWindow({ projectKeys: state.sidebarProjectScopeKeys });
    useAppWindowStore.setState({ choosingProject: false });
  });
  router.subscribe("onResolved", () => {
    if (resolveThreadRouteTarget(router.state.matches.at(-1)?.params ?? {}) === null) return;
    saveWindow({ path: router.state.location.pathname });
  });
  window.addEventListener("pagehide", () => saveWindow({ closedAt: Date.now() }));
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) saveWindow({ closedAt: null });
  });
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
