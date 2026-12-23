import type { ModelSelection } from "@t3tools/contracts";
import { createModelSelection, pickModelSelection } from "@t3tools/shared/model";
import { useGT } from "gt-react";
import { ArrowDownIcon, ArrowUpIcon, XIcon } from "lucide-react";

import { cn } from "../../lib/utils";
import { getCustomModelOptionsByInstance } from "../../modelSelection";
import { providerInstanceEntriesFor } from "../../providerInstances";
import {
  useEnvironmentProvidersIgnoringCheckedAt,
  useEnvironments,
} from "../../state/environments";
import { EMPTY_SERVER_PROVIDERS } from "../../state/server";
import { ProviderModelPicker } from "../chat/ProviderModelPicker";
import { TraitsPicker } from "../chat/TraitsPicker";
import { Button } from "../ui/button";
import { toastManager } from "../ui/toast";
import { useSearchableSetting } from "./settingsSearch";
import { useSettingsScope } from "./SettingsScopeContext";
import {
  SETTINGS_PICKER_TRIGGER_CLASSNAME,
  SettingsRow,
  useSettingsControlLock,
} from "./settingsLayout";
import { useScopedModelDisabledReason } from "./useScopedModelAvailability";
import { useScopedSettings, useUpdateScopedSettings } from "./useScopedSettings";

const EMPTY_PRIORITY: readonly ModelSelection[] = [];
const SETTING_KEYS = ["accountPriority"] as const;

/** Accounts a usage-limited thread continues on, in order. */
export function AccountPriorityRow() {
  const gt = useGT();
  const searchableSetting = useSearchableSetting();
  const { target } = useSettingsScope();
  const settings = useScopedSettings();
  const updateSettings = useUpdateScopedSettings();
  const lock = useSettingsControlLock({ serverScoped: true, settingKeys: SETTING_KEYS });
  const { environments } = useEnvironments();
  const providersByEnvironment = useEnvironmentProvidersIgnoringCheckedAt();
  const environmentId =
    environments.find((environment) => environment.environmentId === target?.environmentId)
      ?.environmentId ?? null;
  const providers =
    (environmentId ? providersByEnvironment.get(environmentId) : undefined) ??
    EMPTY_SERVER_PROVIDERS;
  const entries = providerInstanceEntriesFor(providers, settings, null);
  const disabledReason = useScopedModelDisabledReason(settings, entries);
  const priority = settings.accountPriority ?? EMPTY_PRIORITY;
  const listed = new Set(priority.map((selection) => selection.instanceId));
  const unlisted = entries.filter(
    (entry) => entry.enabled && entry.isAvailable && !listed.has(entry.instanceId),
  );

  const save = (next: readonly ModelSelection[]) => updateSettings({ accountPriority: next });
  const replace = (index: number, selection: ModelSelection) =>
    save(priority.map((current, position) => (position === index ? selection : current)));
  const move = (index: number, offset: -1 | 1) => {
    const next = [...priority];
    const [moved] = next.splice(index, 1);
    if (!moved) return;
    next.splice(index + offset, 0, moved);
    save(next);
  };
  const reject = (selection: ModelSelection) => {
    const reason = disabledReason(selection.instanceId, selection.model);
    if (!reason) return false;
    toastManager.add({ type: "error", title: gt`Account not saved`, description: reason });
    return true;
  };

  const addFrom = unlisted[0];
  const addModel = addFrom?.models[0]?.slug;

  return (
    <SettingsRow
      serverScoped
      settingKeys={SETTING_KEYS}
      {...searchableSetting("account-priority")}
      description={gt`When an account has 5% usage left or runs out, its chats move to the first account here that still has some. New chats skip those accounts.`}
      control={
        addFrom && addModel ? (
          <ProviderModelPicker
            environmentId={environmentId}
            activeInstanceId={addFrom.instanceId}
            model={addModel}
            lockedProvider={null}
            instanceEntries={unlisted}
            modelOptionsByInstance={getCustomModelOptionsByInstance(
              settings,
              providers,
              addFrom.instanceId,
              addModel,
            )}
            triggerClassName={SETTINGS_PICKER_TRIGGER_CLASSNAME}
            triggerLabel={gt`Add account`}
            triggerAriaLabel={gt`Add account to priority list`}
            getModelDisabledReason={disabledReason}
            onInstanceModelChange={(instanceId, model) => {
              const selection = createModelSelection(instanceId, model);
              if (!reject(selection)) save([...priority, selection]);
            }}
          />
        ) : null
      }
    >
      {priority.length > 0 ? (
        // The row dims its own children when the setting is unavailable.
        <ol
          inert={!lock.writable}
          className={cn(
            "flex flex-col gap-1 pt-2",
            !lock.writable && !lock.unavailable && "opacity-50",
          )}
        >
          {priority.map((selection, index) => {
            const entry = entries.find(
              (candidate) => candidate.instanceId === selection.instanceId,
            );
            const name = entry?.displayName ?? selection.instanceId;
            return (
              <li key={selection.instanceId} className="flex flex-wrap items-center gap-2">
                <span className="w-4 shrink-0 text-xs tabular-nums text-muted-foreground">
                  {index + 1}
                </span>
                <span className="min-w-0 flex-1 truncate text-sm">{name}</span>
                <span className="order-last flex w-full min-w-0 flex-wrap items-center gap-1.5 pl-6 @min-[32rem]/settings-row:order-none @min-[32rem]/settings-row:w-auto @min-[32rem]/settings-row:pl-0">
                  {entry ? (
                    <>
                      <ProviderModelPicker
                        environmentId={environmentId}
                        activeInstanceId={selection.instanceId}
                        model={selection.model}
                        lockedProvider={null}
                        instanceEntries={[entry]}
                        modelOptionsByInstance={getCustomModelOptionsByInstance(
                          settings,
                          providers,
                          selection.instanceId,
                          selection.model,
                        )}
                        triggerClassName={SETTINGS_PICKER_TRIGGER_CLASSNAME}
                        triggerAriaLabel={gt`Model for ${{ name }}`}
                        getModelDisabledReason={disabledReason}
                        onInstanceModelChange={(instanceId, model) => {
                          const next = pickModelSelection(selection, instanceId, model);
                          if (!reject(next)) replace(index, next);
                        }}
                      />
                      <TraitsPicker
                        provider={entry.driverKind}
                        models={entry.models}
                        model={selection.model}
                        modelOptions={selection.options ?? []}
                        closeOnClick={false}
                        allowPromptInjectedEffort={false}
                        triggerClassName={SETTINGS_PICKER_TRIGGER_CLASSNAME}
                        onModelOptionsChange={(options) =>
                          replace(
                            index,
                            createModelSelection(selection.instanceId, selection.model, options),
                          )
                        }
                      />
                    </>
                  ) : (
                    <span className="text-xs text-muted-foreground">{gt`Account not found`}</span>
                  )}
                </span>
                <span className="flex shrink-0 items-center gap-0.5">
                  <Button
                    type="button"
                    size="icon-xs"
                    variant="ghost-muted"
                    disabled={index === 0}
                    aria-label={gt`Move ${{ name }} up`}
                    onClick={() => move(index, -1)}
                  >
                    <ArrowUpIcon />
                  </Button>
                  <Button
                    type="button"
                    size="icon-xs"
                    variant="ghost-muted"
                    disabled={index === priority.length - 1}
                    aria-label={gt`Move ${{ name }} down`}
                    onClick={() => move(index, 1)}
                  >
                    <ArrowDownIcon />
                  </Button>
                  <Button
                    type="button"
                    size="icon-xs"
                    variant="ghost-muted"
                    aria-label={gt`Remove ${{ name }}`}
                    onClick={() => save(priority.filter((_, position) => position !== index))}
                  >
                    <XIcon />
                  </Button>
                </span>
              </li>
            );
          })}
        </ol>
      ) : null}
    </SettingsRow>
  );
}
