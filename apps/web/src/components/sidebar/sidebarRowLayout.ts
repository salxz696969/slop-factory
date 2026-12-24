import {
  resolveSidebarRowLayout,
  type SidebarRowToken,
} from "@t3tools/client-runtime/thread-row-layout";

export * from "@t3tools/client-runtime/thread-row-layout";

/** The title, then the account and time. Each tab holds one project, so rows leave its name out. */
export const STATUS_GROUP_ROW_DEFAULTS: NonNullable<Parameters<typeof resolveSidebarRowLayout>[1]> =
  {
    top: ["title"],
    middle: [],
    bottom: ["agents", "time", "spacer", "subagents", "terminals", "issues", "pullRequest"],
    hidden: ["projectIcon", "projectName", "environment", "branch"],
    keep: ["bottom"],
  };

const SHARED_TEXT_CLASS_NAME = "min-w-0 max-w-max basis-0 grow-[100]";

/**
 * Text items split a crowded line evenly and give back what they don't need, so a short branch
 * keeps its full width beside a long project name. Spacers get only what the text leaves over.
 */
export function sidebarRowItemFlexClassName(token: SidebarRowToken, titleStretches: boolean) {
  switch (token.id) {
    case "spacer":
      return "min-w-0 flex-1";
    case "title":
      // A crowded line still leaves the title a few characters.
      return titleStretches
        ? "min-w-12 basis-0 grow-[100]"
        : "min-w-12 max-w-max basis-0 grow-[100]";
    case "projectName":
      return SHARED_TEXT_CLASS_NAME;
    case "branch":
    case "environment":
      return token.form === "compact" ? "shrink-0" : SHARED_TEXT_CLASS_NAME;
    default:
      return "shrink-0";
  }
}
