import { create } from "zustand";

import { isElectron } from "../env";
import { whenDesktopTabClosed } from "./desktopTabLifetime";

/**
 * Which window draws a browser page. Every window knows every browser tab, but a page is one
 * webview, so only the window that holds the tab's lock mounts it. The window that shows the tab
 * asks for it, and the page loads again there.
 */
const LOCK_PREFIX = "t3code:browser-tab:";
const CHANNEL = "t3code:browser-tabs";
/** Long enough for the asking window to be first in line. */
const STEP_BACK_MS = 500;

const ELSEWHERE_MS = 1_000;
/** Unknown until the lock answers, which takes a moment even when no other window has the tab. */
type TabHost = "here" | "elsewhere" | undefined;
const useTabHosts = create<Record<string, TabHost>>(() => ({}));
const forgetTabHost = (tabId: string) =>
  useTabHosts.setState(({ [tabId]: _, ...tabs }) => tabs, true);
const steppingBack = new Map<string, () => void>();
const channel = isElectron && navigator.locks ? new BroadcastChannel(CHANNEL) : null;
if (channel) {
  channel.onmessage = (event: MessageEvent<unknown>) => {
    if (typeof event.data === "string") steppingBack.get(event.data)?.();
  };
}

export const isBrowserTabHosted = (tabId: string): boolean =>
  channel === null || useTabHosts.getState()[tabId] === "here";

export const useBrowserTabHost = (tabId: string): TabHost =>
  useTabHosts((tabs) => (channel === null ? "here" : tabs[tabId]));

/** Brings a tab's page to this window. */
export function requestBrowserTab(tabId: string): void {
  if (isBrowserTabHosted(tabId)) return;
  // oxlint-disable-next-line unicorn/require-post-message-target-origin -- A BroadcastChannel has no target; it only reaches this app's own pages.
  channel?.postMessage(tabId);
}

/** Draws the tab here whenever no other window does. */
export function hostBrowserTab(tabId: string): () => void {
  if (channel === null) return () => {};
  let waiting = new AbortController();
  let release: (() => void) | null = null;
  let retry: number | undefined;
  let elsewhere: number | undefined;

  const wait = () => {
    const attempt = new AbortController();
    waiting = attempt;
    elsewhere = window.setTimeout(() => {
      useTabHosts.setState({ [tabId]: "elsewhere" });
    }, ELSEWHERE_MS);
    void navigator.locks
      .request(LOCK_PREFIX + tabId, { signal: attempt.signal }, () => {
        if (attempt.signal.aborted) return undefined;
        return new Promise<void>((resolve) => {
          release = resolve;
          window.clearTimeout(elsewhere);
          useTabHosts.setState({ [tabId]: "here" });
        });
      })
      .catch(() => undefined);
  };
  const letGo = () => {
    window.clearTimeout(retry);
    window.clearTimeout(elsewhere);
    waiting.abort();
    const done = release;
    release = null;
    if (done === null) return;
    // The next window creates a tab with the same id, so this one has to be closed first.
    const closed = whenDesktopTabClosed(tabId);
    useTabHosts.setState({ [tabId]: undefined });
    void closed.finally(done);
  };
  const stepBack = () => {
    letGo();
    retry = window.setTimeout(wait, STEP_BACK_MS);
  };

  steppingBack.set(tabId, stepBack);
  wait();
  return () => {
    letGo();
    // Another mount of the same tab can already have taken over.
    if (steppingBack.get(tabId) !== stepBack) return;
    steppingBack.delete(tabId);
    forgetTabHost(tabId);
  };
}
