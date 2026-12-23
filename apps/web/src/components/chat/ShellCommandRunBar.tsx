import { useGT } from "gt-react";

import { Button } from "../ui/button";
import { Spinner } from "../ui/spinner";
import { ComposerBanner } from "./ComposerBanner";
import { useShellCommandRuns } from "./shellCommandRuns";

/** Tucked above the message box while a command started with `!` runs. */
export function ShellCommandRunBar({ composerKey }: { readonly composerKey: string }) {
  const gt = useGT();
  const run = useShellCommandRuns((state) => state.runs[composerKey]);
  if (!run) return null;
  return (
    <ComposerBanner.Attachment>
      <ComposerBanner.Root role="status">
        <ComposerBanner.Row>
          <ComposerBanner.Content className="gap-2">
            <Spinner className="size-3.5" />
            <span className="min-w-0 truncate font-mono text-xs">{`$ ${run.command}`}</span>
          </ComposerBanner.Content>
          <ComposerBanner.Actions className="flex-nowrap">
            <Button type="button" size="xs" variant="ghost" onClick={run.stop}>
              {gt`Stop`}
            </Button>
          </ComposerBanner.Actions>
        </ComposerBanner.Row>
      </ComposerBanner.Root>
    </ComposerBanner.Attachment>
  );
}
