import { scopedThreadKey, scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { EnvironmentThreadShell } from "@t3tools/client-runtime/state/models";
import { threadGroups } from "@t3tools/client-runtime/state/thread-groups";
import * as Schema from "effect/Schema";
import { useLocalStorage } from "../../hooks/useLocalStorage";
import type { ThreadGroup } from "@t3tools/contracts";
import { type SidebarSection } from "../Sidebar.logic";

type Thread = EnvironmentThreadShell;
interface Outline {
  readonly id: string;
  readonly group: ThreadGroup;
  readonly members: readonly Thread[];
  /** The Settled page lists only some of the group's loaded settled threads. */
  readonly partial: boolean;
  readonly section: SidebarSection;
  readonly active: boolean;
  readonly collapsed: boolean;
  readonly sharedWakeAt: string | null;
}

/** The group of a heading's row id. Undefined for a thread row. */
export const outlineGroupId = (rowId: string) => /^group:[a-z]+:(.+)$/.exec(rowId)?.[1];
/** The section a heading's row id lists in. */
export const outlineSection = (rowId: string) => /^group:([a-z]+):/.exec(rowId)?.[1];

// Snoozed and Settled hold threads set aside, so their groups start collapsed.
const startsCollapsed = (section: SidebarSection) => section === "snoozed" || section === "settled";

// A saved key is a group toggled away from how its section starts. Pinned and Active cannot
// list the same group together, so sharing the bare group id preserves the state across
// pin/unpin and keeps existing saved entries working. Parked shelves keep section-scoped keys
// so toggling there never collapses or expands the same group above the viewport.
function collapseKey(section: SidebarSection, groupId: string) {
  return startsCollapsed(section) ? `${section}:${groupId}` : groupId;
}

// One outline for each group in each section. `toggled` holds collapse keys.
function sidebarOutlines(
  sections: ReadonlyArray<readonly [SidebarSection, readonly Thread[]]>,
  toggled: ReadonlySet<string>,
  activeKey: string | null,
  settledThreads: readonly Thread[],
  loadedThreads: readonly Thread[],
) {
  const result = new Map<string, Outline>();
  const settledGroups = threadGroups(settledThreads);
  // A group's icon lives on its members; the first that has one shows in every section.
  const groupIcons = new Map<string, NonNullable<ThreadGroup["icon"]>>();
  for (const thread of loadedThreads) {
    if (thread.group?.icon && !groupIcons.has(thread.group.id))
      groupIcons.set(thread.group.id, thread.group.icon);
  }
  for (const [section, threads] of sections) {
    for (const [groupId, members] of threadGroups(threads)) {
      const keys = members.map((t) => scopedThreadKey(scopeThreadRef(t.environmentId, t.id)));
      const id = `group:${section}:${groupId}`;
      const group = members[0]!.group!;
      const icon = groupIcons.get(groupId);
      const outline = {
        id,
        group: icon ? { ...group, icon } : group,
        section,
        members,
        partial:
          section === "settled" && (settledGroups.get(groupId)?.length ?? 0) > members.length,
        active: activeKey !== null && keys.includes(activeKey),
        collapsed: toggled.has(collapseKey(section, groupId)) !== startsCollapsed(section),
        sharedWakeAt:
          section === "snoozed" && members.every((t) => t.snoozedUntil === members[0]!.snoozedUntil)
            ? (members[0]!.snoozedUntil ?? null)
            : null,
      };
      for (const key of keys) result.set(key, outline);
    }
  }
  return result;
}

const COLLAPSED_GROUPS_KEY = "t3code:sidebar:collapsed-groups";
const CollapsedGroupIds = Schema.Array(Schema.String);
const MAX_COLLAPSED_GROUPS = 200;
const NO_COLLAPSED_GROUPS: ReadonlyArray<string> = [];

/**
 * The sidebar's group outlines and the collapse state they depend on. This is a hook so that
 * its maps are frozen for the sidebar: a map built in the sidebar's render and read on both
 * sides of a hook call stops the compiler from caching the drag callbacks.
 */
export function useSidebarOutlines(input: {
  readonly sections: ReadonlyArray<readonly [SidebarSection, readonly Thread[]]>;
  readonly routeKey: string | null;
  /** Every thread key the sections list, in order. */
  readonly threadKeys: readonly string[];
  /** Every loaded settled thread, to tell a group the Settled page shows in part. */
  readonly settledThreads: readonly Thread[];
  /** Every loaded thread, so a heading finds its group's icon in a closed section. */
  readonly loadedThreads: readonly Thread[];
}) {
  const { routeKey, threadKeys } = input;
  const [stored, setStored] = useLocalStorage(
    COLLAPSED_GROUPS_KEY,
    NO_COLLAPSED_GROUPS,
    CollapsedGroupIds,
  );
  const toggleGroup = (section: SidebarSection, groupId: string) => {
    const key = collapseKey(section, groupId);
    // The list can hide a group's threads, so ids it does not show stay saved. The cap bounds storage.
    setStored((ids) =>
      ids.includes(key)
        ? ids.filter((id) => id !== key)
        : [...ids, key].slice(-MAX_COLLAPSED_GROUPS),
    );
  };
  const outlines = sidebarOutlines(
    input.sections,
    new Set(stored),
    routeKey,
    input.settledThreads,
    input.loadedThreads,
  );
  return {
    /** By thread key. */
    outlines,
    /** By heading row id. */
    groupOutlines: new Map([...outlines.values()].map((outline) => [outline.id, outline])),
    /** By group id. A group with rows in two sections has two outlines; either names it. */
    groupOutlinesByGroup: new Map(
      [...outlines.values()].map((outline) => [outline.group.id, outline]),
    ),
    toggleGroup,
    // A collapsed group still shows the open thread's row, so settling it finds the thread after it.
    orderedThreadKeys: threadKeys.filter(
      (key) => key === routeKey || !outlines.get(key)?.collapsed,
    ),
  };
}
