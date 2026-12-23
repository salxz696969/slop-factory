import type {
  EnvironmentId,
  ProviderInstanceId,
  UsageLimitSourceSnapshots,
} from "@t3tools/contracts";
import { create } from "zustand";

export interface OpenThreadUsage {
  readonly environmentId: EnvironmentId;
  readonly providerInstanceId: ProviderInstanceId;
  readonly model: string | null;
  readonly sources: UsageLimitSourceSnapshots;
}

/** Whose plan usage the bottom bar shows: the agent of the last thread shown in this window. */
export const useOpenThreadUsageStore = create<{
  readonly usage: OpenThreadUsage | null;
  readonly show: (usage: OpenThreadUsage) => void;
}>((set) => ({
  usage: null,
  show: (usage) => set({ usage }),
}));
