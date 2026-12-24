import type { ScopedThreadRef } from "@t3tools/contracts";
import { useRef } from "react";
import { useStableCallback } from "../../hooks/useStableCallback";
import { useOwnerWindow } from "../../lib/ownerWindow";
import { isPreviewFocused } from "../../lib/previewFocus";
import {
  requestBrowserFocus,
  requestWorkspaceContentFocus,
  requestWorkspaceFocus,
} from "../../lib/workspaceFocus";
import { type RightPanelSurface, useRightPanelStore } from "../../rightPanelStore";
import { useTerminalUiStateStore } from "../../terminalUiStateStore";
import type { ChatColumnHandle } from "./ChatColumn";
import type { WorkspaceLayoutKey } from "./workspaceLayoutKeys";

const RESIZE_STEP = 40;
const MESSAGE_BOX = '[data-testid="composer-editor"]';

interface WorkspaceLayoutInput {
  readonly threadRef: ScopedThreadRef | null;
  readonly viewer: RightPanelSurface | null;
  readonly viewerOpen: boolean;
  /** The viewer is a sheet over the chat, on a narrow window. */
  readonly sheet: boolean;
  readonly chatAway: boolean;
  readonly terminalOpen: boolean;
  readonly browserAvailable: boolean;
  readonly filesAvailable: boolean;
  readonly openBrowser: () => void;
  readonly openFiles: () => void;
  /** Returns false when there is no diff to show. */
  readonly openDiff: () => boolean | void;
  readonly closeViewer: () => void;
  readonly toggleMaximized: () => void;
}

/** Shows, hides and sizes the chat, the viewer beside it and the terminal below them. */
export function useWorkspaceLayout(input: WorkspaceLayoutInput) {
  const { threadRef } = input;
  const doc = useOwnerWindow().document;
  const chatColumnRef = useRef<ChatColumnHandle>(null);

  const showChat = () => {
    if (!threadRef) return;
    const panels = useRightPanelStore.getState();
    if (input.sheet) input.closeViewer();
    panels.setMaximized(threadRef, false);
    panels.setChatHidden(threadRef, false);
    requestWorkspaceFocus({ area: "composer", selector: MESSAGE_BOX }, doc);
  };
  const toggleChat = () => {
    if (!threadRef) return;
    if (input.chatAway) return showChat();
    useRightPanelStore.getState().setChatHidden(threadRef, true);
    requestWorkspaceFocus({ area: "panel" }, doc);
  };
  const toggleChatStable = useStableCallback(toggleChat);

  const toggleViewer = (showing: boolean, open: () => boolean | void) => {
    if (!showing) return open();
    if (!isPreviewFocused(doc)) {
      if (input.viewer?.kind === "preview") return requestBrowserFocus(doc);
      return requestWorkspaceFocus({ area: "panel" }, doc);
    }
    input.closeViewer();
    requestWorkspaceContentFocus(doc);
  };

  const resizeTerminal = (delta: number) => {
    if (!threadRef || !input.terminalOpen) return false;
    // The drawer is capped to the window, so step from the height it shows, not the saved one.
    const drawer = doc.querySelector<HTMLElement>(
      '[data-terminal-owner="drawer"][data-workspace-area]',
    );
    if (!drawer) return false;
    useTerminalUiStateStore.getState().setTerminalHeight(threadRef, drawer.offsetHeight + delta);
  };
  const resizeChat = (delta: number) => {
    if (!input.viewerOpen || input.sheet || input.chatAway) return false;
    chatColumnRef.current?.resizeBy(delta);
  };

  /** Returns false to let the key through. */
  const onLayoutKey = (key: WorkspaceLayoutKey): boolean | void => {
    if (!threadRef) return false;
    const viewerKind = input.viewer?.kind;
    switch (key) {
      case "chat": {
        const focused = doc.activeElement;
        const inMessageBox =
          focused?.matches(MESSAGE_BOX) === true &&
          focused.closest("[data-side-chat-pane]") === null;
        return inMessageBox && input.viewerOpen && !input.sheet ? toggleChat() : showChat();
      }
      case "browser":
        if (!input.browserAvailable) return false;
        return toggleViewer(viewerKind === "preview", input.openBrowser);
      case "files":
        if (!input.filesAvailable) return false;
        return toggleViewer(viewerKind === "files" || viewerKind === "file", input.openFiles);
      case "diff":
        return toggleViewer(viewerKind === "diff", input.openDiff);
      case "fullScreen":
        return input.viewerOpen ? input.toggleMaximized() : false;
      case "chatWider":
        return resizeChat(RESIZE_STEP);
      case "chatNarrower":
        return resizeChat(-RESIZE_STEP);
      case "terminalTaller":
        return resizeTerminal(RESIZE_STEP);
      case "terminalShorter":
        return resizeTerminal(-RESIZE_STEP);
    }
  };

  return { chatColumnRef, onLayoutKey, toggleChatStable };
}
