import type { ResolvedKeybindingsConfig } from "@t3tools/contracts";

import { effectiveShortcutsForCommand } from "~/keybindings";
import { appAtomRegistry } from "~/rpc/atomRegistry";
import { primaryServerKeybindingsAtom } from "~/state/server";

import { setAppKeys } from "./tauriPages";

/** WebView2 does these itself, and then the keyboard stays in the page. */
const OF_THE_PAGE = new Set(["ctrl+r", "ctrl+=", "ctrl++", "ctrl+-", "ctrl+0"]);

/** The keys that reach the app while a web page has the keyboard, as `tauri/src/rules.rs` names them. */
export function appKeysOverPage(keybindings: ResolvedKeybindingsConfig): string[] {
  const context = {
    previewFocus: true,
    previewOpen: true,
    rightPanelOpen: true,
    terminalFocus: false,
    // The page may be typing in a field of its own.
    editableFocus: true,
    modelPickerOpen: false,
    isDesktop: false,
    isWeb: true,
  };
  const keys = new Set<string>();
  for (const command of new Set(keybindings.map((binding) => binding.command))) {
    for (const shortcut of effectiveShortcutsForCommand(keybindings, command, { context })) {
      if (shortcut.metaKey) continue;
      const held = [
        shortcut.modKey || shortcut.ctrlKey ? "ctrl+" : "",
        shortcut.altKey ? "alt+" : "",
        shortcut.shiftKey ? "shift+" : "",
      ].join("");
      const key = held + shortcut.key;
      if (!OF_THE_PAGE.has(key)) keys.add(key);
    }
  }
  return [...keys];
}

/** Tells the shell the keys now and after every change of them. */
export function startAppKeysOverPage(): () => void {
  return appAtomRegistry.subscribe(
    primaryServerKeybindingsAtom,
    (keybindings) => void setAppKeys(appKeysOverPage(keybindings)).catch(() => undefined),
    { immediate: true },
  );
}
