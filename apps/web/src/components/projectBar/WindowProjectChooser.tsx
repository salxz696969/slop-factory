import { groupIconFallbacks } from "@t3tools/client-runtime/state/project-grouping";
import { useNavigate } from "@tanstack/react-router";
import { useGT } from "gt-react";
import { FolderPlusIcon } from "lucide-react";
import type { KeyboardEvent } from "react";

import { closeNewTab, showProjectTab, useAppWindowStore } from "../../appWindow";
import { openCommandPalette } from "../../commandPaletteBus";
import { workspaceAreaProps } from "../../lib/workspaceFocus";
import type { SidebarProjectSnapshot } from "../../sidebarProjectGrouping";
import { textDirection } from "../../textDirection";
import { useThreadSelectionStore } from "../../threadSelectionStore";
import { ProjectFavicon } from "../ProjectFavicon";
import { Button } from "../ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "../ui/empty";
import { SidebarInset } from "../ui/sidebar";

/** The page of a new tab: the project it is for. A new window starts with one. */
export function WindowProjectChooser({
  projects,
}: {
  readonly projects: readonly SidebarProjectSnapshot[];
}) {
  const gt = useGT();
  const navigate = useNavigate();
  const openTabs = useAppWindowStore((state) => state.projectTabs);
  const choices = projects.filter((project) => !openTabs.includes(project.projectKey));
  const choose = (projectKey: string) => {
    useThreadSelectionStore.getState().clearSelection();
    void navigate({ to: showProjectTab(projectKey) });
  };
  const goBack = () => void navigate({ to: closeNewTab() });
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      goBack();
      return;
    }
    const direction = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : null;
    if (direction === null) return;
    const buttons = [...event.currentTarget.querySelectorAll("button")];
    const from = buttons.findIndex((button) => button === event.target);
    if (from === -1) return;
    event.preventDefault();
    buttons[(from + direction + buttons.length) % buttons.length]?.focus();
  };
  return (
    <SidebarInset
      {...workspaceAreaProps("home", 1, gt`Home`)}
      role="main"
      className="h-dvh min-h-0 overflow-y-auto overscroll-y-none"
    >
      <Empty size="hero" className="flex-1">
        <div className="w-full max-w-sm py-12" onKeyDown={onKeyDown}>
          <EmptyHeader className="max-w-none">
            <EmptyTitle>{gt`Which project is this tab for?`}</EmptyTitle>
            <EmptyDescription>
              {choices.length > 0
                ? gt`Press Esc to go back.`
                : gt`Every project is already open in this window. Press Esc to go back.`}
            </EmptyDescription>
          </EmptyHeader>
          <div className="mt-6 flex flex-col gap-1.5">
            {choices.map((project, index) => (
              <Button
                key={project.projectKey}
                variant="outline"
                size="lg"
                className="justify-start"
                autoFocus={index === 0}
                onClick={() => choose(project.projectKey)}
              >
                <ProjectFavicon
                  project={project}
                  fallbackProjects={groupIconFallbacks(project.memberProjects, project)}
                  className="size-5"
                />
                <span className="truncate" dir={textDirection(project.displayName)}>
                  {project.displayName}
                </span>
              </Button>
            ))}
            <div className="mt-2 flex">
              <Button
                variant="ghost"
                size="sm"
                autoFocus={choices.length === 0}
                onClick={() => openCommandPalette({ open: "add-project" })}
              >
                <FolderPlusIcon className="size-4" />
                {gt`New project…`}
              </Button>
            </div>
          </div>
        </div>
      </Empty>
    </SidebarInset>
  );
}
