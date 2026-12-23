import { useAtomValue } from "@effect/atom-react";
import { percentOf } from "@t3tools/client-runtime/host-storage";
import { resolveProvidersForCwd } from "@t3tools/client-runtime/providerSkills";
import {
  AuthProvidersManageScope,
  type EnvironmentId,
  type ProviderDriverKind,
} from "@t3tools/contracts";
import { limitsNotice } from "@t3tools/shared/usageLimitsCopy";
import { useGT, useMessages } from "gt-react";
import { MemoryStickIcon } from "lucide-react";
import { useState, useSyncExternalStore } from "react";

import { useNowMinute } from "../../hooks/useNowMinute";
import { formatBytes, formatFixed } from "../../lib/formatBytes";
import { cn } from "../../lib/utils";
import { type OpenThreadUsage, useOpenThreadUsageStore } from "../../openThreadUsageStore";
import { usePrimaryEnvironmentId } from "../../state/environments";
import { EMPTY_SERVER_PROVIDERS, serverEnvironment } from "../../state/server";
import { useEnvironmentScope } from "../../state/session";
import {
  IDLE_HOST_RESOURCES_ATOM,
  readDocumentVisible,
  subscribeDocumentVisibility,
} from "../chat/ThreadDetailsMachineLoad";
import { resolveThreadDetailsLimits } from "../chat/ThreadDetailsUsage.logic";
import { providerClients } from "../settings/providerDriverMeta";
import { Button } from "../ui/button";
import { Popover, PopoverPopup, PopoverTrigger } from "../ui/popover";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";
import { UsageAccessDialog } from "../usage/UsageAccessDialog";
import { type MemoryRow, memoryRows, RAM_WARNING_PERCENT, usageRings } from "./statusBar.logic";
import { UsageRing } from "./UsageRing";

const GIGABYTE = 1024 ** 3;

/** The strip along the bottom of the window: this computer's memory, then the agent's plan usage. */
export function StatusBar() {
  const gt = useGT();
  const environmentId = usePrimaryEnvironmentId();
  const usage = useOpenThreadUsageStore((state) => state.usage);
  return (
    <footer
      aria-label={gt`Status bar`}
      className="fixed inset-x-0 bottom-0 z-20 hidden h-(--app-status-bar-height) items-center justify-between gap-4 border-t border-border bg-sidebar px-2 text-xs text-muted-foreground md:flex"
    >
      {environmentId === null ? <span /> : <ComputerLoad environmentId={environmentId} />}
      {usage === null ? null : <PlanUsage usage={usage} />}
    </footer>
  );
}

function ComputerLoad({ environmentId }: { readonly environmentId: EnvironmentId }) {
  const gt = useGT();
  const visible = useSyncExternalStore(
    subscribeDocumentVisibility,
    readDocumentVisible,
    readDocumentVisible,
  );
  const result = useAtomValue(
    visible
      ? serverEnvironment.liveHostResources({ environmentId, input: {} })
      : IDLE_HOST_RESOURCES_ATOM,
  );
  const [latest, setLatest] = useState(result._tag === "Success" ? result.value : null);
  if (result._tag === "Success" && result.value !== latest) setLatest(result.value);
  if (latest === null || latest.totalMemoryBytes <= 0) return <span />;

  const usedBytes = latest.totalMemoryBytes - latest.availableMemoryBytes;
  const usedPercent = percentOf(usedBytes / latest.totalMemoryBytes);
  const nearlyFull = usedPercent >= RAM_WARNING_PERCENT;
  const used = formatFixed(usedBytes / GIGABYTE, 1);
  const total = formatFixed(latest.totalMemoryBytes / GIGABYTE, 1);
  return (
    <Popover>
      <PopoverTrigger render={<Button variant="ghost" size="sm" />}>
        <MemoryStickIcon className={cn("size-4", nearlyFull && "text-error-foreground")} />
        <span className="text-xs">{gt`RAM`}</span>
        <span className="h-1.5 w-[4.625rem] overflow-hidden rounded-full bg-muted-foreground/25">
          <span
            className={cn(
              "block h-full rounded-full",
              nearlyFull ? "bg-destructive" : "bg-success",
            )}
            style={{ width: `${usedPercent}%` }}
          />
        </span>
        <span className="text-xs text-muted-foreground tabular-nums">
          <span
            className={cn(
              "font-semibold",
              nearlyFull ? "text-error-foreground" : "text-foreground",
            )}
          >
            {used}
          </span>{" "}
          {gt`of ${{ total }} GB`}
        </span>
        {latest.cpuUtilization === null ? null : (
          <span className="ms-2 text-xs text-muted-foreground tabular-nums">
            {gt`CPU`}{" "}
            <span className="font-semibold text-foreground">
              {`${percentOf(latest.cpuUtilization)}%`}
            </span>
          </span>
        )}
      </PopoverTrigger>
      <PopoverPopup side="top" align="start" width="md">
        <MemoryUse environmentId={environmentId} usedBytes={usedBytes} />
      </PopoverPopup>
    </Popover>
  );
}

function MemoryUse({
  environmentId,
  usedBytes,
}: {
  readonly environmentId: EnvironmentId;
  readonly usedBytes: number;
}) {
  const gt = useGT();
  const result = useAtomValue(serverEnvironment.processDiagnostics({ environmentId, input: {} }));
  const entries = result._tag === "Success" ? result.value.processes : [];
  if (entries.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        {result._tag === "Initial" || result.waiting
          ? gt`Checking what is using memory…`
          : gt`Memory use per program is not available on this computer.`}
      </p>
    );
  }
  const { own, others } = memoryRows(entries, usedBytes);
  return (
    <div className="flex flex-col gap-3 text-sm tabular-nums">
      <MemorySection title="Slop Factory" rows={own} />
      <MemorySection title={gt`Everything else`} rows={others} />
    </div>
  );
}

function MemorySection({
  title,
  rows,
}: {
  readonly title: string;
  readonly rows: ReadonlyArray<MemoryRow>;
}) {
  const gt = useGT();
  const label = ({ kind, name }: MemoryRow) => {
    if (kind === "agent") {
      const agent = name === "claude" ? "Claude" : name === "codex" ? "Codex" : name;
      return gt`${{ agent }} agents`;
    }
    if (kind === "server") return gt`Server`;
    if (kind === "terminal") return gt`Terminals`;
    if (kind === "chrome") return gt`Chrome, with these windows`;
    if (kind === "rest") return gt`Windows and other programs`;
    if (name === "Memory Compression") return gt`Compressed memory`;
    if (name === "MsMpEng") return gt`Windows antivirus`;
    if (name === "svchost") return gt`Windows services`;
    return name;
  };
  return (
    <section>
      <h3 className="flex justify-between gap-4 border-b border-border pb-1.5 font-semibold">
        <span>{title}</span>
        <span>{formatBytes(rows.reduce((total, { bytes }) => total + bytes, 0))}</span>
      </h3>
      <ul className="pt-1">
        {rows.map((row) => (
          <li key={row.key} className="flex justify-between gap-4 py-1 text-muted-foreground">
            <span className="truncate">{label(row)}</span>
            <span className="shrink-0">{formatBytes(row.bytes)}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function PlanUsage({ usage }: { readonly usage: OpenThreadUsage }) {
  const gt = useGT();
  const m = useMessages();
  const providers = resolveProvidersForCwd(
    useAtomValue(serverEnvironment.providersValueAtom(usage.environmentId)) ??
      EMPTY_SERVER_PROVIDERS,
    null,
  );
  const now = Date.parse(`${useNowMinute()}:00Z`);
  const provider = providers.find((entry) => entry.instanceId === usage.providerInstanceId);
  if (provider === undefined) return null;
  const limits = resolveThreadDetailsLimits(
    usage.providerInstanceId,
    usage.model,
    providers,
    usage.sources,
    now,
  );
  if (limits === null) return null;
  const name = providerClients.get(provider.driver)?.label ?? provider.driver;
  const own = limits.kind === "instance" ? limits.limits : null;
  if (own?.needsUsageAccess) {
    return <AllowUsage usage={usage} driver={provider.driver} name={name} />;
  }
  const notice = own ? limitsNotice(own, m) : null;
  const rings = notice ? [] : usageRings(limits, now);
  if (rings.length === 0) {
    return notice ? <span className="truncate px-2">{`${name}: ${notice}`}</span> : null;
  }
  return (
    <div className="flex items-center gap-3.5 px-2 tabular-nums">
      <span>{name}</span>
      {rings.map((ring) => {
        const used = Math.round(ring.usedPercent);
        const label = ring.timeLeft
          ? gt`${{ limit: ring.label }}: ${{ used }}% used, resets in ${{ time: ring.timeLeft }}`
          : gt`${{ limit: ring.label }}: ${{ used }}% used`;
        return (
          <Tooltip key={ring.key}>
            <TooltipTrigger render={<span className="flex items-center gap-1.5" />}>
              <UsageRing usedPercent={ring.usedPercent} label={label} size={36} />
              {ring.timeLeft ? (
                <span className="font-semibold text-foreground">{ring.timeLeft}</span>
              ) : null}
            </TooltipTrigger>
            <TooltipPopup side="top">{label}</TooltipPopup>
          </Tooltip>
        );
      })}
    </div>
  );
}

/** Reading plan limits needs the agent's sign-in, which only the user can allow. */
function AllowUsage({
  usage,
  driver,
  name,
}: {
  readonly usage: OpenThreadUsage;
  readonly driver: ProviderDriverKind;
  readonly name: string;
}) {
  const gt = useGT();
  const [open, setOpen] = useState(false);
  const canAnswer = useEnvironmentScope(usage.environmentId, AuthProvidersManageScope);
  if (!canAnswer) return null;
  return (
    <>
      <Button variant="ghost" size="sm" onClick={() => setOpen(true)}>
        {gt`Show ${{ name }} usage`}
      </Button>
      {open ? (
        <UsageAccessDialog
          prompts={[
            {
              environmentId: usage.environmentId,
              environmentLabel: "",
              instanceId: usage.providerInstanceId,
              driver,
            },
          ]}
          onOpenChange={setOpen}
        />
      ) : null}
    </>
  );
}
