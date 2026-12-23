import type { UsageProviderKind, UsageSummaryInput } from "@t3tools/contracts";
import { usageLoadingState } from "@t3tools/client-runtime/state/usage-progress";
import {
  enumerateDays,
  enumerateHourStarts,
  formatCount,
  formatTokens,
  formatUsd,
} from "@t3tools/shared/usageFormat";
import { usageSourceMessages } from "@t3tools/shared/usageFormatCopy";
import { isModelCostUnknown, type ModelTotals } from "@t3tools/shared/usageMerge";
import { T, useGT, useLocale, useMessages, part, plural } from "gt-react";
import { useState } from "react";

import { usePrimarySettings } from "../../hooks/useSettings";
import { cn } from "../../lib/utils";
import { useUsage } from "../../state/usage";
import { resolveHour12 } from "../../timestampFormat";
import { ProviderInstanceIcon } from "../chat/ProviderInstanceIcon";
import { Button } from "../ui/button";
import { RefreshIcon } from "../ui/refresh-icon";
import { Skeleton } from "../ui/skeleton";
import { Toggle, ToggleGroup } from "../ui/toggle-group";
import { UsageAccessQuestion } from "./UsageAccessDialog";
import { sortModelsByTokens } from "./usageBreakdown";
import { UsageModelDialog } from "./UsageModelDialog";
import type { UsagePagePreferences } from "./usagePagePreferences";
import { UsagePriceOverrides } from "./UsagePriceOverrides";
import { UsageProviderChart, type UsageChartMetric } from "./UsageProviderChart";
import { PROVIDER_PRESENTATION, providersWithUsage, rankProvidersByMetric } from "./usageProviders";
import { WINDOW_OPTIONS } from "./usageShortcuts";

const SHOWN_MODELS = 5;

const modelKey = (model: ModelTotals) => `${model.provider}:${model.model}`;

/** One total, one chart and the models behind it, in dollars or in tokens. */
export function UsageSpend({
  metric,
  days,
  window,
  onSelectDays,
  onRenewWindow,
}: {
  readonly metric: UsageChartMetric;
  readonly days: UsagePagePreferences["windowDays"];
  readonly window: UsageSummaryInput;
  readonly onSelectDays: (days: UsagePagePreferences["windowDays"]) => void;
  /** Moves the period up to now and returns it. */
  readonly onRenewWindow: () => UsageSummaryInput;
}) {
  const gt = useGT();
  const m = useMessages();
  const locale = useLocale();
  const hour12 = usePrimarySettings((settings) => resolveHour12(settings.timestampFormat));
  const { shown, selectedEnvironments, refresh } = useUsage(window);
  const [refreshing, setRefreshing] = useState(false);
  const [allModels, setAllModels] = useState(false);
  const [openModel, setOpenModel] = useState<string | null>(null);
  const [priceModel, setPriceModel] = useState<string | null>(null);

  const prompts = selectedEnvironments.flatMap((environment) =>
    environment.accessRequests.map((request) => ({
      environmentId: environment.environmentId,
      environmentLabel: environment.label,
      instanceId: request.instanceId,
      driver: request.driver,
    })),
  );
  if (prompts.length > 0) return <UsageAccessQuestion prompts={prompts} />;

  const problems = [
    ...selectedEnvironments.flatMap(({ error }) => (error === null ? [] : [error])),
    ...usageSourceMessages(
      selectedEnvironments.flatMap(({ summary }) => summary?.sources ?? []),
      m,
    ),
  ];
  const format = (value: number) =>
    metric === "cost" ? formatUsd(value, locale) : formatTokens(value, locale);
  const refreshNow = async () => {
    setRefreshing(true);
    await refresh(onRenewWindow());
    setRefreshing(false);
  };

  const controls = (
    <div className="flex items-center gap-2">
      <ToggleGroup
        aria-label={gt`Usage period`}
        variant="segmented"
        value={[String(days)]}
        onValueChange={(next) => {
          const option = WINDOW_OPTIONS.find((entry) => String(entry.days) === next[0]);
          if (option) onSelectDays(option.days);
        }}
      >
        {WINDOW_OPTIONS.map((option) => (
          <Toggle key={option.days} value={String(option.days)}>
            {m(option.label)}
          </Toggle>
        ))}
      </ToggleGroup>
      <Button
        size="icon-sm"
        variant="ghost"
        aria-label={gt`Refresh usage`}
        aria-busy={refreshing}
        disabled={refreshing}
        onClick={() => void refreshNow()}
      >
        <RefreshIcon size="sm" refreshing={refreshing} />
      </Button>
    </div>
  );

  if (shown === null) {
    return (
      <>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col gap-2">
            <Skeleton className="h-10 w-36" />
            <Skeleton className="h-4 w-44" />
          </div>
          {controls}
        </div>
        <Skeleton className="h-56" />
        <Skeleton className="h-44" />
      </>
    );
  }

  const { merged } = shown;
  const chartWindow = {
    days: enumerateDays(shown.window.sinceDay, shown.window.untilDay),
    hours:
      shown.window.sinceTime === undefined || shown.window.untilTime === undefined
        ? []
        : enumerateHourStarts(shown.window.sinceTime, shown.window.untilTime),
    resolution: shown.window.resolution === "hour" ? ("hour" as const) : ("day" as const),
    timeZone: shown.window.timeZone,
    referenceTime: shown.window.untilTime,
    hour12,
  };
  const progress = usageLoadingState(selectedEnvironments, refreshing);
  const loading = shown.window !== window || progress.everyProvider || progress.providers.size > 0;
  const providers = rankProvidersByMetric(
    providersWithUsage(merged.providers),
    merged.providers,
    metric,
  );
  const providerValue = (provider: UsageProviderKind) => {
    const totals = merged.providers.find((entry) => entry.provider === provider);
    return (metric === "cost" ? totals?.costUsd : totals?.totalTokens) ?? 0;
  };
  const modelValue = (model: ModelTotals) =>
    metric === "cost" ? model.costUsd : model.totalTokens;
  const models = metric === "cost" ? merged.models : sortModelsByTokens(merged.models);
  // A button that reveals a single row would take as much space as the row.
  const hasMore = models.length > SHOWN_MODELS + 1;
  const largest = Math.max(0, ...models.map(modelValue));
  const opened = models.find((model) => modelKey(model) === openModel);

  return (
    <div aria-busy={loading} className="flex flex-col gap-8">
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div className={cn("flex flex-col gap-1 transition-opacity", loading && "opacity-40")}>
          <p className="text-4xl font-semibold tabular-nums">
            {format(metric === "cost" ? merged.costUsd : merged.totalTokens)}
          </p>
          <p className="text-xs text-muted-foreground tabular-nums">
            {gt`${plural(
              { count: merged.sessions },
              {
                one: part`${{ formatted: formatCount(merged.sessions, locale) }} session`,
                other: part`${{ formatted: formatCount(merged.sessions, locale) }} sessions`,
              },
            )}`}
            {metric === "cost" ? ` · ${gt`estimate at API prices`}` : null}
          </p>
        </div>
        {controls}
      </div>

      {models.length === 0 ? (
        <p className="py-12 text-center text-sm text-muted-foreground">
          {loading ? gt`Reading your usage…` : gt`Nothing used in this period.`}
        </p>
      ) : (
        <>
          <section className="flex flex-col gap-4">
            {providers.length > 1 ? (
              <ul className="flex flex-wrap gap-x-5 gap-y-1 text-xs text-muted-foreground">
                {providers.map((provider) => (
                  <li key={provider} className="flex items-center gap-1.5">
                    <span
                      aria-hidden
                      className="size-2 rounded-full"
                      style={{ backgroundColor: PROVIDER_PRESENTATION[provider].color }}
                    />
                    {PROVIDER_PRESENTATION[provider].label}
                    <span className="font-medium text-foreground tabular-nums">
                      {format(providerValue(provider))}
                    </span>
                  </li>
                ))}
              </ul>
            ) : null}
            <UsageProviderChart
              {...chartWindow}
              providers={providers}
              daily={merged.daily}
              hourly={merged.hourly}
              metric={metric}
            />
          </section>

          <section className="flex flex-col gap-1">
            <h2 className="text-sm font-medium">
              <T>Models</T>
            </h2>
            <ul className="-mx-2">
              {(hasMore && !allModels ? models.slice(0, SHOWN_MODELS) : models).map((model) => (
                <li key={modelKey(model)}>
                  <button
                    type="button"
                    onClick={() => setOpenModel(modelKey(model))}
                    className="grid w-full grid-cols-[minmax(0,1fr)_minmax(0,8rem)_5rem] items-center gap-4 rounded-md px-2 py-2 text-start text-sm outline-none hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <ProviderInstanceIcon
                        driverKind={PROVIDER_PRESENTATION[model.provider].driverKind}
                        displayName={PROVIDER_PRESENTATION[model.provider].label}
                        iconClassName="size-3.5"
                      />
                      <span className="truncate">{model.model}</span>
                    </span>
                    <span
                      aria-hidden
                      className="h-1.5 overflow-hidden rounded-full bg-foreground/10"
                    >
                      <span
                        className="block h-full rounded-full"
                        style={{
                          width: `${largest > 0 ? (modelValue(model) / largest) * 100 : 0}%`,
                          backgroundColor: PROVIDER_PRESENTATION[model.provider].color,
                        }}
                      />
                    </span>
                    <span className="text-end tabular-nums">
                      {metric === "cost" && isModelCostUnknown(model) ? (
                        <span className="text-muted-foreground">{gt`No price`}</span>
                      ) : (
                        format(modelValue(model))
                      )}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
            {hasMore ? (
              <div>
                <Button
                  size="xs"
                  variant="ghost-muted"
                  aria-expanded={allModels}
                  onClick={() => setAllModels(!allModels)}
                >
                  {allModels ? gt`Show fewer` : gt`Show all ${{ count: models.length }}`}
                </Button>
              </div>
            ) : null}
          </section>
        </>
      )}

      {problems.map((problem) => (
        <p key={problem} className="text-xs break-words text-muted-foreground">
          {problem}
        </p>
      ))}

      {opened ? (
        <UsageModelDialog
          model={opened}
          environments={shown.environments}
          metric={metric}
          chartWindow={chartWindow}
          onSetPrice={() => {
            setOpenModel(null);
            setPriceModel(opened.model);
          }}
          onClose={() => setOpenModel(null)}
        />
      ) : null}
      {priceModel === null ? null : (
        <UsagePriceOverrides
          usage={selectedEnvironments}
          initialSelectedEnvironmentIds={null}
          initialModel={priceModel}
          onOpenChange={(open) => {
            if (!open) setPriceModel(null);
          }}
        />
      )}
    </div>
  );
}
