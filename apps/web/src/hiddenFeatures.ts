export type HideableFeature =
  | "browser"
  | "devices"
  | "diagnostics"
  | "diff"
  | "files"
  | "issues"
  | "labs"
  | "language"
  /** The menu entries for a thread's linked pull requests. A badge with several still opens them. */
  | "linkedItems"
  | "otherComputers"
  /** Terminal tabs in the right panel. The terminal below the chat is "terminal". */
  | "panelTerminal"
  | "projectFolders"
  | "pullRequests"
  | "reviewGuides"
  | "settingsPages"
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
  "compact-idle-threads": "settingsPages",
  "file-links": "files",
  "file-link-open-target": "files",
  "follow-change-request-templates": "pullRequests",
  "host-request-notifications": "otherComputers",
  "issue-trackers": "issues",
  "mcp-url": "settingsPages",
  "preview-tunnel": "browser",
  "provider-auto-update": "settingsPages",
  "provider-health-check-interval": "settingsPages",
  "pull-request-merge-method": "pullRequests",
  "remove-agent-credits-on-merge": "pullRequests",
  "review-guides": "reviewGuides",
  "review-guide-model": "reviewGuides",
  "review-guide-instructions": "reviewGuides",
  "terminal-close-confirmation": "terminal",
  "terminal-font": "terminal",
  "text-generators": "settingsPages",
  "usage-providers": "settingsPages",
};

/** Whether the settings row, section or search result with this id belongs to a hidden feature. */
export function isSettingHidden(id: string | undefined): boolean {
  return id !== undefined && isFeatureHidden(SETTING_FEATURES[id]);
}
