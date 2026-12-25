import { describe, expect, it } from "vite-plus/test";

import { resolveWizardNavigation, withOwnSignInFolder } from "./AddProviderInstanceDialog.logic";

describe("resolveWizardNavigation", () => {
  const invalidId = { instanceIdError: "Instance ID is required." };

  // regression: #2813 the wizard advanced past an invalid instance id
  it("blocks Next from Identity to Config while the instance id is invalid", () => {
    expect(resolveWizardNavigation(1, 2, 3, invalidId)).toEqual({
      kind: "blocked",
      step: 1,
      error: "Instance ID is required.",
    });
  });
});

describe("withOwnSignInFolder", () => {
  it.each([
    ["claudeAgent", { homePath: "~/.claude_work" }, undefined],
    ["codex", { homePath: "~/.codex_work" }, undefined],
    ["codex", { shadowHomePath: "~/.codex_work" }, undefined],
    ["codex", {}, new Set(["shadowHomePath"])],
    ["claudeAgent", {}, new Set(["homePath"])],
    ["antigravity", {}, undefined],
  ])("keeps a chosen or locked %s folder %j", (driver, config, locked) => {
    expect(withOwnSignInFolder(driver, config, "work", locked)).toEqual(config);
  });
});
