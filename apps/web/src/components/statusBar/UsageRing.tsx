import { ringColor } from "./statusBar.logic";

/** A circle that fills as a limit is used, with the share used in the middle. */
export function UsageRing({
  usedPercent,
  label,
  size,
}: {
  readonly usedPercent: number;
  readonly label: string;
  readonly size: number;
}) {
  const used = Math.round(Math.min(100, Math.max(0, usedPercent)));
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 32 32"
      role="img"
      aria-label={label}
      className="shrink-0"
    >
      <circle
        cx="16"
        cy="16"
        r="13.5"
        fill="none"
        strokeWidth="3"
        className="stroke-muted-foreground/25"
      />
      {used > 0 ? (
        <circle
          cx="16"
          cy="16"
          r="13.5"
          fill="none"
          stroke={ringColor(used)}
          strokeWidth="3"
          strokeLinecap="round"
          pathLength="100"
          strokeDasharray={`${used} 100`}
          transform="rotate(-90 16 16)"
        />
      ) : null}
      <text
        x="16"
        y="19.2"
        textAnchor="middle"
        fontSize={used === 100 ? 8.5 : 9.5}
        fontWeight="600"
        className="fill-foreground"
      >
        {`${used}%`}
      </text>
    </svg>
  );
}
