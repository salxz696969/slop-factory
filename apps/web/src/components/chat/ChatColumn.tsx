import { useGT } from "gt-react";
import {
  type CSSProperties,
  type MouseEventHandler,
  type ReactNode,
  type Ref,
  useImperativeHandle,
} from "react";
import { usePreviewPanelInlineSize } from "../../hooks/usePreviewPanelInlineSize";
import { RESIZABLE_WIDTH_PROPERTY } from "../../hooks/useResizableWidth";
import { cn } from "../../lib/utils";
import { RightPanelResizeHandle } from "../preview/RightPanelResizeHandle";

const CHAT_COLUMN_WIDTH_STORAGE_KEY = "t3code:chat-column-width";
const CHAT_COLUMN_DEFAULT_WIDTH = 420;

export interface ChatColumnHandle {
  /** Makes the column wider, or narrower when `delta` is negative, and remembers the width. */
  readonly resizeBy: (delta: number) => void;
}

/**
 * The chat. Alone it fills the workspace; beside an open viewer it is a resizable column on the
 * right. The width lives here rather than in ChatView so a resize does not render the chat again.
 */
export function ChatColumn({
  ref,
  ...props
}: {
  readonly ref?: Ref<ChatColumnHandle>;
  readonly besideViewer: boolean;
  /** Hidden, or covered by a full screen viewer. */
  readonly away: boolean;
  readonly headerHeight: string;
  readonly onMouseUp: MouseEventHandler<HTMLDivElement>;
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const { besideViewer, away } = props;
  const { width, setWidth, handlers, observeRow } = usePreviewPanelInlineSize({
    enabled: besideViewer,
    widthStorageKey: CHAT_COLUMN_WIDTH_STORAGE_KEY,
    defaultWidth: CHAT_COLUMN_DEFAULT_WIDTH,
  });
  useImperativeHandle(ref, () => ({ resizeBy: (delta) => setWidth(width + delta) }));

  return (
    <div
      ref={(host) => (host === null ? undefined : observeRow(host))}
      className={cn(
        "relative flex min-h-0 min-w-0 overflow-x-clip",
        away ? "w-0 flex-none" : besideViewer ? "w-(--resizable-width) flex-none" : "flex-1",
      )}
      data-chat-column-maximized-away={away ? "true" : "false"}
      data-chat-column
      style={
        {
          [RESIZABLE_WIDTH_PROPERTY]: `${width}px`,
          "--chat-header-height": props.headerHeight,
        } as CSSProperties
      }
      inert={away}
      onMouseUp={props.onMouseUp}
    >
      {besideViewer && !away ? (
        <RightPanelResizeHandle handlers={handlers} label={gt`Resize chat`} />
      ) : null}
      {/* Keeps its width while hidden, so the conversation does not lay out again at no width. */}
      <div
        className={cn(
          "flex min-h-0 min-w-0 flex-col overflow-x-hidden [--resizable-width:inherit]",
          besideViewer ? "w-(--resizable-width) shrink-0 border-l border-border" : "flex-1",
        )}
      >
        {props.children}
      </div>
    </div>
  );
}
