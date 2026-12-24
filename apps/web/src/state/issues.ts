import { createIssueEnvironmentAtoms } from "@t3tools/client-runtime/state/issues";
import { useAtomValue } from "@effect/atom-react";
import type { EnvironmentId, IssueState, ThreadIssueLink } from "@t3tools/contracts";
import { Atom } from "effect/reactivity";

import { connectionAtomRuntime } from "../connection/runtime";
import { environmentPresentations } from "./presentation";
import { useEnvironmentQueryData } from "./query";

export const issueEnvironment = createIssueEnvironmentAtoms(connectionAtomRuntime);

function useLinkedIssueReadMode(environmentId: EnvironmentId, enabled: boolean) {
  return useAtomValue(environmentPresentations.serverConfigsAtom, (configs) => {
    if (!enabled) return null;
    const capabilities = configs.get(environmentId)?.environment.capabilities;
    if (capabilities?.issues !== true) return null;
    return capabilities.gitLabIssueSummaries === true ? "summary" : "detail";
  });
}

export function useLinkedIssueDetail(
  environmentId: EnvironmentId,
  link: ThreadIssueLink | undefined,
  mountScope?: "sidebar" | "thread-details" | "linked-items" | "sidebar-tooltip",
) {
  const mode = useLinkedIssueReadMode(environmentId, link !== undefined);
  return useEnvironmentQueryData(
    link && mode ? issueEnvironment.linked(environmentId, link, mode, mountScope) : null,
  );
}

const emptySidebarIssueState = Atom.make<IssueState | null>(null);

export function useSidebarLinkedIssueState(
  environmentId: EnvironmentId,
  links: ReadonlyArray<ThreadIssueLink> | undefined,
) {
  const mode = useLinkedIssueReadMode(environmentId, Boolean(links?.length));
  const aggregate =
    links?.length && mode
      ? issueEnvironment.sidebarState(environmentId, links, mode)
      : emptySidebarIssueState;
  return useAtomValue(aggregate);
}
