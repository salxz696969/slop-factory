import { scopedProjectKey } from "@t3tools/client-runtime/environment";
import { useEffect } from "react";

import { useComposerDraftStore } from "../composerDraftStore";
import {
  LAST_USED_PROJECT_STORAGE_KEY,
  lastUsedProjectKeySchema,
  readLastUsedProjectKey,
} from "../hooks/useHandleNewThread";
import { writeLocalStorageValue } from "../hooks/useLocalStorage";
import { useThreadRouteTarget } from "../hooks/useThreadRouteTarget";
import { useThreadWorkspace } from "../state/entities";

/** Remembers the open thread's project, which new threads start in. */
export function LastUsedProjectMemory() {
  const route = useThreadRouteTarget();
  const routeThreadRef = route?.kind === "server" ? route.threadRef : null;
  const workspace = useThreadWorkspace(routeThreadRef);
  const draftProjectKey = useComposerDraftStore((store) => {
    const draft = route
      ? store.getDraftThread(route.kind === "server" ? route.threadRef : route.draftId)
      : null;
    return draft ? scopedProjectKey(draft) : null;
  });
  const projectKey =
    routeThreadRef && workspace
      ? scopedProjectKey({
          environmentId: routeThreadRef.environmentId,
          projectId: workspace.projectId,
        })
      : draftProjectKey;
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- Persist route changes without overwriting project choices from other tabs.
  useEffect(() => {
    if (projectKey && projectKey !== readLastUsedProjectKey()) {
      writeLocalStorageValue(
        LAST_USED_PROJECT_STORAGE_KEY,
        projectKey,
        null,
        lastUsedProjectKeySchema,
      );
    }
  }, [projectKey]);

  return null;
}
