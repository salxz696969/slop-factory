import { useAtomValue } from "@effect/atom-react";
import { resolveProviderInstanceDisplayName } from "@t3tools/client-runtime/state/provider-instance-display";
import { settlePromise } from "@t3tools/client-runtime/state/runtime";
import { environmentIdsKey, refreshUsageLimits } from "@t3tools/client-runtime/state/usage";
import { collectLimitAccounts, type LimitAccount } from "@t3tools/shared/usageLimits";
import { collectLimitNotices, formatDuration } from "@t3tools/shared/usageLimitsCopy";
import { T, useGT, useMessages } from "gt-react";
import { useEffect, useEffectEvent, useState } from "react";

import { useNowMinute } from "../../hooks/useNowMinute";
import { environmentPresentations } from "../../state/presentation";
import { serverEnvironment } from "../../state/server";
import { useAtomCommand } from "../../state/use-atom-command";
import { ProviderInstanceIcon } from "../chat/ProviderInstanceIcon";
import { providerClients } from "../settings/providerDriverMeta";
import { ringColor, usageRings, type UsageRingReading } from "../statusBar/statusBar.logic";
import { Button } from "../ui/button";
import { RefreshIcon } from "../ui/refresh-icon";
import { UsageAccessQuestion, type UsageAccessPrompt } from "./UsageAccessDialog";

const MINUTE = 60_000;

/** Every signed-in account with its 5-hour and weekly limit, in the same terms as the bottom bar. */
export function PlanLimits() {
  const gt = useGT();
  const m = useMessages();
  const now = Date.parse(`${useNowMinute()}:00Z`);
  const presentations = useAtomValue(environmentPresentations.presentationsWithProvidersAtom);
  const refreshProviders = useAtomCommand(serverEnvironment.refreshProviders, {
    reportFailure: false,
  });
  const [refreshing, setRefreshing] = useState(false);

  const connected = [...presentations].flatMap(([environmentId, { connection, serverConfig }]) =>
    connection.phase === "connected" && serverConfig !== null ? [environmentId] : [],
  );
  const readLimits = (automatic: boolean) =>
    settlePromise(() =>
      Promise.all(
        connected.map((environmentId) =>
          refreshUsageLimits(
            environmentId,
            () =>
              refreshProviders({ environmentId, input: { limitsOnly: true, fresh: !automatic } }),
            automatic,
          ),
        ),
      ),
    );
  const refreshNow = async () => {
    setRefreshing(true);
    await readLimits(false);
    setRefreshing(false);
  };
  const connectedKey = environmentIdsKey(connected);
  const refreshOnOpen = useEffectEvent(() => void readLimits(true));
  // oxlint-disable-next-line t3code/no-unreasoned-state-sync -- reads fresh limits from the server when the page opens or a server connects
  useEffect(() => {
    if (connectedKey) refreshOnOpen();
  }, [connectedKey]);

  const prompts = [...presentations].flatMap(([environmentId, { entry, serverConfig }]) =>
    (serverConfig?.providers ?? []).flatMap((provider): UsageAccessPrompt[] =>
      provider.enabled && provider.usageLimits?.needsUsageAccess
        ? [
            {
              environmentId,
              environmentLabel: entry.target.label,
              instanceId: provider.instanceId,
              driver: provider.driver,
            },
          ]
        : [],
    ),
  );
  if (prompts.length > 0) return <UsageAccessQuestion prompts={prompts} />;

  const accounts = collectLimitAccounts(presentations);
  const notices = collectLimitNotices(presentations, m);
  const checkedAt = Math.max(...accounts.map(({ limits }) => Date.parse(limits.checkedAt)));
  const age = now - checkedAt;
  return (
    <div className="flex flex-col gap-3">
      <div className="flex min-h-7 items-center justify-between gap-3 text-xs text-muted-foreground">
        <span>
          {accounts.length === 0
            ? null
            : age < MINUTE
              ? gt`Checked just now`
              : gt`Checked ${{ time: formatDuration(age, m) }} ago`}
        </span>
        <Button
          size="icon-sm"
          variant="ghost"
          aria-label={gt`Refresh limits`}
          aria-busy={refreshing}
          disabled={refreshing}
          onClick={() => void refreshNow()}
        >
          <RefreshIcon size="sm" refreshing={refreshing} />
        </Button>
      </div>
      {accounts.map((account) => (
        <AccountLimits key={account.key} account={account} now={now} />
      ))}
      {accounts.length === 0 && notices.length === 0 ? (
        <p className="py-12 text-center text-sm text-muted-foreground">
          <T>None of your agents reports a plan limit.</T>
        </p>
      ) : null}
      {notices.map((notice) => (
        <p key={notice} className="text-xs break-words text-muted-foreground">
          {notice}
        </p>
      ))}
    </div>
  );
}

function AccountLimits({ account, now }: { readonly account: LimitAccount; readonly now: number }) {
  const name = account.namedBy
    ? resolveProviderInstanceDisplayName({
        instanceId: account.namedBy.instanceId,
        driver: account.driver,
        ...(account.displayName ? { displayName: account.displayName } : {}),
      })
    : (account.displayName ?? providerClients.get(account.driver)?.label ?? account.driver);
  const readings = usageRings({ kind: "instance", limits: account.limits }, now);
  return (
    <section className="flex flex-col gap-4 rounded-xl border p-5">
      <h2 className="flex min-w-0 items-center gap-2 text-sm font-medium">
        <ProviderInstanceIcon
          driverKind={account.driver}
          displayName={name}
          iconClassName="size-4"
        />
        <span dir="auto" className="truncate">
          {name}
        </span>
        {account.plan ? (
          <span className="shrink-0 font-normal text-muted-foreground">
            {account.plan.replace(/ Subscription$/, "")}
          </span>
        ) : null}
      </h2>
      <div className="grid gap-x-10 gap-y-5 sm:grid-cols-2">
        {readings.map((reading) => (
          <Limit key={reading.key} reading={reading} />
        ))}
      </div>
    </section>
  );
}

function Limit({ reading }: { readonly reading: UsageRingReading }) {
  const gt = useGT();
  const used = Math.round(reading.usedPercent);
  const label =
    reading.kind === "session"
      ? gt`5-hour limit`
      : reading.kind === "weekly"
        ? gt`Weekly limit`
        : reading.kind === "monthly"
          ? gt`Monthly limit`
          : reading.label;
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <div className="flex items-baseline justify-between gap-3">
        <span className="truncate text-sm text-muted-foreground">{label}</span>
        <span className="shrink-0 text-sm tabular-nums">
          <span className="text-2xl font-semibold">{`${used}%`}</span>{" "}
          <span className="text-muted-foreground">
            <T context="consumed usage percentage">used</T>
          </span>
        </span>
      </div>
      <div
        role="img"
        aria-label={gt`${{ label }}: ${{ used }}% used`}
        className="h-2 overflow-hidden rounded-full bg-foreground/10"
      >
        <div
          className="h-full rounded-full"
          style={{ width: `${used}%`, backgroundColor: ringColor(used) }}
        />
      </div>
      <span className="min-h-4 text-xs text-muted-foreground tabular-nums">
        {reading.timeLeft ? gt`Resets in ${{ time: reading.timeLeft }}` : null}
      </span>
    </div>
  );
}
