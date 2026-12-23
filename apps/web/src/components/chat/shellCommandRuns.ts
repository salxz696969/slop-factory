import { runEnvironmentShellCommand } from "@t3tools/client-runtime/state/shell-command";
import type { EnvironmentId } from "@t3tools/contracts";
import type { ShellCommandResult } from "@t3tools/shared/shellCommand";
import { create } from "zustand";

import { runEnvironmentSpeech as runInEnvironment } from "../../speech/runEnvironmentSpeech";
import { readPreparedConnection } from "../../state/session";

interface ShellCommandRun {
  readonly command: string;
  readonly stop: () => void;
}

/** Commands started with `!`, by composer. They keep running while another thread is open. */
export const useShellCommandRuns = create<{
  readonly runs: Readonly<Record<string, ShellCommandRun>>;
}>(() => ({ runs: {} }));

/** Resolves to null when the user stopped the command. */
export async function runShellCommand(input: {
  readonly composerKey: string;
  readonly environmentId: EnvironmentId;
  readonly cwd: string;
  readonly command: string;
}): Promise<ShellCommandResult | null> {
  const prepared = readPreparedConnection(input.environmentId);
  if (!prepared) throw new Error("The environment is not connected.");
  const controller = new AbortController();
  useShellCommandRuns.setState(({ runs }) => ({
    runs: {
      ...runs,
      [input.composerKey]: { command: input.command, stop: () => controller.abort() },
    },
  }));
  try {
    return await runInEnvironment(
      runEnvironmentShellCommand(prepared, { cwd: input.cwd, command: input.command }),
      { signal: controller.signal },
    );
  } catch (error) {
    if (controller.signal.aborted) return null;
    throw error;
  } finally {
    useShellCommandRuns.setState(({ runs }) => {
      const { [input.composerKey]: _finished, ...others } = runs;
      return { runs: others };
    });
  }
}
