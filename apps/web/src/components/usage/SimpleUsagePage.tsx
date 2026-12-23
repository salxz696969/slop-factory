import type { Dialog as DialogPrimitive } from "@base-ui/react/dialog";
import { useAtomValue } from "@effect/atom-react";
import { makeWindow } from "@t3tools/shared/usageFormat";
import { T, useGT, useMessages } from "gt-react";
import { useEffect, useEffectEvent, useRef, useState } from "react";

import { isCommandPaletteOpen } from "../../commandPaletteBus";
import { shortcutLabelForCommand } from "../../keybindings";
import { isModelPickerOpen } from "../../modelPickerVisibility";
import { primaryServerKeybindingsAtom } from "../../state/server";
import { AppRouteModal, AppRouteModalClose } from "../AppRouteModal";
import { ScrollArea } from "../ui/scroll-area";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { WorkspacePageContainer } from "../WorkspacePageContainer";
import { PlanLimits } from "./PlanLimits";
import {
  readUsagePagePreferences,
  saveUsagePagePreferences,
  type UsagePagePreferences,
} from "./usagePagePreferences";
import {
  METRIC_OPTIONS,
  WINDOW_OPTIONS,
  resolveUsageShortcut,
  type UsageMetric,
} from "./usageShortcuts";
import { UsageSpend } from "./UsageSpend";

const TABS = METRIC_OPTIONS.toSorted(
  (left, right) => Number(right.value === "limits") - Number(left.value === "limits"),
);

const windowFor = (days: number) => makeWindow(days, undefined, days === 1 ? "hour" : "day");

/**
 * Slop Factory's Usage page. Upstream's `UsagePage` stays in the repo unused, so its updates
 * still merge cleanly.
 */
export function SimpleUsagePage() {
  const gt = useGT();
  const m = useMessages();
  const keybindings = useAtomValue(primaryServerKeybindingsAtom);
  const modalActionsRef = useRef<DialogPrimitive.Root.Actions | null>(null);
  const [preferences, setPreferences] = useState(readUsagePagePreferences);
  const [window, setWindow] = useState(() => windowFor(preferences.windowDays));
  const { metric, windowDays } = preferences;

  const update = (patch: Partial<UsagePagePreferences>) => {
    const next = { ...preferences, ...patch };
    setPreferences(next);
    saveUsagePagePreferences(next);
  };
  const selectMetric = (next: UsageMetric) => update({ metric: next });
  const selectDays = (days: UsagePagePreferences["windowDays"]) => {
    update({ windowDays: days });
    setWindow(windowFor(days));
  };

  const onKeyDown = useEffectEvent((event: KeyboardEvent) => {
    if (
      event.defaultPrevented ||
      event.repeat ||
      event.isComposing ||
      isCommandPaletteOpen() ||
      isModelPickerOpen()
    ) {
      return;
    }
    const command = resolveUsageShortcut(event, keybindings);
    const tab = TABS.find((option) => option.command === command);
    const period = WINDOW_OPTIONS.find((option) => option.command === command);
    if (command !== "usage.open" && !tab && !period) return;
    event.preventDefault();
    event.stopPropagation();
    if (command === "usage.open") modalActionsRef.current?.close();
    else if (tab) selectMetric(tab.value);
    else if (period && metric !== "limits") selectDays(period.days);
  });
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- window capture keydown listener for the usage shortcuts
  useEffect(() => {
    globalThis.window.addEventListener("keydown", onKeyDown, true);
    return () => globalThis.window.removeEventListener("keydown", onKeyDown, true);
  }, []);

  return (
    <AppRouteModal label={gt`Usage`} actionsRef={modalActionsRef}>
      <header className="flex min-h-12 shrink-0 items-center gap-2 border-b ps-5 pe-2">
        <h1 className="me-auto text-sm font-medium">
          <T>Usage</T>
        </h1>
        <ToggleGroup
          aria-label={gt`Usage page`}
          variant="segmented"
          value={[metric]}
          onValueChange={(next) => {
            const tab = TABS.find((option) => option.value === next[0]);
            if (tab) selectMetric(tab.value);
          }}
        >
          {TABS.map((option) => {
            const shortcut = shortcutLabelForCommand(keybindings, option.command, {
              context: { usagePageOpen: true },
            });
            const label = m(option.label);
            return (
              <Toggle
                key={option.value}
                value={option.value}
                title={shortcut ? `${label} (${shortcut})` : label}
              >
                {label}
              </Toggle>
            );
          })}
        </ToggleGroup>
        <AppRouteModalClose />
      </header>
      <ScrollArea className="min-h-0 flex-1" observeContent>
        <WorkspacePageContainer className="max-w-3xl">
          {metric === "limits" ? (
            <PlanLimits />
          ) : (
            <UsageSpend
              metric={metric}
              days={windowDays}
              window={window}
              onSelectDays={selectDays}
              onRenewWindow={() => {
                const next = windowFor(windowDays);
                setWindow(next);
                return next;
              }}
            />
          )}
        </WorkspacePageContainer>
      </ScrollArea>
    </AppRouteModal>
  );
}
