import {
  getClientSettings,
  isClientSettingsHydrated,
  subscribeClientSettingsHydration,
  updateClientSettings,
} from "./hooks/useSettings";
import { getThemeSnapshot, setTheme } from "./hooks/useTheme";
import { telemetryFleet } from "./lib/telemetryFleet";

const REMOVED_SETTINGS = {
  snapShotEnabled: false,
  broadcastMode: false,
  loadBalancingEnabled: false,
} as const;

/**
 * Slop Factory has no switch for these features, so one that an earlier version or the official
 * app left on is turned off here. A saved custom theme stays saved but is no longer used.
 */
export function turnOffRemovedFeatures(): void {
  const { theme, appearanceMode } = getThemeSnapshot();
  if (theme !== "system" && theme !== "light" && theme !== "dark") setTheme(appearanceMode);

  let done = false;
  const apply = () => {
    if (done || !isClientSettingsHydrated()) return;
    done = true;
    const settings = getClientSettings();
    if (
      Object.keys(REMOVED_SETTINGS).some((key) => settings[key as keyof typeof REMOVED_SETTINGS])
    ) {
      updateClientSettings(REMOVED_SETTINGS);
    }
    if (telemetryFleet.localTier() !== "off") void telemetryFleet.apply("off");
  };
  subscribeClientSettingsHydration(apply);
  apply();
}
