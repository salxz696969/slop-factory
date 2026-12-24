import { msg } from "gt-react";
import { MonitorIcon, MoonIcon, SunIcon } from "lucide-react";

import type { MessageResolver } from "../i18n/messages";
import { stackedThreadToast, toastManager } from "./ui/toast";

export const APPEARANCE_OPTIONS = [
  { mode: "system", label: msg("System"), icon: MonitorIcon },
  { mode: "light", label: msg("Light"), icon: SunIcon },
  { mode: "dark", label: msg("Dark"), icon: MoonIcon },
] as const;

export function notifyThemeSaveFailure(m: MessageResolver): void {
  toastManager.add(
    stackedThreadToast({
      type: "error",
      title: m(msg("Couldn't save theme selection")),
      description: m(msg("Try again.")),
    }),
  );
}
