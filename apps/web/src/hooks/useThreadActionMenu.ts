import { thrownErrorMessage } from "@t3tools/client-runtime/errors";
import { scopeProjectRef } from "@t3tools/client-runtime/environment";
import {
  type AtomCommandResult,
  isAtomCommandInterrupted,
  settlePromise,
  squashAtomCommandFailure,
} from "@t3tools/client-runtime/state/runtime";
import {
  AuthOrchestrationOperateScope,
  type ScopedThreadRef,
  type ThreadId,
  type ContextMenuSource,
} from "@t3tools/contracts";
import { useRouter } from "@tanstack/react-router";
import { type M, useMessages, msg } from "gt-react";

import {
  buildThreadActionMenuItems,
  canMarkLatestRunUnread,
  isThreadTriageAction,
  threadActionRequiresOperate,
  type ThreadActionMenuId,
  type ThreadActionMenuState,
} from "../components/threadActionMenu.logic";
import { titleRegenerationToast } from "../components/threadTitleRegenerationToast";
import { stackedThreadToast, toastManager } from "../components/ui/toast";
import { copyThreadReference } from "../lib/copyThreadReference";
import { popOutThread } from "../threadPopoutActions";
import { closeThreadPopout, isThreadPoppedOut, threadPopoutsSupported } from "../threadPopoutStore";
import { buildThreadRouteParams } from "../threadRoutes";
import { threadChipCopyTarget } from "@t3tools/client-runtime/thread-reference";
import { canMoveThreadWorkspace, openThreadWorkspaceDialog } from "../state/threadWorkspace";
import { threadEnvironment } from "../state/threads";
import { threadTriagePermitted, useOrchestrationCommand } from "../state/use-orchestration-command";
import { readEnvironmentScope } from "../state/session";
import {
  readEnvironmentServerConfigLoaded,
  readProjects,
  readThreadShell,
} from "../state/entities";
import { usePrimaryEnvironmentId } from "../state/environments";
import { readLocalApi } from "../localApi";
import { configuredHostedAppUrl } from "../hostedPairing";
import {
  deriveLogicalProjectKeyFromSettings,
  derivePhysicalProjectKey,
  selectProjectGroupingSettings,
} from "@t3tools/client-runtime/state/project-grouping";
import { buildPhysicalToLogicalProjectKeyMap } from "../sidebarProjectGrouping";
import { threadRuntimeCanArchive } from "@t3tools/client-runtime/state/models";
import { useCopyToClipboard } from "./useCopyToClipboard";
import { useNewThreadHandler } from "./useHandleNewThread";
import { useClientSettings } from "./useSettings";
import { canTurnThreadIntoProject, useThreadActions } from "./useThreadActions";

function failureToast(title: string, error: unknown, m: M) {
  toastManager.add(
    stackedThreadToast({
      type: "error",
      title,
      description: thrownErrorMessage(error, m) ?? m(msg("An error occurred.")),
    }),
  );
}

export function useThreadActionMenu(input: {
  readonly threadRef: ScopedThreadRef | null;
  readonly projectCwd: string | null;
  /** Omitted where no inline title editor is rendered; the rename item is then disabled. */
  readonly onStartRename?: (() => void) | undefined;
  readonly onFind?: ((threadRef: ScopedThreadRef) => void) | undefined;
  /** Only where the menu belongs to the open thread, which is what the shortcuts act on. */
  readonly shortcutLabel?: ThreadActionMenuState["shortcutLabel"];
}) {
  const m = useMessages();
  const { threadRef, projectCwd, onStartRename, onFind, shortcutLabel } = input;
  const router = useRouter();
  const primaryEnvironmentId = usePrimaryEnvironmentId();
  const projectGroupingSettings = useClientSettings(selectProjectGroupingSettings);
  const {
    pinThread,
    confirmAndUnpinThread,
    archiveThread,
    deleteThread,
    markThreadUnread,
    setThreadDone,
    turnThreadIntoProject,
  } = useThreadActions();
  const regenerateThreadTitle = useOrchestrationCommand(threadEnvironment.regenerateTitle, {
    reportFailure: false,
  });
  const handleNewThread = useNewThreadHandler();
  const confirmThreadDelete = useClientSettings((s) => s.confirmThreadDelete);
  const confirmThreadArchive = useClientSettings((s) => s.confirmThreadArchive);
  const threadPopoutWindowsEnabled = useClientSettings((s) => s.threadPopoutWindowsEnabled);
  const { copyToClipboard: copyPathToClipboard } = useCopyToClipboard<{ path: string }>({
    onError: (error) => failureToast(m(msg("Failed to copy path")), error, m),
  });
  const { copyToClipboard: copyBranchToClipboard } = useCopyToClipboard<{ branch: string }>({
    target: {
      target: "branch name",
      unavailableMessage: msg("Clipboard API is unavailable while copying branch name."),
      failureMessage: msg("Failed to copy branch name to the clipboard."),
    },
    onError: (error) => failureToast(m(msg("Failed to copy branch")), error, m),
  });
  const { copyToClipboard: copyThreadIdToClipboard } = useCopyToClipboard<{ threadId: ThreadId }>({
    onError: (error) => failureToast(m(msg("Failed to copy thread ID")), error, m),
  });

  /** The thread's menu as of now, and a runner for its actions. Null until the thread loads. */
  const readMenu = (shortcutLabel?: ThreadActionMenuState["shortcutLabel"]) => {
    if (threadRef === null) return null;
    const thread = readThreadShell(threadRef);
    if (!thread) return null;
    const configLoaded = readEnvironmentServerConfigLoaded(threadRef.environmentId);
    const supports = {
      settlement: configLoaded,
      autoSettleOptOut: false,
      snooze: false,
      pinning: configLoaded,
      titleRegeneration: configLoaded,
    };
    const isRegeneratingTitle = thread.titleRegeneration != null;
    // The menu item the user reads decides the action, also when the pop-out closes meanwhile.
    const wasPoppedOut = isThreadPoppedOut(threadRef);
    const items = buildThreadActionMenuItems(
      {
        canOperate: readEnvironmentScope(threadRef.environmentId, AuthOrchestrationOperateScope),
        canTriage: threadTriagePermitted(threadRef.environmentId),
        canFind: onFind !== undefined,
        // With Labs off, an open window still offers its way back.
        canPopout: threadPopoutsSupported && (threadPopoutWindowsEnabled || wasPoppedOut),
        isPoppedOut: wasPoppedOut,
        canRename: onStartRename !== undefined,
        branch: thread.branch ?? null,
        isPinned: thread.pinnedAt != null,
        isSettled: configLoaded && thread.settledOverride === "settled",
        autoSettleEnabled: thread.autoSettleDisabledAt == null,
        isSnoozed: false,
        canSnoozeNow: false,
        isRegeneratingTitle,
        isRunning: !threadRuntimeCanArchive(thread.runtime),
        hasCompletedRun: canMarkLatestRunUnread(thread.latestRun, thread.source),
        supports,
        snoozePresets: [],
        canMoveWorkspace: canMoveThreadWorkspace(thread),
        canTurnIntoProject: canTurnThreadIntoProject(threadRef),
        ...(shortcutLabel ? { shortcutLabel } : {}),
      },
      m,
    );
    const run = async (action: ThreadActionMenuId) => {
      const api = readLocalApi();
      if (!api) return;
      if (
        threadActionRequiresOperate(action) &&
        !(isThreadTriageAction(action)
          ? threadTriagePermitted(threadRef.environmentId)
          : readEnvironmentScope(threadRef.environmentId, AuthOrchestrationOperateScope))
      ) {
        failureToast(
          m(msg("Thread action unavailable")),
          new Error(m(msg("This connection cannot change threads."))),
          m,
        );
        return;
      }
      const reportFailure = async (
        title: string,
        run: () => Promise<AtomCommandResult<unknown, unknown>>,
      ) => {
        const result = await run();
        if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
          failureToast(title, squashAtomCommandFailure(result), m);
        }
      };
      switch (action) {
        case "find":
          onFind?.(threadRef);
          return;
        case "popout":
          if (!wasPoppedOut) {
            popOutThread(threadRef, m);
            return;
          }
          closeThreadPopout(threadRef);
          // The thread comes into view in the main window. Chosen in the pop-out, its router
          // also brings that window to the front.
          void router.navigate({
            to: "/$environmentId/$threadId",
            params: buildThreadRouteParams(threadRef),
          });
          return;
        case "project-settings": {
          const projects = readProjects();
          const project = projects.find(
            (candidate) =>
              candidate.environmentId === thread.environmentId && candidate.id === thread.projectId,
          );
          if (!project) return;
          const logicalProjectKeyByPhysicalKey = buildPhysicalToLogicalProjectKeyMap({
            projects,
            settings: projectGroupingSettings,
            primaryEnvironmentId,
          });
          const projectKey =
            logicalProjectKeyByPhysicalKey.get(derivePhysicalProjectKey(project)) ??
            deriveLogicalProjectKeyFromSettings(project, projectGroupingSettings);
          void router.navigate({
            to: "/projects/$projectKey",
            params: { projectKey },
          });
          return;
        }
        case "new-thread-on-branch": {
          const result = await settlePromise(() =>
            handleNewThread(scopeProjectRef(threadRef.environmentId, thread.projectId), {
              branch: thread.branch,
              worktreePath: thread.worktreePath,
              envMode: thread.worktreePath ? "worktree" : "local",
              startFromOrigin: false,
            }),
          );
          if (result._tag === "Failure") {
            failureToast(m(msg("Could not create thread")), squashAtomCommandFailure(result), m);
          }
          return;
        }
        case "settle":
        case "unsettle":
          await setThreadDone(threadRef, action === "settle");
          return;
        case "pin":
          await reportFailure(m(msg("Failed to pin thread")), () => pinThread(threadRef));
          return;
        case "unpin": {
          await reportFailure(m(msg("Failed to unpin thread")), () =>
            confirmAndUnpinThread(threadRef),
          );
          return;
        }
        case "rename":
          onStartRename?.();
          return;
        case "regenerate-title": {
          if (isRegeneratingTitle) return;
          const toast = titleRegenerationToast(
            [
              await regenerateThreadTitle({
                environmentId: threadRef.environmentId,
                input: { threadId: threadRef.threadId },
              }),
            ],
            m,
          );
          if (toast) toastManager.add(toast);
          return;
        }
        case "mark-unread":
          markThreadUnread(threadRef);
          return;
        case "move-workspace":
          openThreadWorkspaceDialog(threadRef, "project");
          return;
        case "turn-into-project": {
          const result = await turnThreadIntoProject(threadRef);
          if (result._tag === "Success") {
            toastManager.add({
              type: "success",
              title: m(msg("Project created")),
              description: thread.title,
            });
          } else if (!isAtomCommandInterrupted(result)) {
            failureToast(
              m(msg("Could not turn thread into a project")),
              squashAtomCommandFailure(result),
              m,
            );
          }
          return;
        }
        case "copy-path": {
          const workspacePath = thread.worktreePath ?? projectCwd;
          if (!workspacePath) {
            toastManager.add(
              stackedThreadToast({
                type: "error",
                title: m(msg("Path unavailable")),
                description: m(msg("This thread does not have a workspace path to copy.")),
              }),
            );
            return;
          }
          copyPathToClipboard(workspacePath, { path: workspacePath });
          return;
        }
        case "copy-branch":
          if (thread.branch) {
            copyBranchToClipboard(thread.branch, { branch: thread.branch });
          }
          return;
        case "copy-thread":
          void copyThreadReference(
            threadChipCopyTarget(threadRef, thread.title, configuredHostedAppUrl(), m),
          );
          return;
        case "copy-thread-id":
          copyThreadIdToClipboard(thread.id, { threadId: thread.id });
          return;
        case "archive": {
          if (confirmThreadArchive) {
            const confirmed = await settlePromise(() =>
              api.dialogs.confirm(m(msg`Archive thread "${{ title: thread.title }}"?`)),
            );
            if (confirmed._tag === "Failure" || !confirmed.value) return;
          }
          let didArchive = false;
          const result = await archiveThread(threadRef, {
            onArchived: () => {
              didArchive = true;
            },
          });
          if (result._tag === "Failure" && !isAtomCommandInterrupted(result)) {
            failureToast(
              didArchive
                ? m(msg("Thread archived, but navigation failed"))
                : m(msg("Failed to archive thread")),
              squashAtomCommandFailure(result),
              m,
            );
          }
          return;
        }
        case "delete": {
          if (confirmThreadDelete) {
            const confirmed = await settlePromise(() =>
              api.dialogs.confirm(
                [
                  m(msg`Delete thread "${{ title: thread.title }}"?`),
                  m(msg("This permanently clears conversation history for this thread.")),
                ].join("\n"),
                { variant: "destructive" },
              ),
            );
            if (confirmed._tag === "Failure" || !confirmed.value) return;
          }
          const deleted = await deleteThread(threadRef);
          if (
            deleted._tag === "Failure" &&
            !isAtomCommandInterrupted(deleted) &&
            // A missing thread means cleanup failed after deletion; deleteThread already toasted that failure.
            readThreadShell(threadRef) !== null
          ) {
            failureToast(m(msg("Failed to delete thread")), squashAtomCommandFailure(deleted), m);
          }
          return;
        }
        default:
          return;
      }
    };
    return { items, run };
  };

  const openMenu = (position: { x: number; y: number }, source?: ContextMenuSource) => {
    void (async () => {
      const api = readLocalApi();
      if (!api || threadRef === null) return;
      const menu = readMenu(shortcutLabel);
      if (!menu) {
        failureToast(
          m(msg("Thread actions unavailable")),
          new Error(m(msg("This thread has not loaded yet."))),
          m,
        );
        return;
      }
      const clicked = await settlePromise(() => api.contextMenu.show(menu.items, position, source));
      if (clicked._tag === "Failure" || clicked.value === null) return;
      await menu.run(clicked.value);
    })();
  };

  const closeMenu = () => {
    void readLocalApi()?.contextMenu.close();
  };

  return { openMenu, closeMenu, readMenu };
}
