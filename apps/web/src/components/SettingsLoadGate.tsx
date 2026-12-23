import { useGT } from "gt-react";
import type { ReactNode } from "react";

import {
  ensureClientSettingsHydrated,
  useClientSettingsHydrationStatus,
} from "../hooks/useSettings";
import { Button } from "./ui/button";
import { RefreshIcon } from "./ui/refresh-icon";

/** Holds the app back until the saved settings load, so defaults never show or overwrite them. */
export function SettingsLoadGate({ children }: { readonly children: ReactNode }) {
  const gt = useGT();
  const status = useClientSettingsHydrationStatus();
  if (status === "ready") return children;
  if (status !== "failed" && status !== "retrying") return null;
  const retrying = status === "retrying";
  return (
    <main className="flex h-dvh min-h-0 items-center justify-center bg-background px-6 text-foreground">
      <div className="flex max-w-sm flex-col items-center text-center">
        <h1 className="text-lg font-semibold">{gt`Could not read settings`}</h1>
        <p className="mt-2 text-sm text-muted-foreground">
          {gt`Your saved settings could not be loaded.`}
        </p>
        <Button
          className="mt-5"
          size="sm"
          variant="outline"
          disabled={retrying}
          onClick={() => void ensureClientSettingsHydrated().catch(() => undefined)}
        >
          <RefreshIcon refreshing={retrying} />
          {gt`Retry`}
        </Button>
      </div>
    </main>
  );
}
