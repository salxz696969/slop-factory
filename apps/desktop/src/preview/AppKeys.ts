/** A key press as the app page hears it, sent over IPC when a web page had the focus. */
export interface AppKeyPress {
  readonly key: string;
  readonly code: string;
  readonly altKey: boolean;
  readonly ctrlKey: boolean;
  readonly metaKey: boolean;
  readonly shiftKey: boolean;
  readonly repeat: boolean;
}

const LAYOUT_CODES = new Set(["Digit0", "Digit1", "Digit2", "Digit3", "Digit4"]);
const ARROW_CODES = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"]);

/**
 * Keys that act on the app even while a web page has the focus: the layout keys, Ctrl+J, Alt+N,
 * and the keys for tabs and windows. In the browser version the page is a picture inside the app,
 * so the app hears them first. The app matches them in `isAppKeyOverPage` and `ProjectBar`.
 */
export function isAppKey(press: AppKeyPress, isMac: boolean): boolean {
  const { code, altKey, shiftKey } = press;
  const mod = isMac ? press.metaKey : press.ctrlKey;
  if (isMac ? press.ctrlKey : press.metaKey) return false;
  if (altKey) {
    if (shiftKey) return false;
    return mod ? ARROW_CODES.has(code) : LAYOUT_CODES.has(code) || code === "KeyN";
  }
  if (!mod) return false;
  if (shiftKey) return code === "KeyN";
  return (
    press.key.toLowerCase() === "j" ||
    code === "KeyT" ||
    code === "ArrowLeft" ||
    code === "ArrowRight"
  );
}

/** Resizing leaves the focus in the page, so that the key can be held. */
export const keepsPageFocus = (press: AppKeyPress): boolean =>
  press.altKey && ARROW_CODES.has(press.code);
