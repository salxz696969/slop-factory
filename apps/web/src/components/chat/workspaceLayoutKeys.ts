import type { KeybindingShortcut } from "@t3tools/contracts";
import { isIdeaShortcut } from "../../activity/ideaKey";
import { formatShortcutLabel } from "../../keybindings";

export type WorkspaceLayoutKey =
  | "chat"
  | "floatChat"
  | "hideChat"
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

// Letters, because Alt+Shift+1 to Alt+Shift+4 select the sidebar's groups and Alt+5 and up pick
// answers to an agent's question.
const ALT_SHIFT_KEYS: Readonly<Record<string, WorkspaceLayoutKey>> = {
  KeyF: "floatChat",
  KeyH: "hideChat",
};

/**
 * The layout key an event presses, or null. These have no command name: commands are part of the
 * contracts the phone app shares, and the phone has no such layout.
 */
export function workspaceLayoutKeyOf(
  event: Pick<KeyboardEvent, "code" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">,
  isMac: boolean,
): WorkspaceLayoutKey | null {
  if (!event.altKey) return null;
  const mod = isMac ? event.metaKey : event.ctrlKey;
  const otherMod = isMac ? event.ctrlKey : event.metaKey;
  if (otherMod) return null;
  if (event.shiftKey) return mod ? null : (ALT_SHIFT_KEYS[event.code] ?? null);
  return (mod ? MOD_ALT_KEYS : ALT_KEYS)[event.code] ?? null;
}

const LAYOUT_KEYS = [
  { codes: ALT_KEYS, modKey: false, shiftKey: false },
  { codes: ALT_SHIFT_KEYS, modKey: false, shiftKey: true },
  { codes: MOD_ALT_KEYS, modKey: true, shiftKey: false },
];

/** The keys of a layout action, as `keybindings` describes them. */
export function workspaceLayoutShortcut(key: WorkspaceLayoutKey): KeybindingShortcut {
  for (const { codes, ...modifiers } of LAYOUT_KEYS) {
    const code = Object.keys(codes).find((candidate) => codes[candidate] === key);
    if (code === undefined) continue;
    return {
      key: code.replace(/^(Key|Digit)/, "").toLowerCase(),
      altKey: true,
      ctrlKey: false,
      metaKey: false,
      ...modifiers,
    };
  }
  throw new Error(`No keys for ${key}`);
}

export function workspaceLayoutLabel(key: WorkspaceLayoutKey, platform?: string): string {
  return formatShortcutLabel(workspaceLayoutShortcut(key), platform);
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
