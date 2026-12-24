import {
  ArchiveIcon,
  CheckIcon,
  ChevronDownIcon,
  LoaderIcon,
  MessageCircleQuestionIcon,
} from "lucide-react";
import { msg, useGT, useMessages } from "gt-react";
import { memo } from "react";

import { cn } from "~/lib/utils";
import { Button } from "../ui/button";
import { Kbd } from "../ui/kbd";
import { SharedTooltipTrigger } from "../ui/shared-tooltip";
import type { SidebarStatusGroupId } from "./sidebarStatusGroups";

const GROUPS = {
  input: {
    label: msg({ context: "sidebar section" })`Needs my input`,
    Icon: MessageCircleQuestionIcon,
    iconClassName: "text-warning",
    litClassName: "bg-warning/15 ring-warning/35 hover:bg-warning/22",
    selectedClassName: "bg-warning/30 ring-warning/70",
    backdropClassName: "bg-warning/10 shadow-warning/10",
    shortcut: "Alt+2",
  },
  working: {
    label: msg({ context: "sidebar section" })`Working`,
    Icon: LoaderIcon,
    iconClassName: "text-info",
    litClassName: "bg-info/15 ring-info/35 hover:bg-info/22",
    selectedClassName: "bg-info/30 ring-info/70",
    backdropClassName: "bg-info/10 shadow-info/10",
    shortcut: "Alt+3",
  },
  done: {
    label: msg({ context: "sidebar section" })`Recently done`,
    Icon: CheckIcon,
    iconClassName: "text-success",
    litClassName: "bg-success/15 ring-success/35 hover:bg-success/22",
    selectedClassName: "bg-success/30 ring-success/70",
    backdropClassName: "bg-success/10 shadow-success/10",
    shortcut: "Alt+1",
  },
  archive: {
    label: msg({ context: "sidebar section" })`Archive`,
    Icon: ArchiveIcon,
    iconClassName: "text-muted-foreground",
    litClassName: "bg-foreground/5 ring-foreground/15 hover:bg-foreground/10",
    selectedClassName: "bg-foreground/15 ring-foreground/35",
    backdropClassName: "bg-foreground/5 shadow-foreground/5",
    shortcut: "Alt+4",
  },
} as const;

export function sidebarStatusGroupLabel(id: SidebarStatusGroupId) {
  return GROUPS[id].label;
}

/** The group's sidebar tree row; its thread rows name it as their parent. */
export function sidebarStatusGroupRowId(id: SidebarStatusGroupId) {
  return `status-group:${id}`;
}

/** The tint behind a row of the selected group. The shadow fills the 1px gap below the row. */
export function sidebarStatusGroupBackdropClassName(id: SidebarStatusGroupId, last: boolean) {
  return cn(GROUPS[id].backdropClassName, last ? "rounded-b-md" : "shadow-2xs");
}

export const SidebarStatusGroupHeader = memo(function SidebarStatusGroupHeader(props: {
  id: SidebarStatusGroupId;
  count: number;
  collapsed: boolean;
  selected: boolean;
  /** Rows are listed under the heading, so the selected group's tint continues below it. */
  hasRows: boolean;
  onSelect: (id: SidebarStatusGroupId) => void;
  onToggle: (id: SidebarStatusGroupId) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const {
    label,
    Icon,
    iconClassName,
    litClassName,
    selectedClassName,
    backdropClassName,
    shortcut,
  } = GROUPS[props.id];
  const rowId = sidebarStatusGroupRowId(props.id);
  const name = m(label);
  return (
    <li
      data-testid={`sidebar-status-group-${props.id}`}
      className={cn(
        "relative mt-2 list-none pb-0.5 first:mt-0",
        props.selected && props.hasRows && cn("rounded-t-md shadow-2xs", backdropClassName),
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
              "flex h-8 w-full cursor-pointer items-center gap-2 rounded-md ps-2.5 pe-8 text-left text-xs text-sidebar-foreground ring-1 ring-inset outline-none focus-visible:ring-2 focus-visible:ring-ring",
              props.selected
                ? cn("font-semibold", selectedClassName)
                : cn("font-medium", litClassName),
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
        <Icon aria-hidden className={cn("size-3.5 shrink-0", iconClassName)} />
        <span className="min-w-0 truncate">{name}</span>
        <span className="tabular-nums opacity-70">{props.count}</span>
        <Kbd aria-hidden className="ms-auto pointer-coarse:hidden">
          {shortcut}
        </Kbd>
      </SharedTooltipTrigger>
      <span className="absolute top-0 end-1 flex h-8 items-center">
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
