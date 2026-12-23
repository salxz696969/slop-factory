import { createFileRoute, redirect, useLocation, useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { EnvironmentId } from "@t3tools/contracts";
import * as Schema from "effect/Schema";
import * as Option from "effect/Option";

import { NoProjectsHero } from "../components/NoProjectsHero";
import { WelcomePage } from "../components/onboarding/WelcomePage";
import { useNewThreadHandler } from "../hooks/useHandleNewThread";
import { useEnvironmentCatalogReady, useEnvironmentIdentities } from "../state/environments";

const decodeEnvironmentId = Schema.decodeOption(EnvironmentId);
const IMPORT_HASH = "projects:";

/** Slop Factory has no setup page. Only the project importer that Settings opens lives here. */
export const Route = createFileRoute("/welcome")({
  beforeLoad: ({ context, location }) => {
    const { authGateState } = context;
    if (authGateState.status !== "authenticated" && authGateState.status !== "hosted-static") {
      throw redirect({ to: "/pair", replace: true });
    }
    if (!location.hash.startsWith(IMPORT_HASH)) throw redirect({ to: "/", replace: true });
  },
  component: ImportProjectsRouteView,
});

function ImportProjectsRouteView() {
  const navigate = useNavigate();
  const hash = useLocation({ select: (location) => location.hash });
  const environmentId = Option.getOrUndefined(decodeEnvironmentId(hash.slice(IMPORT_HASH.length)));
  const environments = useEnvironmentIdentities();
  const isReady = useEnvironmentCatalogReady();
  // The root can remount this pending outlet after navigation; do not reopen the importer.
  const isWelcomeRoute = useLocation({ select: ({ pathname }) => /^\/welcome\/?$/.test(pathname) });
  const [dismissed, setDismissed] = useState(false);
  const openNewThread = useNewThreadHandler();
  // Trust the id only once the catalog has it.
  if (!isReady && environmentId !== undefined) return null;
  const known = environments.some((environment) => environment.environmentId === environmentId);
  if (environmentId === undefined || !known || !isWelcomeRoute || dismissed) {
    return <NoProjectsHero />;
  }
  return (
    <WelcomePage
      key={environmentId}
      environmentId={environmentId}
      reviewProjects
      onCancel={() => void navigate({ to: "/settings/projects", replace: true })}
      onDone={async (projectRef) => {
        setDismissed(true);
        if (projectRef !== undefined) {
          await openNewThread(projectRef, { replace: true }).catch(() =>
            navigate({ to: "/", replace: true }),
          );
          return;
        }
        await navigate({ to: "/", replace: true });
      }}
    />
  );
}
