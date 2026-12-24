import { isIdeaShortcut } from "../../activity/ideaKey";

export type WorkspaceLayoutKey =
  | "chat"
  | "browser"
  | "files"
  | "diff"
  | "fullScreen"
  | "chatWider"
  | "chatNarrower"
  | "terminalTaller"
  | "terminalShorter";

// Read by position: Option+digit types a symbol on macOS, and some layouts shift their digits.
const ALT_KEYS: Readonly<Record<string, WorkspaceLayoutKey>> = {
  Digit1: "chat",
  Digit2: "browser",
  Digit3: "files",
  Digit4: "diff",
  Digit0: "fullScreen",
};

const MOD_ALT_KEYS: Readonly<Record<string, WorkspaceLayoutKey>> = {
  ArrowLeft: "chatWider",
  ArrowRight: "chatNarrower",
  ArrowUp: "terminalTaller",
  ArrowDown: "terminalShorter",
};

/**
 * The layout key an event presses, or null. These have no command name: commands are part of the
 * contracts the phone app shares, and the phone has no such layout.
 */
export function workspaceLayoutKeyOf(
  event: Pick<KeyboardEvent, "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
  isMac: boolean,
): WorkspaceLayoutKey | null {
  if (!event.altKey || event.shiftKey) return null;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  const otherMod = isMac ? event.ctrlKey : event.metaKey;
  if (otherMod) return null;
  return (mod ? MOD_ALT_KEYS : ALT_KEYS)[event.code] ?? null;
}

/** Keys the app keeps while a web page has focus: the layout keys, Alt+N and Ctrl+J. */
export function isAppKeyOverPage(
  event: Parameters<typeof workspaceLayoutKeyOf>[0] & Pick<KeyboardEvent, "key">,
  isMac: boolean,
): boolean {
  if (workspaceLayoutKeyOf(event, isMac) !== null || isIdeaShortcut(event)) return true;
  const mod = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  return mod && event.key.toLowerCase() === "j" && !event.altKey && !event.shiftKey;
}
