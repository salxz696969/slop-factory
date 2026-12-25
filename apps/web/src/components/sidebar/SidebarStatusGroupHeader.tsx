import {
  ArchiveIcon,
  CheckIcon,
  ChevronDownIcon,
  LoaderIcon,
  MessageCircleQuestionIcon,
} from "lucide-react";
import { msg, useGT, useMessages } from "gt-react";
import { memo, type ReactNode } from "react";

import { cn } from "~/lib/utils";
import { Button } from "../ui/button";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import type { SidebarStatusGroupId } from "./sidebarStatusGroups";

const GROUPS = {
  done: {
    label: msg({ context: "sidebar section" })`Recently done`,
    Icon: CheckIcon,
    colorClassName: "[--status-group:var(--success)]",
    shortcut: "Alt+Shift+1",
  },
  input: {
    label: msg({ context: "sidebar section" })`Needs my input`,
    Icon: MessageCircleQuestionIcon,
    colorClassName: "[--status-group:var(--warning)]",
    shortcut: "Alt+Shift+2",
  },
  working: {
    label: msg({ context: "sidebar section" })`Working`,
    Icon: LoaderIcon,
    colorClassName: "[--status-group:var(--info)]",
    shortcut: "Alt+Shift+3",
  },
  archive: {
    label: msg({ context: "sidebar section" })`Archive`,
    Icon: ArchiveIcon,
    colorClassName: "[--status-group:var(--color-neutral-400)]",
    shortcut: "Alt+Shift+4",
  },
} as const;

export function sidebarStatusGroupLabel(id: SidebarStatusGroupId) {
  return GROUPS[id].label;
}

/** The group's sidebar tree row; its thread rows name it as their parent. */
export function sidebarStatusGroupRowId(id: SidebarStatusGroupId) {
  return `status-group:${id}`;
}

/**
 * One list item's slice of its group's panel. The list is flat, so each item draws its own part of
 * the tint and outline, which brighten for the group the user is in. Items inside a panel are a
 * multiple of 4px high, so no seam shows between them at 125%, 150% or 175% display scale.
 */
export function sidebarStatusGroupPanelClassName(
  id: SidebarStatusGroupId,
  input: { readonly selected: boolean; readonly first?: boolean; readonly last: boolean },
) {
  return cn(
    GROUPS[id].colorClassName,
    "border-x px-1 py-px",
    input.selected
      ? "border-(--status-group)/65 bg-(--status-group)/18"
      : "border-(--status-group)/25 bg-(--status-group)/9",
    input.first && "rounded-t-xl border-t",
    input.last && "rounded-b-xl border-b pb-1",
  );
}

/** The last row of a panel that lists only some of its threads. */
export function SidebarStatusGroupMoreRow(props: {
  id: SidebarStatusGroupId;
  rowId: string;
  selected: boolean;
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <li
      className={cn(
        "list-none",
        sidebarStatusGroupPanelClassName(props.id, { selected: props.selected, last: true }),
      )}
    >
      <button
        type="button"
        data-sidebar-row={props.rowId}
        data-sidebar-parent={sidebarStatusGroupRowId(props.id)}
        aria-disabled={props.disabled}
        onClick={props.onClick}
        className="flex h-7 w-full cursor-pointer items-center rounded-lg px-2.5 text-left text-xs text-sidebar-muted-foreground outline-none hover:bg-(--status-group)/18 hover:text-sidebar-foreground focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring aria-disabled:cursor-default"
      >
        {props.children}
      </button>
    </li>
  );
}

export const SidebarStatusGroupHeader = memo(function SidebarStatusGroupHeader(props: {
  id: SidebarStatusGroupId;
  count: number;
  collapsed: boolean;
  /** The open thread is in this group. */
  selected: boolean;
  /** Rows are listed under the heading, so the panel continues below it. */
  hasRows: boolean;
  onSelect: (id: SidebarStatusGroupId) => void;
  onToggle: (id: SidebarStatusGroupId) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const { label, Icon, shortcut } = GROUPS[props.id];
  const rowId = sidebarStatusGroupRowId(props.id);
  const name = m(label);
  return (
    <li
      data-testid={`sidebar-status-group-${props.id}`}
      className={cn(
        "relative mt-2 list-none first:mt-0",
        sidebarStatusGroupPanelClassName(props.id, {
          selected: props.selected,
          first: true,
          last: !props.hasRows,
        }),
        "pt-0.5",
      )}
    >
      <SharedTooltipTrigger
        render={
          <button
            type="button"
            data-sidebar-row={rowId}
            aria-pressed={props.selected}
            aria-keyshortcuts={shortcut}
            onClick={() => props.onSelect(props.id)}
            onDoubleClick={() => props.onToggle(props.id)}
            className={cn(
              "flex h-8 w-full cursor-pointer items-center gap-2 rounded-lg ps-2.5 pe-8 text-left text-sm text-sidebar-foreground outline-none hover:bg-(--status-group)/18 focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
              props.selected ? "font-semibold" : "font-medium",
            )}
          />
        }
        label={
          props.id === "archive"
            ? gt`Open or close with ${{ shortcut }}`
            : gt`Select with ${{ shortcut }}, then Ctrl+Tab moves through its threads`
        }
        align="start"
      >
        <Icon aria-hidden className="size-3.5 shrink-0 text-(--status-group)" />
        <span className="min-w-0 truncate">{name}</span>
        <span className="text-xs tabular-nums opacity-70">{props.count}</span>
      </SharedTooltipTrigger>
      <span className="absolute top-0.5 end-2 flex h-8 items-center">
        <Button
          data-sidebar-action-for={rowId}
          size="icon-xs"
          variant="ghost-muted"
          aria-expanded={!props.collapsed}
          aria-label={
            props.collapsed ? gt`Expand ${{ group: name }}` : gt`Collapse ${{ group: name }}`
          }
          onClick={() => props.onToggle(props.id)}
        >
          <ChevronDownIcon
            aria-hidden
            className={cn("transition-transform", props.collapsed && "-rotate-90")}
          />
        </Button>
      </span>
    </li>
  );
});
