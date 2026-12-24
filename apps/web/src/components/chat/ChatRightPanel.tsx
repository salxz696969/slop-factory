import type { ScopedThreadRef } from "@t3tools/contracts";
import { previewRuntimeTabId } from "../../browser/previewRuntimeTabId";
import { useThreadPreviewState } from "../../previewStateStore";
import { RightPanelSheet } from "../RightPanelSheet";
import { RightPanelTabs, type RightPanelTabsProps } from "../RightPanelTabs";

type ChatRightPanelProps = Omit<
  RightPanelTabsProps,
  | "mode"
  | "maximized"
  | "atWindowEnd"
  | "previewSessions"
  | "desktopByTabId"
  | "previewRuntimeTabId"
> & {
  readonly threadRef: ScopedThreadRef;
  readonly sheet: boolean;
  /** The chat column is beside the panel, between it and the window's right edge. */
  readonly chatBeside: boolean;
  readonly sheetAnimationDurationMs: number;
  readonly onCloseSheet: () => void;
};

/**
 * The viewer: inline it takes the space the chat column leaves, and on narrow layouts it is a
 * sheet. Browser preview session state lives here rather than in ChatView so frequent updates
 * stay localized to the panel.
 */
export function ChatRightPanel(props: ChatRightPanelProps) {
  const { threadRef, sheet, sheetAnimationDurationMs, onCloseSheet, chatBeside, ...tabs } = props;
  const previewState = useThreadPreviewState(threadRef);
  const resolvePreviewRuntimeTabId = (tabId: string) =>
    previewRuntimeTabId(threadRef, previewState.serverEpoch, tabId);
  if (!sheet) {
    return (
      <RightPanelTabs
        {...tabs}
        mode="inline"
        maximized
        atWindowEnd={!chatBeside}
        previewSessions={previewState.sessions}
        desktopByTabId={previewState.desktopByTabId}
        previewRuntimeTabId={resolvePreviewRuntimeTabId}
      />
    );
  }
  return (
    <RightPanelSheet
      animationDurationMs={sheetAnimationDurationMs}
      open={tabs.open === true}
      onClose={onCloseSheet}
    >
      <RightPanelTabs
        {...tabs}
        mode="sheet"
        previewSessions={previewState.sessions}
        desktopByTabId={previewState.desktopByTabId}
        previewRuntimeTabId={resolvePreviewRuntimeTabId}
      />
    </RightPanelSheet>
  );
}
