import {
  DEFAULT_BROWSER_PROFILE_ID,
  type DesktopPreviewBridge,
  type DesktopPreviewOpenLinkEvent,
  type DesktopPreviewTabDefaults,
  type DesktopPreviewTabState,
  INCOGNITO_BROWSER_PROFILE_ID,
  PREVIEW_ZOOM_LEVELS,
} from "@t3tools/contracts";

import { hearTauriWindowClosed } from "../tauriWindow";
import type { BrowserSurfaceRect } from "./browserSurfaceStore";
import { pressAppKey } from "./tauriFocus";

/**
 * The browser panel of the Tauri version. A page is a WebView2 of its own above this one, so this
 * tells `tauri/src/pages.rs` where it belongs and what to do. The messages are in
 * `tauri/src/wire.rs`. For the rest of the app it looks like the bridge of the Electron version.
 */
interface TauriInternals {
  readonly invoke: (command: string, payload?: unknown) => Promise<unknown>;
}

declare global {
  interface Window {
    readonly __TAURI_INTERNALS__?: TauriInternals;
    slopPages?: (told: Told) => void;
  }
}

type PageState = Pick<
  DesktopPreviewTabState,
  "navStatus" | "canGoBack" | "canGoForward" | "zoomFactor" | "audioMuted" | "audible"
>;

type Told =
  | { readonly type: "state"; readonly tab: string; readonly state: PageState }
  | { readonly type: "focus"; readonly tab: string }
  | { readonly type: "key"; readonly tab: string; readonly press: KeyboardEventInit }
  | {
      readonly type: "link";
      readonly tab: string;
      readonly url: string;
      readonly popup: number | null;
    }
  | { readonly type: "closed"; readonly tab: string }
  | { readonly type: "windowClosed"; readonly name: string }
  | {
      readonly type: "downloaded";
      readonly tab: string;
      readonly file: string;
      readonly saved: boolean;
    }
  | {
      readonly type: "found";
      readonly tab: string;
      readonly active: number;
      readonly matches: number;
    };

export interface PageHole extends BrowserSurfaceRect {
  readonly radius: number;
}

export interface PagePlace {
  /** The part of the page that shows. */
  readonly area: BrowserSurfaceRect;
  /** The whole page. */
  readonly page: BrowserSurfaceRect;
  /** Pixels of the screen for one of the page, without its zoom. */
  readonly scale: number;
  readonly shown: boolean;
  readonly covered: boolean;
  readonly holes: readonly PageHole[];
}

type Action =
  | {
      readonly do: "open";
      readonly url: string;
      readonly profile: string;
      readonly incognito: boolean;
      readonly zoom: number;
    }
  | { readonly do: "place"; readonly place: PagePlace }
  | { readonly do: "navigate"; readonly url: string }
  | { readonly do: "zoom"; readonly factor: number }
  | { readonly do: "mute"; readonly muted: boolean }
  | { readonly do: "adopt"; readonly popup: number }
  | {
      readonly do: "find";
      readonly text: string;
      readonly forward: boolean;
      readonly newSession: boolean;
    }
  | {
      readonly do:
        | "back"
        | "forward"
        | "reload"
        | "hardReload"
        | "stop"
        | "focus"
        | "leave"
        | "stopFind"
        | "close";
    };

interface Page {
  readonly zoom: number;
  /** What its page uses, once there is one. */
  profile: string | null;
  /** Where to go once the profile is known. */
  wanted: string | null;
  /** Made when the tab is first shown or sent somewhere, so that old tabs cost nothing. */
  opened: boolean;
  state: PageState | null;
}

const internals = typeof window === "undefined" ? undefined : window.__TAURI_INTERNALS__;
const pages = new Map<string, Page>();
/** Often known before the tab itself is made. A page never opens without it, in a wrong one. */
const profiles = new Map<string, string>();
const stateListeners = new Set<Parameters<DesktopPreviewBridge["onStateChange"]>[0]>();
const linkListeners = new Set<(event: DesktopPreviewOpenLinkEvent) => void>();
const focusListeners = new Set<(tabId: string) => void>();
const findListeners = new Set<Parameters<DesktopPreviewBridge["onFindResult"]>[0]>();
const popupListeners = new Set<(event: PagePopupEvent) => void>();
const downloadListeners = new Set<(event: PageDownloadEvent) => void>();
const closeListeners = new Set<(tabId: string) => void>();
/** Popups whose page is there, for tabs that are still being made. */
const popups = new Map<string, { readonly popup: number; readonly profile: string | null }>();

/** A page opened a window of its own that it goes on talking to. */
export interface PagePopupEvent {
  readonly openerTabId: string;
  readonly url: string;
  readonly popup: number;
}

/** A file that a page sent is in the person's downloads, or could not be saved. */
export interface PageDownloadEvent {
  readonly file: string;
  readonly saved: boolean;
}

/** What a menu over a page does with it, once the shell has answered. */
let overlay: "picture" | "holes" = "holes";
export const pageOverlay = () => overlay;

async function ask(tabId: string, action: Action): Promise<void> {
  await internals?.invoke("page", { tab: tabId, action });
}

/** Asks only for a page that is there; the shell ignores the others as well. */
const askOpened = (action: Action) => async (tabId: string) => {
  if (pages.get(tabId)?.opened) await ask(tabId, action);
};

function whole(tabId: string, state: PageState): DesktopPreviewTabState {
  return {
    ...state,
    tabId,
    // The app only looks at whether there is one.
    webContentsId: 1,
    pictureInPicture: false,
    colorScheme: "system",
    controller: "none",
    capturing: false,
    viewerSize: null,
    updatedAt: new Date().toISOString(),
  };
}

function hear(told: Told): void {
  switch (told.type) {
    case "state": {
      const page = pages.get(told.tab);
      if (!page) return;
      page.state = told.state;
      // The browser behind it is gone; loading the page again makes a new one.
      if (told.state.navStatus.kind === "LoadFailed" && told.state.navStatus.code === -1000) {
        page.opened = false;
      }
      for (const listener of stateListeners) listener(told.tab, whole(told.tab, told.state));
      return;
    }
    case "focus": {
      for (const listener of focusListeners) listener(told.tab);
      return;
    }
    case "key":
      pressAppKey(told.tab, told.press);
      return;
    case "link":
      if (told.popup !== null) {
        const event = { openerTabId: told.tab, url: told.url, popup: told.popup };
        for (const listener of popupListeners) listener(event);
        return;
      }
      for (const listener of linkListeners) {
        listener({ tabId: told.tab, url: told.url, background: false });
      }
      return;
    case "closed":
      for (const listener of closeListeners) listener(told.tab);
      return;
    case "windowClosed":
      hearTauriWindowClosed(told.name);
      return;
    case "downloaded":
      for (const listener of downloadListeners) listener(told);
      return;
    case "found":
      for (const listener of findListeners) {
        listener({ tabId: told.tab, activeMatchOrdinal: told.active, matches: told.matches });
      }
  }
}

if (internals) {
  window.slopPages = hear;
  void internals.invoke("pages_ready").then((answer) => {
    overlay = answer === "picture" ? "picture" : "holes";
  });
}

/** Makes the page of a tab, or does nothing when it is there. */
export async function openPage(tabId: string, url: string): Promise<void> {
  const page = pages.get(tabId);
  if (!page || page.opened) return;
  const profile = profiles.get(tabId);
  if (profile === undefined) {
    page.wanted = url;
    return;
  }
  page.opened = true;
  page.profile = profile;
  await ask(tabId, {
    do: "open",
    url,
    profile,
    incognito: profile === INCOGNITO_BROWSER_PROFILE_ID,
    zoom: page.zoom,
  });
}

export async function setPageProfile(tabId: string, profile: string): Promise<void> {
  profiles.set(tabId, profile);
  const page = pages.get(tabId);
  if (!page?.wanted) return;
  const url = page.wanted;
  page.wanted = null;
  await openPage(tabId, url);
}

export const placePage = (tabId: string, place: PagePlace) =>
  askOpened({ do: "place", place })(tabId);
/** Gives the keyboard back to this page while the web page has it. */
export const leavePage = (tabId: string) => askOpened({ do: "leave" })(tabId);
export const focusPage = (tabId: string) => askOpened({ do: "focus" })(tabId);

export function onPageFocus(listener: (tabId: string) => void): () => void {
  focusListeners.add(listener);
  return () => focusListeners.delete(listener);
}

/** Which keys go to the app while a web page has the keyboard, such as `ctrl+shift+s`. */
export async function setAppKeys(keys: readonly string[]): Promise<void> {
  await internals?.invoke("page_keys", { keys });
}

export function onPagePopup(listener: (event: PagePopupEvent) => void): () => void {
  popupListeners.add(listener);
  return () => popupListeners.delete(listener);
}

export function onPageDownload(listener: (event: PageDownloadEvent) => void): () => void {
  downloadListeners.add(listener);
  return () => downloadListeners.delete(listener);
}

/** The file that a tab got in place of a page, which the shell adds to its state. */
export function pageDownload(
  status: DesktopPreviewTabState["navStatus"],
): { readonly id: string; readonly fileName: string } | undefined {
  return (status as { readonly download?: { readonly id: string; readonly fileName: string } })
    .download;
}

/** A page that another page opened has closed itself. */
export function onPageClosed(listener: (tabId: string) => void): () => void {
  closeListeners.add(listener);
  return () => closeListeners.delete(listener);
}

/** The tab shows the page of the popup, now or as soon as it exists. */
export function adoptPopup(tabId: string, { openerTabId, popup }: PagePopupEvent): void {
  popups.set(tabId, { popup, profile: pages.get(openerTabId)?.profile ?? null });
  void takePopup(tabId);
}

/** No tab could be made for it. */
export async function dropPopup({ popup }: PagePopupEvent): Promise<void> {
  await ask(`popup-${popup}`, { do: "close" });
}

async function takePopup(tabId: string): Promise<void> {
  const page = pages.get(tabId);
  const taken = popups.get(tabId);
  if (!page || !taken) return;
  popups.delete(tabId);
  page.opened = true;
  page.profile = taken.profile;
  await ask(tabId, { do: "adopt", popup: taken.popup });
}

/** A picture of the page as it is now, or null when there is none in time. */
export async function pagePicture(tabId: string, withinMs: number): Promise<Blob | null> {
  if (!internals) return null;
  const taken = internals
    .invoke("page_picture", { tab: tabId })
    .then((png) => new Blob([png as ArrayBuffer], { type: "image/png" }))
    .catch(() => null);
  const late = new Promise<null>((resolve) => setTimeout(() => resolve(null), withinMs));
  return Promise.race([taken, late]);
}

async function zoomBy(tabId: string, step: 1 | -1): Promise<void> {
  const now = pages.get(tabId)?.state?.zoomFactor ?? 1;
  const next =
    step > 0
      ? PREVIEW_ZOOM_LEVELS.find((level) => level > now + 0.001)
      : PREVIEW_ZOOM_LEVELS.findLast((level) => level < now - 0.001);
  if (next !== undefined) await askOpened({ do: "zoom", factor: next })(tabId);
}

const missing = () => Promise.reject(new Error("The Tauri version cannot do this yet."));
const nothing = () => Promise.resolve();
const silent = () => () => {};
const listen =
  <Listener>(listeners: Set<Listener>) =>
  (listener: Listener) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  };

function createTab(tabId: string, defaults?: DesktopPreviewTabDefaults): Promise<void> {
  if (!pages.has(tabId)) {
    pages.set(tabId, {
      zoom: defaults?.zoomFactor ?? 1,
      profile: null,
      wanted: null,
      opened: false,
      state: null,
    });
  }
  return takePopup(tabId);
}

async function reload(tabId: string, how: "reload" | "hardReload"): Promise<void> {
  const page = pages.get(tabId);
  if (!page) return;
  if (page.opened) return ask(tabId, { do: how });
  const status = page.state?.navStatus;
  if (status && status.kind !== "Idle") await openPage(tabId, status.url);
}

/** The bridge of the Electron version, as far as a WebView2 page can do it. Null outside Tauri. */
export const tauriPreview: DesktopPreviewBridge | null = internals
  ? {
      createTab,
      closeTab: async (tabId) => {
        const opened = pages.get(tabId)?.opened;
        pages.delete(tabId);
        profiles.delete(tabId);
        if (opened) await ask(tabId, { do: "close" });
      },
      navigate: async (tabId, url) => {
        if (pages.get(tabId)?.opened) await ask(tabId, { do: "navigate", url });
        else await openPage(tabId, url);
      },
      goBack: askOpened({ do: "back" }),
      goForward: askOpened({ do: "forward" }),
      refresh: (tabId) => reload(tabId, "reload"),
      hardReload: (tabId) => reload(tabId, "hardReload"),
      stopLoading: askOpened({ do: "stop" }),
      zoomIn: (tabId) => zoomBy(tabId, 1),
      zoomOut: (tabId) => zoomBy(tabId, -1),
      resetZoom: askOpened({ do: "zoom", factor: 1 }),
      setZoomFactor: (tabId, factor) => askOpened({ do: "zoom", factor })(tabId),
      setAudioMuted: (tabId, muted) => askOpened({ do: "mute", muted })(tabId),
      clearCookies: (_environmentId, profileId) => clear("cookies", profileId),
      clearCache: (_environmentId, profileId) => clear("cache", profileId),
      getPreviewConfig: (_environmentId, profileId) =>
        Promise.resolve({
          partition: profileId ?? DEFAULT_BROWSER_PROFILE_ID,
          webPreferences: "",
          preloadUrl: null,
        }),
      findInPage: (tabId, text, options) => askOpened({ do: "find", text, ...options })(tabId),
      stopFindInPage: askOpened({ do: "stopFind" }),
      onFindResult: listen(findListeners),
      onStateChange: listen(stateListeners),
      onOpenLink: listen(linkListeners),
      registerWebview: nothing,
      setForwardedShortcuts: nothing,
      setColorScheme: nothing,
      setShown: nothing,
      setCaptureDrawn: nothing,
      setAnnotationTheme: nothing,
      setAnnotationSendEnabled: nothing,
      cancelPickElement: nothing,
      stopPortForward: nothing,
      resolveTunnelAccess: nothing,
      listPortForwards: () => Promise.resolve([]),
      listBrowserImportSources: () => Promise.resolve([]),
      sharesLoopback: () => Promise.resolve(true),
      onTunnelAccessRequest: silent,
      onPortForwards: silent,
      onPointerEvent: silent,
      annotationVoice: { onEvent: silent, update: nothing },
      openDevTools: missing,
      forwardPort: missing,
      importBrowserCookies: missing,
      pickElement: missing,
      captureScreenshot: missing,
      revealArtifact: missing,
      copyArtifactToClipboard: missing,
      readArtifact: missing,
      pictureInPicture: { open: missing, close: nothing },
      recording: {
        onInput: silent,
        startScreencast: missing,
        stopScreencast: nothing,
        save: missing,
      },
    }
  : null;

/** Also works without an open page of the profile, and answers once its data is gone. */
async function clear(
  what: "cookies" | "cache",
  profile: string = DEFAULT_BROWSER_PROFILE_ID,
): Promise<void> {
  const incognito = profile === INCOGNITO_BROWSER_PROFILE_ID;
  await internals?.invoke("clear_profile", { profile, incognito, what });
}
