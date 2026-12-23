import type { ContextWindowSnapshot } from "@t3tools/client-runtime/state/context-window";
import { useGT } from "gt-react";

import { useFormattingLocale } from "../../i18n/I18nProvider";
import { formatContextWindowTokens } from "../../lib/contextWindow";
import { UsageRing } from "../statusBar/UsageRing";
import { Tooltip, TooltipPopup, TooltipTrigger } from "../ui/tooltip";

/** How full the thread's context window is, beside the model name. */
export function ComposerContextRing({
  usage,
  size,
}: {
  readonly usage: ContextWindowSnapshot;
  readonly size: number;
}) {
  const gt = useGT();
  const locale = useFormattingLocale();
  if (usage.usedPercentage === null) return null;
  const percent = Math.round(usage.usedPercentage);
  const label = gt`Context: ${{ percent }}% used`;
  const maxTokens = usage.maxTokens ?? null;
  return (
    <Tooltip>
      <TooltipTrigger render={<span className="flex shrink-0 items-center" />}>
        <UsageRing usedPercent={usage.usedPercentage} label={label} size={size} />
      </TooltipTrigger>
      <TooltipPopup side="top">
        {maxTokens === null
          ? label
          : gt`${{ label }}, ${{ used: formatContextWindowTokens(usage.usedTokens, locale) }} of ${{ max: formatContextWindowTokens(maxTokens, locale) }} tokens`}
      </TooltipPopup>
    </Tooltip>
  );
}
