import {
  groupIconFallbacks,
  pickableProjectGroups,
  selectProjectGroupingSettings,
} from "@t3tools/client-runtime/state/project-grouping";
import { ProjectIconColor } from "@t3tools/contracts";
import { useNavigate } from "@tanstack/react-router";
import * as Schema from "effect/Schema";
import { useGT, useMessages } from "gt-react";
import {
  AppWindowIcon,
  CheckIcon,
  ChevronDownIcon,
  FolderIcon,
  FolderPlusIcon,
  ImageIcon,
  PlusIcon,
  SettingsIcon,
  XIcon,
} from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";

import { isNewWindowShortcut, openAppWindow } from "../../appWindow";
import { openCommandPalette } from "../../commandPaletteBus";
import { useLocalStorage } from "../../hooks/useLocalStorage";
import { useProjectGroupUpdate } from "../../hooks/useProjectGroupUpdate";
import { useClientSettings } from "../../hooks/useSettings";
import { useSidebarProjectGroups } from "../../hooks/useSidebarProjectGroups";
import { cn } from "../../lib/utils";
import {
  groupIconColor,
  PROJECT_ICON_COLORS,
  projectIconColorClassName,
} from "../../projectIconColors";
import { deriveProjectIdentity } from "../../projectIdentity";
import {
  getSidebarProjectSettingsKey,
  resolveSidebarProjectScope,
  type SidebarProjectSnapshot,
} from "../../sidebarProjectGrouping";
import { useProjects } from "../../state/entities";
import { textDirection } from "../../textDirection";
import { useThreadSelectionStore } from "../../threadSelectionStore";
import { useUiStateStore } from "../../uiStateStore";
import { ProjectFavicon } from "../ProjectFavicon";
import {
  resolveEnvironmentIdentificationPillLabel,
  useEnvironmentStageLabel,
} from "../SidebarStageBackdrop";
import { Badge } from "../ui/badge";
import { Button } from "../ui/button";
import {
  Menu,
  MenuGroup,
  MenuGroupLabel,
  MenuItem,
  MenuItemLabel,
  MenuPopup,
  MenuSeparator,
  MenuShortcut,
  MenuTrigger,
} from "../ui/menu";

const ProjectIconPickerDialog = lazy(() =>
  import("../settings/ProjectIconPickerDialog").then((module) => ({
    default: module.ProjectIconPickerDialog,
  })),
);

const PROJECT_BAR_COLORS_KEY = "t3code:project-bar-colors:v1";
const ProjectBarColors = Schema.Record(Schema.String, ProjectIconColor);
type ProjectBarColors = typeof ProjectBarColors.Type;
const NO_PROJECT_BAR_COLORS: ProjectBarColors = {};

function setWindowProjects(keys: readonly string[]) {
  // A selection can hold threads of a project that is about to leave the window.
  useThreadSelectionStore.getState().clearSelection();
  useUiStateStore.getState().setSidebarProjectScopeKeys(keys);
}

/** The strip along the top of the window, in the colour of the project the window is for. */
export function ProjectBar() {
  const gt = useGT();
  const allGroups = useSidebarProjectGroups();
  const settings = useClientSettings(selectProjectGroupingSettings);
  const keys = useUiStateStore((state) => state.sidebarProjectScopeKeys);
  const [barColors, setBarColors] = useLocalStorage(
    PROJECT_BAR_COLORS_KEY,
    NO_PROJECT_BAR_COLORS,
    ProjectBarColors,
  );
  const stage = resolveEnvironmentIdentificationPillLabel(useEnvironmentStageLabel());
  const groups = pickableProjectGroups(allGroups);
  const { projectScopeKeys } = resolveSidebarProjectScope({ groups: allGroups, keys, settings });
  const chosen = projectScopeKeys.flatMap(
    (key) => groups.find((group) => group.projectKey === key) ?? [],
  );
  const shown = chosen.length === 0 && groups.length === 1 ? groups : chosen;
  const shownKeys = shown.map((group) => group.projectKey);
  const others = groups.filter((group) => !shownKeys.includes(group.projectKey));
  const main = shown[0];
  const colorOf = (group: SidebarProjectSnapshot) =>
    groupIconColor(group.projectIcon ?? undefined) ??
    barColors[group.projectKey] ??
    deriveProjectIdentity(group.displayName).color;

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- window keydown listener that opens another window on its shortcut
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat || !isNewWindowShortcut(event)) return;
      if (event.target instanceof Element && event.target.closest("[data-keybinding-capture]")) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      openAppWindow();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, []);

  return (
    <header
      aria-label={gt`Projects in this window`}
      className={cn(
        "fixed inset-x-0 top-0 z-20 hidden h-(--app-top-bar-height) items-center border-b border-border bg-sidebar ps-(--app-top-bar-start) pe-3 md:flex",
        main && projectIconColorClassName(colorOf(main)),
      )}
      style={
        main && {
          backgroundColor: "color-mix(in srgb, currentColor 24%, var(--background))",
          borderColor: "color-mix(in srgb, currentColor 45%, var(--background))",
        }
      }
    >
      <div className="flex min-w-0 flex-1 items-center gap-1 text-foreground">
        {shown.map((group) => (
          <ProjectMenu
            key={group.projectKey}
            group={group}
            color={colorOf(group)}
            onPickBarColor={(color) =>
              setBarColors((colors) => ({ ...colors, [group.projectKey]: color }))
            }
            alone={shown.length === 1}
            onKeepOnly={() => setWindowProjects([group.projectKey])}
            onRemove={() =>
              setWindowProjects(shownKeys.filter((shownKey) => shownKey !== group.projectKey))
            }
          />
        ))}
        <AddProjectMenu
          empty={shown.length === 0}
          projects={others}
          onAdd={(key) => setWindowProjects([...shownKeys, key])}
        />
      </div>
      {stage ? (
        <Badge size="sm" variant="secondary">
          {stage}
        </Badge>
      ) : null}
    </header>
  );
}

function ProjectIcon({
  group,
  className,
}: {
  readonly group: SidebarProjectSnapshot;
  readonly className: string;
}) {
  return (
    <ProjectFavicon
      project={group}
      fallbackProjects={groupIconFallbacks(group.memberProjects, group)}
      className={className}
    />
  );
}

function ProjectMenu({
  group,
  color,
  onPickBarColor,
  alone,
  onKeepOnly,
  onRemove,
}: {
  readonly group: SidebarProjectSnapshot;
  readonly color: ProjectIconColor;
  readonly onPickBarColor: (color: ProjectIconColor) => void;
  readonly alone: boolean;
  readonly onKeepOnly: () => void;
  readonly onRemove: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const navigate = useNavigate();
  const projects = useProjects();
  const settings = useClientSettings(selectProjectGroupingSettings);
  const { updateProjectGroup } = useProjectGroupUpdate();
  const [pickingIcon, setPickingIcon] = useState(false);
  const icon = group.projectIcon ?? null;
  const saveIcon = (projectIcon: NonNullable<typeof icon>, faviconPath?: null) =>
    void updateProjectGroup(
      group.memberProjects,
      { projectIcon, ...(faviconPath === undefined ? {} : { faviconPath }) },
      gt`Failed to update project icon`,
    );
  // Pictures and emoji have no colour of their own, so the bar remembers one for them.
  const pickColor = (next: ProjectIconColor) =>
    icon === null || icon.kind === "emoji"
      ? onPickBarColor(next)
      : saveIcon({ ...icon, color: next });

  return (
    <>
      <Menu>
        <MenuTrigger render={<Button variant="ghost" size="sm" className="min-w-0" />}>
          <ProjectIcon group={group} className="size-5" />
          <span className="truncate font-semibold" dir={textDirection(group.displayName)}>
            {group.displayName}
          </span>
          <ChevronDownIcon className="size-3.5 opacity-60" />
        </MenuTrigger>
        <MenuPopup align="start" className="w-64">
          <MenuGroup>
            <MenuGroupLabel>{gt`Colour`}</MenuGroupLabel>
            <div className="flex flex-wrap px-1 pb-1">
              {PROJECT_ICON_COLORS.map((option) => (
                <MenuItem
                  key={option.value}
                  aria-label={m(option.label)}
                  closeOnClick={false}
                  onClick={() => pickColor(option.value)}
                >
                  <span
                    className={cn(
                      "grid size-4.5 place-items-center rounded-full text-white",
                      option.swatchClassName,
                    )}
                  >
                    {option.value === color ? (
                      <CheckIcon className="size-3" strokeWidth={4} />
                    ) : null}
                  </span>
                </MenuItem>
              ))}
            </div>
          </MenuGroup>
          <MenuItem onClick={() => setPickingIcon(true)}>
            <ImageIcon />
            {gt`Choose an icon…`}
          </MenuItem>
          <MenuSeparator />
          <MenuItem onClick={() => openAppWindow([group.projectKey])}>
            <AppWindowIcon />
            {gt`Open in a new window`}
          </MenuItem>
          {alone ? null : (
            <>
              <MenuItem onClick={onKeepOnly}>
                <FolderIcon />
                {gt`Show only this project`}
              </MenuItem>
              <MenuItem onClick={onRemove}>
                <XIcon />
                {gt`Remove from this window`}
              </MenuItem>
            </>
          )}
          <MenuItem
            onClick={() =>
              void navigate({
                to: "/projects/$projectKey",
                params: { projectKey: getSidebarProjectSettingsKey(group, settings, projects) },
              })
            }
          >
            <SettingsIcon />
            {gt`Project settings`}
          </MenuItem>
        </MenuPopup>
      </Menu>
      {pickingIcon ? (
        <Suspense fallback={null}>
          <ProjectIconPickerDialog
            current={icon}
            projectName={group.title}
            open
            onOpenChange={setPickingIcon}
            onSelect={(next) => saveIcon(next, null)}
          />
        </Suspense>
      ) : null}
    </>
  );
}

function AddProjectMenu({
  empty,
  projects,
  onAdd,
}: {
  readonly empty: boolean;
  readonly projects: readonly SidebarProjectSnapshot[];
  readonly onAdd: (projectKey: string) => void;
}) {
  const gt = useGT();
  return (
    <Menu>
      <MenuTrigger
        render={
          empty ? (
            <Button variant="ghost" size="sm" />
          ) : (
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={gt`Add a project to this window`}
              title={gt`Add a project to this window`}
            />
          )
        }
      >
        {empty ? (
          <>
            <FolderIcon className="size-4" />
            {gt`All projects`}
            <ChevronDownIcon className="size-3.5 opacity-60" />
          </>
        ) : (
          <PlusIcon className="size-4" />
        )}
      </MenuTrigger>
      <MenuPopup align="start" className="w-64">
        {projects.length > 0 ? (
          <>
            <MenuGroup>
              <MenuGroupLabel>
                {empty ? gt`Show one project` : gt`Add a project to this window`}
              </MenuGroupLabel>
              {projects.map((group) => (
                <MenuItem key={group.projectKey} onClick={() => onAdd(group.projectKey)}>
                  <ProjectIcon group={group} className="size-4" />
                  <MenuItemLabel dir={textDirection(group.displayName)}>
                    {group.displayName}
                  </MenuItemLabel>
                </MenuItem>
              ))}
            </MenuGroup>
            <MenuSeparator />
          </>
        ) : null}
        <MenuItem onClick={() => openCommandPalette({ open: "add-project" })}>
          <FolderPlusIcon />
          {gt`New project…`}
        </MenuItem>
        <MenuItem onClick={() => openAppWindow()}>
          <AppWindowIcon />
          {gt`New window`}
          <MenuShortcut>Ctrl+Shift+N</MenuShortcut>
        </MenuItem>
      </MenuPopup>
    </Menu>
  );
}
