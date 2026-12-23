import { describe, expect, it } from "vite-plus/test";

import {
  formatShellCommandMessage,
  limitShellOutput,
  parseShellCommandMessage,
  parseShellCommandPrompt,
} from "./shellCommand.ts";

describe("shell command messages", () => {
  it.each([
    ["npm test", { output: "\n> shop@1.0.0 test\nok", exitCode: 0 }],
    ["cat README.md\npwd", { output: "```sh\nnpm i\n```\n````", exitCode: 0 }],
    ["echo '```'", { output: "", exitCode: 0 }],
    ["false", { output: "", exitCode: 1 }],
    ["npm run dev", { output: "", exitCode: null }],
  ])("reads back %s", (command, result) => {
    expect(parseShellCommandMessage(formatShellCommandMessage(command, result))).toEqual({
      command,
      ...result,
    });
  });

  it("leaves ordinary messages alone", () => {
    expect(parseShellCommandMessage("I ran this command: npm test. It broke.")).toBeNull();
    expect(parseShellCommandPrompt("Fix this! Now")).toBeNull();
    expect(parseShellCommandPrompt("! git status ")).toBe("git status");
  });

  it("keeps both ends of long output", () => {
    const limited = limitShellOutput(`first${"x".repeat(100_000)}last`);
    expect(limited.startsWith("first")).toBe(true);
    expect(limited.endsWith("last")).toBe(true);
    expect(limited.length).toBeLessThan(31_000);
  });
});
