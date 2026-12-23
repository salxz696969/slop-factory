import { runAtomCommand } from "@t3tools/client-runtime/state/runtime";
import type { ScopedThreadRef } from "@t3tools/contracts";
import { resolveWorkspaceFilePath } from "@t3tools/shared/path";
import { getMessages, msg } from "gt-react";

import { stackedThreadToast, toastManager } from "./components/ui/toast";
import { useComposerDraftStore } from "./composerDraftStore";
import { resolveAndPersistPreferredEditor } from "./editorPreferences";
import { appAtomRegistry } from "./rpc/atomRegistry";
import { readProject, readThreadShell } from "./state/entities";
import { environmentServerConfigsAtom } from "./state/server";
import { shellEnvironment } from "./state/shell";

function threadFolder(ref: ScopedThreadRef): string | undefined {
  const thread = readThreadShell(ref) ?? useComposerDraftStore.getState().getDraftThreadByRef(ref);
  if (!thread) return undefined;
  if (thread.worktreePath) return thread.worktreePath;
  return thread.projectId
    ? readProject({ environmentId: ref.environmentId, projectId: thread.projectId })?.workspaceRoot
    : undefined;
}

/** Opens a file a chat names in the user's editor, for the hidden file viewer. */
export async function openFileInEditor(
  ref: ScopedThreadRef,
  path: string,
  line: number | undefined,
): Promise<void> {
  const projectRoot = threadFolder(ref);
  const target =
    projectRoot === undefined
      ? path
      : path === "."
        ? projectRoot
        : resolveWorkspaceFilePath(path, projectRoot);
  const editor = resolveAndPersistPreferredEditor(
    appAtomRegistry.get(environmentServerConfigsAtom).get(ref.environmentId)?.availableEditors ??
      [],
  );
  const result =
    editor === null
      ? null
      : await runAtomCommand(
          appAtomRegistry,
          shellEnvironment.openInEditor,
          {
            environmentId: ref.environmentId,
            input: {
              cwd: target,
              editor,
              position: line === undefined ? {} : { line },
              ...(projectRoot === undefined ? {} : { projectRoot }),
            },
          },
          { reportFailure: false },
        );
  if (result?._tag === "Success") return;
  const m = await getMessages();
  toastManager.add(
    stackedThreadToast({
      type: "error",
      title: m(msg("Could not open the file in your editor")),
      description: target,
    }),
  );
}
