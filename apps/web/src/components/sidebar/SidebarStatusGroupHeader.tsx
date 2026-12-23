import { CheckIcon, ChevronDownIcon, LoaderIcon, MessageCircleQuestionIcon } from "lucide-react";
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
    selectedClassName: "bg-warning/15 ring-1 ring-inset ring-warning/40",
    shortcut: "Alt+1",
  },
  working: {
    label: msg({ context: "sidebar section" })`Working`,
    Icon: LoaderIcon,
    iconClassName: "text-info",
    selectedClassName: "bg-info/15 ring-1 ring-inset ring-info/40",
    shortcut: "Alt+2",
  },
  done: {
    label: msg({ context: "sidebar section" })`Done`,
    Icon: CheckIcon,
    iconClassName: "text-success",
    selectedClassName: "bg-success/15 ring-1 ring-inset ring-success/40",
    shortcut: "Alt+3",
  },
} as const;

/** The group's sidebar tree row; its thread rows name it as their parent. */
export function sidebarStatusGroupRowId(id: SidebarStatusGroupId) {
  return `status-group:${id}`;
}

export const SidebarStatusGroupHeader = memo(function SidebarStatusGroupHeader(props: {
  id: SidebarStatusGroupId;
  count: number;
  collapsed: boolean;
  selected: boolean;
  onSelect: (id: SidebarStatusGroupId) => void;
  onToggle: (id: SidebarStatusGroupId) => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const { label, Icon, iconClassName, selectedClassName, shortcut } = GROUPS[props.id];
  const rowId = sidebarStatusGroupRowId(props.id);
  const name = m(label);
  return (
    <li
      data-testid={`sidebar-status-group-${props.id}`}
      className="relative mt-2 mb-0.5 list-none first:mt-0"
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
              "flex h-8 w-full cursor-pointer items-center gap-2 rounded-md ps-2.5 pe-8 text-left text-xs outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring",
              props.selected
                ? cn("font-semibold text-sidebar-foreground", selectedClassName)
                : "font-medium text-sidebar-muted-foreground hover:bg-sidebar-row-hover hover:text-sidebar-foreground",
            )}
          />
        }
        label={gt`Select with ${{ shortcut }}, then Ctrl+Tab moves through its threads`}
        align="start"
      >
        <Icon aria-hidden className={cn("size-3.5 shrink-0", iconClassName)} />
        <span className="min-w-0 truncate">{name}</span>
        <span className="tabular-nums opacity-70">{props.count}</span>
        <Kbd aria-hidden className="ms-auto pointer-coarse:hidden">
          {shortcut}
        </Kbd>
      </SharedTooltipTrigger>
      <span className="absolute inset-y-0 end-1 flex items-center">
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
