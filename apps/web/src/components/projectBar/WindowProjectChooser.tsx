import { groupIconFallbacks } from "@t3tools/client-runtime/state/project-grouping";
import { useGT } from "gt-react";
import { FolderPlusIcon } from "lucide-react";

import { useAppWindowStore } from "../../appWindow";
import { openCommandPalette } from "../../commandPaletteBus";
import { workspaceAreaProps } from "../../lib/workspaceFocus";
import type { SidebarProjectSnapshot } from "../../sidebarProjectGrouping";
import { textDirection } from "../../textDirection";
import { useUiStateStore } from "../../uiStateStore";
import { ProjectFavicon } from "../ProjectFavicon";
import { Button } from "../ui/button";
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "../ui/empty";
import { SidebarInset } from "../ui/sidebar";

/** The first page of a new window: the project it is for. */
export function WindowProjectChooser({
  projects,
}: {
  readonly projects: readonly SidebarProjectSnapshot[];
}) {
  const gt = useGT();
  const choose = useUiStateStore((state) => state.setSidebarProjectScopeKeys);
  return (
    <SidebarInset
      {...workspaceAreaProps("home", 1, gt`Home`)}
      role="main"
      className="h-dvh min-h-0 overflow-y-auto overscroll-y-none"
    >
      <Empty size="hero" className="flex-1">
        <div className="w-full max-w-sm py-12">
          <EmptyHeader className="max-w-none">
            <EmptyTitle>{gt`Which project is this window for?`}</EmptyTitle>
            <EmptyDescription>
              {gt`You can add more projects later with the + at the top.`}
            </EmptyDescription>
          </EmptyHeader>
          <div className="mt-6 flex flex-col gap-1.5">
            {projects.map((project, index) => (
              <Button
                key={project.projectKey}
                variant="outline"
                size="lg"
                className="justify-start"
                autoFocus={index === 0}
                onClick={() => choose([project.projectKey])}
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
            <div className="mt-2 flex justify-between gap-2">
              <Button
                variant="ghost"
                size="sm"
                onClick={() => openCommandPalette({ open: "add-project" })}
              >
                <FolderPlusIcon className="size-4" />
                {gt`New project…`}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => useAppWindowStore.setState({ choosingProject: false })}
              >
                {gt`Show all projects`}
              </Button>
            </div>
          </div>
        </div>
      </Empty>
    </SidebarInset>
  );
}
