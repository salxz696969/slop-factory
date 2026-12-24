import {
  groupIconFallbacks,
  pickableProjectGroups,
  selectProjectGroupingSettings,
} from "@t3tools/client-runtime/state/project-grouping";
import { type EnvironmentId, ProjectIconColor } from "@t3tools/contracts";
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
  LaptopIcon,
  PlusIcon,
  SettingsIcon,
  Trash2Icon,
  XIcon,
} from "lucide-react";
import { lazy, Suspense, useEffect, useState } from "react";

import {
  closeNewTab,
  isNewTabShortcut,
  isNewWindowShortcut,
  openAppWindow,
  setProjectTabs,
  showProjectTab,
  useAppWindowStore,
} from "../../appWindow";
import { closeProjectTab, LAPTOP_TAB_KEY, resolveProjectTabShortcut } from "../../appWindow.logic";
import { openCommandPalette } from "../../commandPaletteBus";
import { isFeatureHidden } from "../../hiddenFeatures";
import { useLocalStorage } from "../../hooks/useLocalStorage";
import { useStableCallback } from "../../hooks/useStableCallback";
import { useProjectGroupUpdate } from "../../hooks/useProjectGroupUpdate";
import { useRemoveProject } from "../../hooks/useRemoveProject";
import { useScratchProject } from "../../hooks/useScratchProject";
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
import {
  useAllEnvironmentShellsBootstrapped,
  useProjects,
  useVisibleThreadShells,
} from "../../state/entities";
import { textDirection } from "../../textDirection";
import { useThreadSelectionStore } from "../../threadSelectionStore";
import { useUiStateStore } from "../../uiStateStore";
import { ProjectFavicon } from "../ProjectFavicon";
import {
  resolveEnvironmentIdentificationPillLabel,
  useEnvironmentStageLabel,
} from "../SidebarStageBackdrop";
import { resolveSidebarStatusGroupId } from "../sidebar/sidebarStatusGroups";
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

/** Text in a field keeps Ctrl+Left and Ctrl+Right for moving by word. */
function isInsideFilledField(target: EventTarget | null): boolean {
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) {
    return target.value !== "";
  }
  return (
    target instanceof HTMLElement && target.isContentEditable && target.innerText.trim() !== ""
  );
}

/** The strip along the top of the window: the laptop's tab, then one per project, in the colour of the open one. */
export function ProjectBar() {
  const gt = useGT();
  const navigate = useNavigate();
  const allGroups = useSidebarProjectGroups();
  const settings = useClientSettings(selectProjectGroupingSettings);
  const keys = useUiStateStore((state) => state.sidebarProjectScopeKeys);
  const [barColors, setBarColors] = useLocalStorage(
    PROJECT_BAR_COLORS_KEY,
    NO_PROJECT_BAR_COLORS,
    ProjectBarColors,
  );
  const stage = resolveEnvironmentIdentificationPillLabel(useEnvironmentStageLabel());
  const pickable = pickableProjectGroups(allGroups);
  const laptop = pickable.find((group) => group.projectKey === LAPTOP_TAB_KEY);
  const groups = pickable.filter((group) => group !== laptop);
  const { projectScopeKeys } = resolveSidebarProjectScope({ groups: allGroups, keys, settings });
  const openTabs = useAppWindowStore((state) => state.projectTabs);
  const threads = useVisibleThreadShells();
  const tabs = openTabs.flatMap((key) => groups.find((group) => group.projectKey === key) ?? []);
  const tabKeys = [LAPTOP_TAB_KEY, ...tabs.map((group) => group.projectKey)];
  const others = groups.filter((group) => !tabKeys.includes(group.projectKey));
  const bootstrapped = useAllEnvironmentShellsBootstrapped();
  const scopeKey = projectScopeKeys[0] ?? LAPTOP_TAB_KEY;
  // A tab whose project was removed elsewhere shows the laptop's threads.
  const activeKey = !bootstrapped || tabKeys.includes(scopeKey) ? scopeKey : LAPTOP_TAB_KEY;
  const choosingProject = useAppWindowStore((state) => state.choosingProject);
  // A new tab covers the active one until it has a project.
  const newTab = choosingProject && groups.length > 0;
  const shownKey = newTab ? null : activeKey;
  const main = tabs.find((group) => group.projectKey === shownKey);
  const waitingIn = (group: SidebarProjectSnapshot) =>
    threads.filter(
      (thread) =>
        thread.archivedAt === null &&
        thread.settledAt == null &&
        group.memberProjectRefs.some(
          (ref) => ref.environmentId === thread.environmentId && ref.projectId === thread.projectId,
        ) &&
        resolveSidebarStatusGroupId(thread) === "input",
    ).length;
  const waitingCounts = tabs.map(waitingIn);
  const laptopWaiting = laptop ? waitingIn(laptop) : 0;
  const waitingThreads = waitingCounts.reduce((total, count) => total + count, laptopWaiting);
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- publishes the count to the window title, which is written outside React
  useEffect(() => useAppWindowStore.setState({ waitingThreads }), [waitingThreads]);

  const { scratchEnvironmentId, openScratchProject } = useScratchProject();
  const laptopToCreate = bootstrapped && !laptop ? scratchEnvironmentId(null) : null;
  const createLaptop = useStableCallback((environmentId: EnvironmentId) =>
    openScratchProject(environmentId, gt`Could not open My laptop`),
  );
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- the laptop tab is always open, so the server makes its project once, when it has none
  useEffect(() => {
    if (laptopToCreate !== null) void createLaptop(laptopToCreate);
  }, [createLaptop, laptopToCreate]);

  const show = (key: string) => {
    // A selection can hold threads of the project that leaves the screen.
    useThreadSelectionStore.getState().clearSelection();
    void navigate({ to: showProjectTab(key) });
  };
  const chooseProject = () => {
    useAppWindowStore.setState({ choosingProject: true });
    void navigate({ to: "/" });
  };
  const openNewTab = useStableCallback(() => {
    if (groups.length > 0) chooseProject();
    else openCommandPalette({ open: "add-project" });
  });
  const close = (key: string) => {
    const next = closeProjectTab({ tabs: tabKeys, activeKey, key });
    setProjectTabs(next.tabs);
    if (next.activeKey === activeKey) return;
    const nextKey = next.activeKey ?? LAPTOP_TAB_KEY;
    if (!newTab) {
      show(nextKey);
      return;
    }
    useUiStateStore.getState().setSidebarProjectScopeKeys([nextKey]);
    chooseProject();
  };
  const step = useStableCallback((direction: 1 | -1): boolean => {
    if (tabKeys.length === 1 && shownKey !== null) return false;
    const from = shownKey === null ? (direction === 1 ? -1 : 0) : tabKeys.indexOf(shownKey);
    show(tabKeys[(from + direction + tabKeys.length) % tabKeys.length]!);
    return true;
  });

  const colorOf = (group: SidebarProjectSnapshot) =>
    groupIconColor(group.projectIcon ?? undefined) ??
    barColors[group.projectKey] ??
    deriveProjectIdentity(group.displayName).color;

  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- window keydown listener for the new window, new tab and project tab shortcuts
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      if (event.target instanceof Element && event.target.closest("[data-keybinding-capture]")) {
        return;
      }
      if (isNewWindowShortcut(event)) {
        if (!event.repeat) openAppWindow();
      } else if (isNewTabShortcut(event)) {
        if (!event.repeat) openNewTab();
      } else {
        const direction = resolveProjectTabShortcut(event);
        if (direction === null || isInsideFilledField(event.target) || !step(direction)) return;
      }
      event.preventDefault();
      event.stopPropagation();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [openNewTab, step]);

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
        <LaptopTab
          active={shownKey === LAPTOP_TAB_KEY}
          waiting={laptopWaiting}
          onShow={() => show(LAPTOP_TAB_KEY)}
        />
        {tabs.map((group, index) => (
          <ProjectTab
            key={group.projectKey}
            group={group}
            color={colorOf(group)}
            active={group.projectKey === shownKey}
            waiting={waitingCounts[index] ?? 0}
            alone={tabs.length === 1}
            onPickBarColor={(color) =>
              setBarColors((colors) => ({ ...colors, [group.projectKey]: color }))
            }
            onShow={() => show(group.projectKey)}
            onClose={() => close(group.projectKey)}
            onCloseOthers={() => setProjectTabs([group.projectKey])}
          />
        ))}
        {newTab ? (
          <div className="flex min-w-0 items-center rounded-lg bg-background/60">
            <Button
              variant="ghost"
              size="sm"
              className="min-w-0"
              aria-current="true"
              onClick={chooseProject}
            >
              <span className="truncate font-semibold">{gt`New tab`}</span>
            </Button>
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label={gt`Close new tab`}
              onClick={() => void navigate({ to: closeNewTab() })}
            >
              <XIcon className="size-3.5 opacity-60" />
            </Button>
          </div>
        ) : null}
        <AddProjectMenu projects={others} onAdd={show} />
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

/** Threads here belong to no project and can work on anything on the computer. */
function LaptopTab({
  active,
  waiting,
  onShow,
}: {
  readonly active: boolean;
  readonly waiting: number;
  readonly onShow: () => void;
}) {
  const gt = useGT();
  return (
    <div
      className={cn(
        "flex shrink-0 items-center rounded-lg",
        active ? "bg-background/60" : "opacity-75 hover:opacity-100",
      )}
    >
      <Button
        variant="ghost"
        size="sm"
        aria-current={active ? "true" : undefined}
        title={gt`Threads that can work on anything on this laptop`}
        onClick={onShow}
      >
        <LaptopIcon className="size-4" />
        <span className="font-semibold">{gt`My laptop`}</span>
        {waiting > 0 ? (
          <Badge size="sm" variant="warning" aria-label={gt`${{ waiting }} need your input`}>
            {waiting}
          </Badge>
        ) : null}
      </Button>
    </div>
  );
}

function ProjectTab({
  group,
  color,
  active,
  waiting,
  alone,
  onPickBarColor,
  onShow,
  onClose,
  onCloseOthers,
}: {
  readonly group: SidebarProjectSnapshot;
  readonly color: ProjectIconColor;
  readonly active: boolean;
  /** Threads of this project that need the user. */
  readonly waiting: number;
  readonly alone: boolean;
  readonly onPickBarColor: (color: ProjectIconColor) => void;
  readonly onShow: () => void;
  readonly onClose: () => void;
  readonly onCloseOthers: () => void;
}) {
  const gt = useGT();
  const m = useMessages();
  const navigate = useNavigate();
  const projects = useProjects();
  const settings = useClientSettings(selectProjectGroupingSettings);
  const { updateProjectGroup } = useProjectGroupUpdate();
  const removeProject = useRemoveProject({
    group,
    allMembers: group.memberProjects,
    hasOtherMembers: false,
  });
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
    <div
      className={cn(
        "flex min-w-0 items-center rounded-lg",
        active ? "bg-background/60" : "opacity-75 hover:opacity-100",
      )}
      onAuxClick={(event) => {
        if (event.button === 1) onClose();
      }}
    >
      <Button
        variant="ghost"
        size="sm"
        className="min-w-0"
        aria-current={active ? "true" : undefined}
        title={gt`Ctrl+← and Ctrl+→ switch projects`}
        onClick={onShow}
      >
        <ProjectIcon group={group} className="size-5" />
        <span className="truncate font-semibold" dir={textDirection(group.displayName)}>
          {group.displayName}
        </span>
        {waiting > 0 ? (
          <Badge size="sm" variant="warning" aria-label={gt`${{ waiting }} need your input`}>
            {waiting}
          </Badge>
        ) : null}
      </Button>
      <Menu>
        <MenuTrigger
          render={
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label={gt`Options for ${{ project: group.displayName }}`}
            />
          }
        >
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
          {isFeatureHidden("settingsPages") ? (
            <MenuItem
              variant="destructive"
              onClick={() =>
                void removeProject().then((removed) => {
                  if (removed) onClose();
                })
              }
            >
              <Trash2Icon />
              {gt`Remove project`}
            </MenuItem>
          ) : (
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
          )}
          <MenuSeparator />
          <MenuItem onClick={onClose}>
            <XIcon />
            {gt`Close tab`}
          </MenuItem>
          {alone ? null : (
            <MenuItem
              onClick={() => {
                onCloseOthers();
                onShow();
              }}
            >
              <FolderIcon />
              {gt`Close other tabs`}
            </MenuItem>
          )}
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
    </div>
  );
}

function AddProjectMenu({
  projects,
  onAdd,
}: {
  readonly projects: readonly SidebarProjectSnapshot[];
  readonly onAdd: (projectKey: string) => void;
}) {
  const gt = useGT();
  return (
    <Menu>
      <MenuTrigger
        render={
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={gt`Add a project to this window`}
            title={gt`Add a project to this window (Ctrl+T)`}
          />
        }
      >
        <PlusIcon className="size-4" />
      </MenuTrigger>
      <MenuPopup align="start" className="w-64">
        {projects.length > 0 ? (
          <>
            <MenuGroup>
              <MenuGroupLabel>{gt`Open a project in this window`}</MenuGroupLabel>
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
