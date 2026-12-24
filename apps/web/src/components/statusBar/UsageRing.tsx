import { cn } from "../../lib/utils";
import { ringColor } from "./statusBar.logic";

const BOX = 16;
const STROKE = 2;
const CIRCLE = { cx: BOX / 2, cy: BOX / 2, r: (BOX - STROKE) / 2, fill: "none" };

/** A small circle that fills as a limit is used, with the share used beside it. */
export function UsageRing({
  usedPercent,
  label,
  size = "sm",
}: {
  readonly usedPercent: number;
  readonly label: string;
  /** "control" matches the text and icons of the message box controls. */
  readonly size?: "sm" | "control";
}) {
  const used = Math.round(Math.min(100, Math.max(0, usedPercent)));
  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center gap-1.5 tabular-nums",
        size === "control" ? "text-base font-medium sm:text-sm" : "text-xs",
      )}
    >
      <svg
        viewBox={`0 0 ${BOX} ${BOX}`}
        role="img"
        aria-label={label}
        className={cn("shrink-0", size === "control" ? "size-4.5 sm:size-4" : "size-4")}
      >
        <circle {...CIRCLE} strokeWidth={STROKE} className="stroke-foreground/15" />
        {used > 0 ? (
          <circle
            {...CIRCLE}
            stroke={ringColor(used)}
            strokeWidth={STROKE}
            strokeLinecap="round"
            pathLength="100"
            strokeDasharray={`${used} 100`}
            transform={`rotate(-90 ${BOX / 2} ${BOX / 2})`}
          />
        ) : null}
      </svg>
      <span aria-hidden="true">{`${used}%`}</span>
    </span>
  );
}
