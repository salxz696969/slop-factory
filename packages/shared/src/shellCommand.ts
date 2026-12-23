import * as Schema from "effect/Schema";

export const SHELL_COMMAND_PATH = "/api/shell-command";
export const SHELL_COMMAND_TIMEOUT_MINUTES = 10;

export const ShellCommandRequest = Schema.Struct({
  cwd: Schema.String,
  command: Schema.String,
});
export type ShellCommandRequest = typeof ShellCommandRequest.Type;

export const ShellCommandResult = Schema.Struct({
  output: Schema.String,
  /** Null when the command was stopped at the time limit. */
  exitCode: Schema.NullOr(Schema.Int),
});
export type ShellCommandResult = typeof ShellCommandResult.Type;

const OUTPUT_HEAD_CHARS = 10_000;
const OUTPUT_TAIL_CHARS = 20_000;

/** Keeps the start and, because errors come last, more of the end. */
export function limitShellOutput(output: string): string {
  const omitted = output.length - OUTPUT_HEAD_CHARS - OUTPUT_TAIL_CHARS;
  if (omitted <= 0) return output;
  return `${output.slice(0, OUTPUT_HEAD_CHARS)}\n[… ${omitted} characters left out …]\n${output.slice(-OUTPUT_TAIL_CHARS)}`;
}

export function isShellCommandPrompt(prompt: string): boolean {
  return prompt.trimStart().startsWith("!");
}

/** The command in a message that starts with `!`, or null when the message is ordinary text. */
export function parseShellCommandPrompt(prompt: string): string | null {
  return isShellCommandPrompt(prompt) ? prompt.trimStart().slice(1).trim() : null;
}

const INTRO = "I ran this command:";

function fenceFor(text: string): string {
  const longest = Math.max(0, ...Array.from(text.matchAll(/`+/g), ([run]) => run.length));
  return "`".repeat(Math.max(3, longest + 1));
}

function describeEnd(exitCode: number | null): string {
  if (exitCode === null) return `It was stopped after ${SHELL_COMMAND_TIMEOUT_MINUTES} minutes`;
  return exitCode === 0 ? "It finished" : `It failed with exit code ${exitCode}`;
}

/** Plain Markdown, so the phone app and every agent can read it. */
export function formatShellCommandMessage(command: string, result: ShellCommandResult): string {
  const commandFence = fenceFor(command);
  const intro = `${INTRO}\n\n${commandFence}sh\n${command}\n${commandFence}\n\n${describeEnd(result.exitCode)}`;
  if (result.output === "") return `${intro} without output.`;
  const outputFence = fenceFor(result.output);
  return `${intro}. Output:\n\n${outputFence}text\n${result.output}\n${outputFence}`;
}

const MESSAGE_PATTERN =
  /^I ran this command:\n\n(`{3,})sh\n([\s\S]*?)\n\1\n\n(It finished|It failed with exit code (-?\d+)|It was stopped after \d+ minutes)(?: without output\.|\. Output:\n\n(`{3,})text\n([\s\S]*)\n\5)$/;

export function parseShellCommandMessage(
  text: string,
): ({ readonly command: string } & ShellCommandResult) | null {
  if (!text.startsWith(INTRO)) return null;
  const match = MESSAGE_PATTERN.exec(text.trim());
  if (!match) return null;
  const [, , command = "", end = "", code, , output = ""] = match;
  return {
    command,
    output,
    exitCode: code !== undefined ? Number(code) : end === "It finished" ? 0 : null,
  };
}
