import { msg } from "gt-i18n";
import type { M } from "gt-i18n";

import type { EnvironmentProject } from "./models.ts";

/** The title the server gives a new scratch project. Clients show it as "My laptop". */
export const SCRATCH_PROJECT_TITLE = "No project";

/**
 * A scratch project still named by the server shows "My laptop" in the viewer's language.
 * Null for other projects and for a scratch project the user renamed, which keeps its name.
 */
export function scratchProjectDefaultLabel(
  project: Pick<EnvironmentProject, "isScratch" | "hasCustomTitle" | "title">,
  resolve: M,
): string | null {
  if (project.isScratch !== true) return null;
  return project.hasCustomTitle !== true || project.title === SCRATCH_PROJECT_TITLE
    ? resolve(msg("My laptop"))
    : null;
}
