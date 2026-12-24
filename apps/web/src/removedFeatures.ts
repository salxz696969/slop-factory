import { isElectron } from "./env";
import { hideFeatures } from "./hiddenFeatures";
import {
  getClientSettings,
  isClientSettingsHydrated,
  subscribeClientSettingsHydration,
  updateClientSettings,
} from "./hooks/useSettings";
import { getThemeSnapshot, setTheme } from "./hooks/useTheme";
import { telemetryFleet } from "./lib/telemetryFleet";
import { dropHiddenRightPanelSurfaces } from "./rightPanelStore";

const FIXED_SETTINGS = {
  snapShotEnabled: false,
  broadcastMode: false,
  loadBalancingEnabled: false,
  boringSidebarEnabled: false,
  proactivePanelsEnabled: false,
  // Its switch was on the hidden Labs page.
  threadPopoutWindowsEnabled: true,
  fileLinkOpenTarget: "panel",
  // A page outside the desktop app has no in-app browser and opens links itself.
  ...(isElectron ? { browserLinkTarget: "app" as const } : {}),
} as const;

/**
 * Slop Factory has no switch for these features, so one that an earlier version or the official
 * app left on is turned off here. A saved custom theme stays saved but is no longer used.
 */
export function turnOffRemovedFeatures(): void {
  // Take a name off this list to bring its feature back.
  hideFeatures([
    "devices",
    "diagnostics",
    "issues",
    "labs",
    "language",
    "linkedItems",
    "otherComputers",
    "panelTerminal",
    "projectFolders",
    "reviewGuides",
    "settingsPages",
    "subagents",
    "workflows",
  ]);
  dropHiddenRightPanelSurfaces();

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
