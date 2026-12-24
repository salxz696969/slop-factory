import { T } from "gt-react";
import type { ComponentProps } from "react";
import { ExternalLinkIcon } from "lucide-react";
import { CHATGPT_USAGE_URL } from "@t3tools/shared/usageLimits";
import { Button } from "../ui/button";

export function ChatGptUsageButton(props: Omit<ComponentProps<typeof Button>, "onClick">) {
  return (
    <Button
      variant="ghost-muted"
      size="sm"
      {...props}
      onClick={() => window.open(CHATGPT_USAGE_URL, "_blank", "noopener,noreferrer")}
    >
      <T>Manage usage</T>
      <ExternalLinkIcon className="size-3.5" aria-hidden="true" />
    </Button>
  );
}
