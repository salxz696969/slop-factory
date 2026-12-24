import {
  scopedThreadKey,
  scopeProjectRef,
  scopeThreadRef,
} from "@t3tools/client-runtime/environment";
import { isScratchProject } from "@t3tools/client-runtime/state/projects";
import { INCOGNITO_BROWSER_PROFILE_ID, type ScopedThreadRef } from "@t3tools/contracts";
import { ACTIVITY_BATCH_MAX, type ActivityEvent } from "@t3tools/shared/activityLog";

import { workspaceLayoutKeyOf } from "../components/chat/workspaceLayoutKeys";
import { useComposerDraftStore } from "../composerDraftStore";
import { resolveShortcutCommand } from "../keybindings";
import { isEditableFocused } from "../lib/editableFocus";
import { isPreviewFocused } from "../lib/previewFocus";
import { isTerminalFocused } from "../lib/terminalFocus";
import { isMacPlatform } from "../lib/utils";
import { isLocalEnvironmentDisabled } from "../localEnvironment";
import { isModelPickerOpen } from "../modelPickerVisibility";
import { previewStateAtom } from "../previewStateStore";
import {
  type RightPanelSurface,
  selectThreadRightPanelState,
  useRightPanelStore,
} from "../rightPanelStore";
import type { AppRouter } from "../router";
import { appAtomRegistry } from "../rpc/atomRegistry";
import { isInsideKeybindingCapture } from "../shortcuts/dispatcher";
import { readProject, readThreadShell } from "../state/entities";
import { primaryServerKeybindingsAtom } from "../state/server";
import { resolveThreadRouteTarget } from "../threadRoutes";
import { createActivityClock } from "./activityClock";
import { requestActivity } from "./activityRequest";
import { isIdeaShortcut } from "./ideaKey";

type EventOf<Type extends ActivityEvent["type"]> = Omit<
  Extract<ActivityEvent, { type: Type }>,
  "at"
>;
type NewEvent = { [Type in ActivityEvent["type"]]: EventOf<Type> }[ActivityEvent["type"]];
type Place = Omit<EventOf<"time">, "type" | "seconds">;

const FLUSH_MS = 20_000;
const QUEUE_MAX = 1_000;

let started = false;
let queue: ActivityEvent[] = [];
let flushTimer: number | undefined;

const isoTime = (time: number) => new Date(time).toISOString();

/**
 * Adds one line to the owner's activity log on this computer. Names and ids only: never what was
 * typed, a full address or a page's contents. It never throws and never waits.
 */
export function logActivity(event: NewEvent, time = Date.now()): void {
  if (!started) return;
  queue.push({ at: isoTime(time), ...event });
  if (queue.length > QUEUE_MAX) queue = queue.slice(-QUEUE_MAX);
  // One timer per batch, started by the first event in it.
  flushTimer ??= window.setTimeout(() => void flushActivity(), FLUSH_MS);
}

export async function flushActivity(): Promise<void> {
  window.clearTimeout(flushTimer);
  flushTimer = undefined;
  while (queue.length > 0) {
    const events = queue.splice(0, ACTIVITY_BATCH_MAX);
    const sent = await requestActivity({ op: "log", events }).then(
      () => true,
      () => false,
    );
    if (sent) continue;
    // Kept for the next event's batch: a server that is restarting must not cause retries.
    queue = [...events, ...queue].slice(-QUEUE_MAX);
    return;
  }
}

const PANEL_NAMES: Partial<Record<RightPanelSurface["kind"], string>> = {
  preview: "browser",
  file: "files",
  thread: "side-chat",
};

let router: AppRouter | null = null;
/** The panel the owner last worked in: the list on the left does not count as leaving it. */
let focusedArea = "composer";

function openThread(): {
  readonly threadRef: ScopedThreadRef | null;
  /** Whose panels are open: a draft has panels before it has a thread. */
  readonly panelRef: ScopedThreadRef | null;
  readonly project: string | undefined;
} {
  const target = router
    ? resolveThreadRouteTarget(router.state.matches.at(-1)?.params ?? {})
    : null;
  const draft =
    target?.kind === "draft"
      ? useComposerDraftStore.getState().getDraftSession(target.draftId)
      : null;
  const threadRef = target?.kind === "server" ? target.threadRef : null;
  const owner = draft ?? (threadRef ? readThreadShell(threadRef) : null);
  const project = owner ? readProject(scopeProjectRef(owner.environmentId, owner.projectId)) : null;
  const panelRef = draft
    ? (draft.promotedTo ?? scopeThreadRef(draft.environmentId, draft.threadId))
    : threadRef;
  return { threadRef, panelRef, project: project ? projectName(project) : undefined };
}

export const projectName = (project: Parameters<typeof isScratchProject>[0] & { title: string }) =>
  isScratchProject(project, null) ? "My laptop" : project.title.slice(0, 200);

function readPlace(): Place {
  const pathname = router?.state.location.pathname ?? "/";
  const page = /^\/(settings|usage|activity|welcome)(\/|$)/.exec(pathname)?.[1];
  if (page) return { page };
  const { threadRef, panelRef, project } = openThread();
  const surface = panelRef
    ? selectThreadRightPanelState(useRightPanelStore.getState().byThreadKey, panelRef)
    : null;
  const kind = surface?.surfaces.find((entry) => entry.id === surface.activeSurfaceId)?.kind;
  const panel =
    focusedArea === "terminal"
      ? "terminal"
      : focusedArea === "panel" && surface?.isOpen && kind
        ? (PANEL_NAMES[kind] ?? kind)
        : "chat";
  return {
    ...(project ? { project } : {}),
    ...(threadRef ? { threadId: threadRef.threadId } : {}),
    panel,
  };
}

/** The open project and thread, for an event that happens in them. */
function activityPlace(): Pick<Place, "project" | "threadId"> {
  const { threadRef, project } = openThread();
  return {
    ...(project ? { project } : {}),
    ...(threadRef ? { threadId: threadRef.threadId } : {}),
  };
}

/** Where the owner is, in words, for a note about it. */
export function describePlace(): string | undefined {
  const { project, page, panel } = readPlace();
  return (
    [project ?? page, panel === "chat" ? undefined : panel].filter(Boolean).join(", ") || undefined
  );
}

function keysOf(event: KeyboardEvent): string {
  return [
    event.ctrlKey && "Ctrl",
    event.metaKey && "Meta",
    event.altKey && "Alt",
    event.shiftKey && "Shift",
    event.code.replace(/^(Key|Digit|Arrow)/, ""),
  ]
    .filter(Boolean)
    .join("+");
}

/** The name of the shortcut an event presses, or null: ordinary typing never gets one. */
function shortcutName(event: KeyboardEvent): string | null {
  if (!event.ctrlKey && !event.metaKey && !event.altKey) return null;
  if (isIdeaShortcut(event)) return "idea.write";
  const layoutKey = workspaceLayoutKeyOf(event, isMacPlatform(navigator.platform));
  if (layoutKey) return `layout.${layoutKey}`;
  return resolveShortcutCommand(event, appAtomRegistry.get(primaryServerKeybindingsAtom), {
    readContext: () => {
      const { panelRef } = openThread();
      const panel = panelRef
        ? selectThreadRightPanelState(useRightPanelStore.getState().byThreadKey, panelRef)
        : null;
      return {
        terminalFocus: isTerminalFocused(),
        previewFocus: isPreviewFocused(),
        editableFocus: isEditableFocused(event.target),
        composerFocus: isEditableFocused(event.target) && focusedArea === "composer",
        modelPickerOpen: isModelPickerOpen(),
        rightPanelOpen: panel?.isOpen === true,
        previewOpen:
          panel?.isOpen === true && panel.activeSurfaceId?.startsWith("browser:") === true,
        usagePageOpen: router?.state.location.pathname === "/usage",
      };
    },
  });
}

export function startActivityLog(appRouter: AppRouter): void {
  if (started || isLocalEnvironmentDisabled()) return;
  started = true;
  router = appRouter;

  const clock = createActivityClock<Place>({
    stretch: ({ place, start, end }) => {
      const seconds = Math.round((end - start) / 1000);
      if (seconds > 0) logActivity({ type: "time", ...place, seconds }, end);
    },
    idle: (start, end) =>
      logActivity(
        { type: "idle", seconds: Math.min(Math.round((end - start) / 1000), 7 * 86_400) },
        end,
      ),
  });
  const updatePlace = () => clock.setPlace(readPlace(), Date.now());

  const site = createSiteLog();
  let lastFile = "";
  const logOpenFile = () => {
    const { panelRef } = openThread();
    if (!panelRef) return;
    const panel = selectThreadRightPanelState(useRightPanelStore.getState().byThreadKey, panelRef);
    const surface = panel.surfaces.find((entry) => entry.id === panel.activeSurfaceId);
    if (!panel.isOpen || surface?.kind !== "file") return;
    const file = `${panelRef.threadId} ${surface.relativePath}`;
    if (file === lastFile) return;
    lastFile = file;
    logActivity({ type: "file", ...activityPlace(), path: surface.relativePath.slice(0, 400) });
  };
  const onPlaceChange = () => {
    updatePlace();
    logOpenFile();
    site.follow(openThread().panelRef);
  };
  appRouter.subscribe("onResolved", onPlaceChange);
  useRightPanelStore.subscribe((state, previous) => {
    if (state.byThreadKey !== previous.byThreadKey) onPlaceChange();
  });
  document.addEventListener("focusin", (event) => {
    const area = event.target instanceof Element && event.target.closest("[data-workspace-area]");
    const name = area instanceof HTMLElement ? area.dataset.workspaceArea : undefined;
    if (!name || name === "sidebar" || name === focusedArea) return;
    focusedArea = name;
    updatePlace();
  });

  const onInput = () => clock.input(Date.now());
  for (const type of ["pointerdown", "pointermove", "wheel", "keydown"] as const) {
    window.addEventListener(type, onInput, { capture: true, passive: true });
  }
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.repeat || isInsideKeybindingCapture(event.target)) return;
      const name = shortcutName(event);
      if (!name) return;
      // The app marks a key it used. By then every listener has run.
      window.setTimeout(() => {
        if (event.defaultPrevented) logActivity({ type: "command", name, keys: keysOf(event) });
      });
    },
    true,
  );

  const onAttention = () => {
    // Focus inside an embedded PDF leaves the window but not the document.
    if (document.visibilityState === "visible" && document.hasFocus()) {
      clock.enter(Date.now());
      updatePlace();
    } else {
      clock.leave(Date.now());
      void flushActivity();
    }
  };
  window.addEventListener("focus", onAttention);
  window.addEventListener("blur", () => window.setTimeout(onAttention));
  document.addEventListener("visibilitychange", onAttention);
  window.addEventListener("pagehide", () => {
    clock.leave(Date.now());
    logActivity({ type: "app", state: "closed" });
    void flushActivity();
  });

  logActivity({ type: "app", state: "opened" });
  onAttention();
}

/** Logs the site shown in the open thread's browser when it changes. Private tabs are left out. */
function createSiteLog() {
  let followedKey: string | null = null;
  let stop: (() => void) | undefined;
  let lastHost: string | null = null;
  const read = (threadRef: ScopedThreadRef) => {
    const panel = selectThreadRightPanelState(useRightPanelStore.getState().byThreadKey, threadRef);
    const surface = panel.surfaces.find((entry) => entry.id === panel.activeSurfaceId);
    if (!panel.isOpen || surface?.kind !== "preview" || surface.resourceId === null) return;
    const tab = appAtomRegistry.get(previewStateAtom(scopedThreadKey(threadRef))).sessions[
      surface.resourceId
    ];
    if (!tab || tab.profileId === INCOGNITO_BROWSER_PROFILE_ID || !("url" in tab.navStatus)) return;
    const host = URL.canParse(tab.navStatus.url) ? new URL(tab.navStatus.url).hostname : "";
    if (host === "" || host === lastHost) return;
    lastHost = host;
    logActivity({ type: "site", ...activityPlace(), host });
  };
  return {
    follow(threadRef: ScopedThreadRef | null) {
      const key = threadRef ? scopedThreadKey(threadRef) : null;
      if (key !== followedKey) {
        stop?.();
        followedKey = key;
        stop = threadRef
          ? appAtomRegistry.subscribe(previewStateAtom(scopedThreadKey(threadRef)), () =>
              read(threadRef),
            )
          : undefined;
      }
      if (threadRef) read(threadRef);
    },
  };
}
