export type HideableFeature =
  | "browser"
  | "devices"
  | "diagnostics"
  | "diff"
  | "files"
  | "issues"
  | "labs"
  | "language"
  | "otherComputers"
  | "projectFolders"
  | "pullRequests"
  | "reviewGuides"
  | "subagents"
  | "terminal"
  | "workflows";

const hidden = new Set<HideableFeature>();

/** Takes features off the screens. The server keeps them, and nothing is hidden until this runs. */
export function hideFeatures(features: ReadonlyArray<HideableFeature>): void {
  for (const feature of features) hidden.add(feature);
}

export function isFeatureHidden(feature: HideableFeature | undefined): boolean {
  return feature !== undefined && hidden.has(feature);
}

const SETTING_FEATURES: Readonly<Record<string, HideableFeature>> = {
  language: "language",
  diagnostics: "diagnostics",
  "diagnostics-section": "diagnostics",
  "agent-feedback": "diagnostics",
  "file-links": "files",
  "file-link-open-target": "files",
  "follow-change-request-templates": "pullRequests",
  "host-request-notifications": "otherComputers",
  "issue-trackers": "issues",
  "preview-tunnel": "browser",
  "pull-request-merge-method": "pullRequests",
  "remove-agent-credits-on-merge": "pullRequests",
  "review-guides": "reviewGuides",
  "review-guide-model": "reviewGuides",
  "review-guide-instructions": "reviewGuides",
  "terminal-close-confirmation": "terminal",
  "terminal-font": "terminal",
};

/** Whether the settings row, section or search result with this id belongs to a hidden feature. */
export function isSettingHidden(id: string | undefined): boolean {
  return id !== undefined && isFeatureHidden(SETTING_FEATURES[id]);
}
