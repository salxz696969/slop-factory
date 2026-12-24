import { scopeThreadRef } from "@t3tools/client-runtime/environment";
import type { ScopedThreadRef } from "@t3tools/contracts";

import { useComposerDraftStore } from "../../composerDraftStore";
import type { ThreadRouteTarget } from "../../threadRoutes";

/** The thread a route shows, including one whose first message is not sent yet. */
export function threadRefOfRoute(target: ThreadRouteTarget | null): ScopedThreadRef | null {
  if (target === null) return null;
  if (target.kind === "server") return target.threadRef;
  const session = useComposerDraftStore.getState().getDraftSession(target.draftId);
  if (!session || session.promotedTo) return null;
  return scopeThreadRef(session.environmentId, session.threadId);
}
