import { inTauri } from "../tauriWindow";
import { focusPage, leavePage } from "./tauriPages";

/**
 * Who has the keyboard: a real page of the Tauri version, or the app around it. The page is in
 * another browser, so an invisible field in the panel stands for it here. While that field is the
 * active element, the shortcuts of the app know that the browser has the focus.
 */

/** Until then something the app opened may still take the focus. */
const AFTER_KEY_MS = 400;
const AFTER_WINDOW_MS = 60;

const fields = new Map<string, HTMLTextAreaElement>();
/** The tab whose page has the keyboard. */
let typing: string | null = null;
let comingBack = 0;
/** The field is only marked, and the page has the keyboard already. */
let marking = false;

if (inTauri) {
  window.addEventListener("focus", () => {
    typing = null;
  });
}

function mark(field: HTMLTextAreaElement, options: FocusOptions = { preventScroll: true }): void {
  marking = true;
  HTMLElement.prototype.focus.call(field, options);
  marking = false;
}

const isActive = (tabId: string) => {
  const field = fields.get(tabId);
  return field !== undefined && document.activeElement === field;
};

function comeBackIn(tabId: string, ms: number): void {
  window.clearTimeout(comingBack);
  comingBack = window.setTimeout(() => {
    if (document.hasFocus() && isActive(tabId)) void focusPage(tabId);
  }, ms);
}

/** Ties the invisible field to the page of a tab, for as long as the field is there. */
export function attachPageField(tabId: string, field: HTMLTextAreaElement): () => void {
  fields.set(tabId, field);
  // Whoever moves the focus to the page finds this field.
  field.focus = (options) => {
    mark(field, options);
    void focusPage(tabId);
  };
  // The window came back from another program, which gives the keyboard to the app.
  const returned = () => {
    if (!marking) comeBackIn(tabId, AFTER_WINDOW_MS);
  };
  field.addEventListener("focus", returned);
  return () => {
    field.removeEventListener("focus", returned);
    if (fields.get(tabId) === field) fields.delete(tabId);
  };
}

/** The page took the keyboard, by a press in it or because the app gave it away. */
export function pageTookFocus(tabId: string): void {
  window.clearTimeout(comingBack);
  typing = tabId;
  const field = fields.get(tabId);
  if (field) mark(field);
  else if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
}

/** Called when something moves over the page, which may have the keyboard at that time. */
export function settleFocus(tabId: string): void {
  if (typing !== tabId || isActive(tabId)) return;
  const field = fields.get(tabId);
  const active = document.activeElement;
  if (active && active !== document.body && active.closest("#root") === null) {
    // A dialog opened late and wants to be typed in.
    typing = null;
    void leavePage(tabId);
  } else if (field) {
    // A menu closed by a press in the page gave the focus back to its button.
    mark(field);
  }
}

/** A key of the app that was pressed in the page. */
export function pressAppKey(tabId: string, press: KeyboardEventInit): void {
  // The shell gave the keyboard to the app with it, except for the keys that are held to resize.
  if (!(press.altKey && press.code?.startsWith("Arrow"))) typing = null;
  const event = new KeyboardEvent("keydown", {
    ...press,
    bubbles: true,
    cancelable: true,
    composed: true,
  });
  const unused = (document.activeElement ?? document.body).dispatchEvent(event);
  // Without a new place for it, typing goes on in the page.
  comeBackIn(tabId, unused ? 0 : AFTER_KEY_MS);
}
