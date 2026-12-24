import { ProviderDriverKind } from "@t3tools/contracts";
import { useGT } from "gt-react";
import {
  ActivityIcon,
  AppWindowIcon,
  CogIcon,
  FactoryIcon,
  FoldVerticalIcon,
  LaptopIcon,
  ServerIcon,
  ShieldCheckIcon,
  SquareTerminalIcon,
} from "lucide-react";
import { type CSSProperties, type ReactNode, useState } from "react";

import { formatBytes, formatFixed } from "../../lib/formatBytes";
import { cn } from "../../lib/utils";
import { ProviderInstanceIcon, providerLogoColor } from "../chat/ProviderInstanceIcon";
import { ChromeIcon, FileExplorerIcon, type Icon, VisualStudioCode, WindowsIcon } from "../Icons";
import type { MemoryRow } from "./statusBar.logic";

const GIGABYTE = 1024 ** 3;

const AGENTS: Readonly<Record<string, { readonly label: string; readonly driver: string }>> = {
  claude: { label: "Claude", driver: "claudeAgent" },
  codex: { label: "Codex", driver: "codex" },
  "cursor-agent": { label: "Cursor", driver: "cursor" },
  opencode: { label: "OpenCode", driver: "opencode" },
  "kiro-cli": { label: "Kiro", driver: "kiro" },
};

interface RowLook {
  readonly icon: ReactNode;
  /** Sets `--tone`, the color a row shares with its part of the bar. */
  readonly toneClassName?: string;
  readonly toneStyle?: CSSProperties;
}

const look = (RowIcon: Icon, toneClassName: string): RowLook => ({
  icon: <RowIcon aria-hidden className="size-3.5" />,
  toneClassName,
});

const PROGRAM_LOOKS: Readonly<Record<string, RowLook>> = {
  "memory compression": look(FoldVerticalIcon, "[--tone:var(--color-amber-500)]"),
  msmpeng: look(ShieldCheckIcon, "[--tone:var(--color-emerald-500)]"),
  svchost: look(CogIcon, "[--tone:var(--color-slate-400)]"),
  taskmgr: look(ActivityIcon, "[--tone:var(--color-pink-500)]"),
  explorer: look(FileExplorerIcon, "[--tone:var(--color-yellow-400)]"),
  code: look(VisualStudioCode, "[--tone:var(--color-sky-500)]"),
};

const KIND_LOOKS = {
  server: look(ServerIcon, "[--tone:var(--color-violet-500)]"),
  terminal: look(SquareTerminalIcon, "[--tone:var(--color-teal-500)]"),
  chrome: look(ChromeIcon, "[--tone:var(--color-blue-500)]"),
  rest: look(WindowsIcon, "[--tone:var(--color-sky-400)]"),
} as const;

// Programs without a look of their own take these in turn, so neighbors stay apart.
const OTHER_PROGRAM_LOOKS = [
  look(AppWindowIcon, "[--tone:var(--color-rose-500)]"),
  look(AppWindowIcon, "[--tone:var(--color-indigo-400)]"),
  look(AppWindowIcon, "[--tone:var(--color-lime-500)]"),
  look(AppWindowIcon, "[--tone:var(--color-fuchsia-500)]"),
] as const;

function rowLook({ kind, name }: MemoryRow, index: number): RowLook {
  if (kind === "agent") {
    const driver = ProviderDriverKind.make(AGENTS[name]?.driver ?? name);
    return {
      icon: <ProviderInstanceIcon driverKind={driver} displayName={name} size="compact" />,
      toneStyle: { "--tone": providerLogoColor(driver) ?? "var(--foreground)" } as CSSProperties,
    };
  }
  if (kind !== "program") return KIND_LOOKS[kind];
  return (
    PROGRAM_LOOKS[name.toLowerCase()] ?? OTHER_PROGRAM_LOOKS[index % OTHER_PROGRAM_LOOKS.length]!
  );
}

/** What fills this computer's memory: one bar for all of it, then a row for each part. */
export function MemoryBreakdown({
  own,
  others,
  usedBytes,
  totalBytes,
  nearlyFull,
}: {
  readonly own: ReadonlyArray<MemoryRow>;
  readonly others: ReadonlyArray<MemoryRow>;
  readonly usedBytes: number;
  readonly totalBytes: number;
  readonly nearlyFull: boolean;
}) {
  const gt = useGT();
  const [pointed, setPointed] = useState<string | null>(null);
  const rows = [...own, ...others].map((row, index) => ({ ...row, look: rowLook(row, index) }));
  const largest = Math.max(1, ...rows.map(({ bytes }) => bytes));
  const used = formatFixed(usedBytes / GIGABYTE, 1);
  const total = formatFixed(totalBytes / GIGABYTE, 1);
  const free = formatFixed((totalBytes - usedBytes) / GIGABYTE, 1);
  const section = (sectionRows: typeof rows) => ({
    rows: sectionRows,
    largest,
    pointed,
    onPoint: setPointed,
  });
  return (
    <div className="flex flex-col gap-3 text-sm tabular-nums">
      <div className="flex flex-col gap-2">
        <p className="flex items-baseline justify-between gap-4 text-xs text-muted-foreground">
          <span>
            <span className="text-xl font-semibold tracking-tight text-foreground">{used}</span>{" "}
            {gt`of ${{ total }} GB`}
          </span>
          <span
            className={cn("font-medium", nearlyFull ? "text-error-foreground" : "text-success")}
          >
            {gt`${{ free }} GB free`}
          </span>
        </p>
        <div
          aria-hidden
          className="flex h-2.5 origin-left gap-px overflow-hidden rounded-full bg-muted-foreground/20 transition-transform duration-500 ease-out motion-reduce:transition-none starting:scale-x-0"
        >
          {rows.map((row) => (
            <span
              key={row.key}
              className={cn(
                "h-full bg-(--tone) transition-opacity",
                pointed !== null && pointed !== row.key && "opacity-25",
                row.look.toneClassName,
              )}
              style={{ ...row.look.toneStyle, width: `${(row.bytes / totalBytes) * 100}%` }}
              onPointerEnter={() => setPointed(row.key)}
              onPointerLeave={() => setPointed(null)}
            />
          ))}
        </div>
      </div>
      <MemorySection
        title="Slop Factory"
        icon={<FactoryIcon aria-hidden className="size-4 text-info" />}
        {...section(rows.slice(0, own.length))}
      />
      <MemorySection
        title={gt`Everything else`}
        icon={<LaptopIcon aria-hidden className="size-4 text-info" />}
        {...section(rows.slice(own.length))}
      />
    </div>
  );
}

function MemorySection({
  title,
  icon,
  rows,
  largest,
  pointed,
  onPoint,
}: {
  readonly title: string;
  readonly icon: ReactNode;
  readonly rows: ReadonlyArray<MemoryRow & { readonly look: RowLook }>;
  readonly largest: number;
  readonly pointed: string | null;
  readonly onPoint: (key: string | null) => void;
}) {
  const gt = useGT();
  const label = ({ kind, name }: MemoryRow) => {
    if (kind === "agent") return gt`${{ agent: AGENTS[name]?.label ?? name }} agents`;
    if (kind === "server") return gt`Server`;
    if (kind === "terminal") return gt`Terminals`;
    if (kind === "chrome") return gt`Chrome, with these windows`;
    if (kind === "rest") return gt`Windows and other programs`;
    if (name === "Memory Compression") return gt`Compressed memory`;
    if (name === "MsMpEng") return gt`Windows antivirus`;
    if (name === "svchost") return gt`Windows services`;
    if (name === "Taskmgr") return gt`Task Manager`;
    if (name === "explorer") return gt`File Explorer`;
    if (name === "Code") return gt`VS Code`;
    return name;
  };
  return (
    <section>
      <h3 className="flex items-center gap-2 border-b border-border pb-1.5 font-semibold">
        {icon}
        <span>{title}</span>
        <span className="ms-auto">
          {formatBytes(rows.reduce((total, { bytes }) => total + bytes, 0))}
        </span>
      </h3>
      <ul className="-mx-1.5 pt-1">
        {rows.map((row) => (
          <li
            key={row.key}
            className={cn(
              "flex items-center gap-2.5 rounded-md px-1.5 py-1 transition-colors",
              pointed === row.key && "bg-(--tone)/12",
              row.look.toneClassName,
            )}
            style={row.look.toneStyle}
            onPointerEnter={() => onPoint(row.key)}
            onPointerLeave={() => onPoint(null)}
          >
            <span className="flex size-6 shrink-0 items-center justify-center rounded-md bg-(--tone)/18 text-(--tone)">
              {row.look.icon}
            </span>
            <span className="flex min-w-0 flex-1 flex-col gap-1">
              <span className="flex justify-between gap-4 text-xs">
                <span className="truncate text-foreground/90">{label(row)}</span>
                <span className="shrink-0 font-medium text-muted-foreground">
                  {formatBytes(row.bytes)}
                </span>
              </span>
              <span aria-hidden className="h-1 overflow-hidden rounded-full bg-(--tone)/12">
                <span
                  className="block h-full min-w-1 origin-left rounded-full bg-(--tone) transition-transform duration-500 ease-out motion-reduce:transition-none starting:scale-x-0"
                  style={{ width: `${(row.bytes / largest) * 100}%` }}
                />
              </span>
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
