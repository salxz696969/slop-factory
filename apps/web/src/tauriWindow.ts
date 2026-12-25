/** The windows of the Tauri version, which `tauri/src/main.rs` makes, shows and closes. */
type WindowRequest = "allow" | "reveal" | "close";

const internals = typeof window === "undefined" ? undefined : window.__TAURI_INTERNALS__;
const closeListeners = new Set<(name: string) => void>();

export const inTauri = internals !== undefined;

/** Asks something of a thread's window, or of this one when none is named. */
export async function askTauriWindow(action: WindowRequest, name?: string): Promise<void> {
  await internals?.invoke("thread_window", { name: name ?? null, action }).catch(() => undefined);
}

/** The person closed a thread's window. WebView2 may not tell the page in it. */
export function onTauriWindowClosed(listener: (name: string) => void): void {
  closeListeners.add(listener);
}

export function hearTauriWindowClosed(name: string): void {
  for (const listener of closeListeners) listener(name);
}
