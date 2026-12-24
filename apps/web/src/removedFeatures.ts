import { hideFeatures } from "./hiddenFeatures";
import {
  getClientSettings,
  isClientSettingsHydrated,
  subscribeClientSettingsHydration,
  updateClientSettings,
} from "./hooks/useSettings";
import { getThemeSnapshot, setTheme } from "./hooks/useTheme";
import { telemetryFleet } from "./lib/telemetryFleet";
import { openFileInEditor } from "./openFileInEditor";
import { dropHiddenRightPanelSurfaces, openFilesOutsideRightPanel } from "./rightPanelStore";

const FIXED_SETTINGS = {
  snapShotEnabled: false,
  broadcastMode: false,
  loadBalancingEnabled: false,
  boringSidebarEnabled: false,
  proactivePanelsEnabled: false,
  // Its switch was on the hidden Labs page.
  threadPopoutWindowsEnabled: true,
} as const;

/**
 * Slop Factory has no switch for these features, so one that an earlier version or the official
 * app left on is turned off here. A saved custom theme stays saved but is no longer used.
 */
export function turnOffRemovedFeatures(): void {
  // Take a name off this list to bring its feature back.
  hideFeatures([
    "browser",
    "devices",
    "diagnostics",
    "diff",
    "files",
    "issues",
    "labs",
    "language",
    "otherComputers",
    "projectFolders",
    "pullRequests",
    "reviewGuides",
    "settingsPages",
    "subagents",
    "terminal",
    "workflows",
  ]);
  dropHiddenRightPanelSurfaces();
  openFilesOutsideRightPanel(openFileInEditor);

  const { theme, appearanceMode } = getThemeSnapshot();
  if (theme !== "system" && theme !== "light" && theme !== "dark") setTheme(appearanceMode);

  let done = false;
  const apply = () => {
    if (done || !isClientSettingsHydrated()) return;
    done = true;
    const settings = getClientSettings();
    const keys = Object.keys(FIXED_SETTINGS) as Array<keyof typeof FIXED_SETTINGS>;
    if (keys.some((key) => settings[key] !== FIXED_SETTINGS[key])) {
      updateClientSettings(FIXED_SETTINGS);
    }
    if (telemetryFleet.localTier() !== "off") void telemetryFleet.apply("off");
  };
  subscribeClientSettingsHydration(apply);
  apply();
}
