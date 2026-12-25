// Changes settings, so nothing else runs next to it.
export const options = { alone: true };
export default async ({ it, look, page, sleep, log, reload }) => {
  const settings = page.getByRole("dialog", { name: "Settings" });
  const name = settings.getByRole("textbox", { name: "Display name" });
  await page.getByRole("button", { name: "Settings" }).first().click();
  await name.waitFor();
  await look("settings");
  await name.fill("My Codex");
  await page.keyboard.press("Tab");
  await sleep(1000);
  await look("settings-name");
  await settings.getByRole("switch", { name: "Enable Claude" }).click();
  await sleep(1500);
  await look("settings-claude-off");
  await settings.getByRole("switch", { name: "Enable Claude" }).click();
  await sleep(1500);
  await reload();
  await sleep(2500);
  await look("settings-after-reload");
  const { readFileSync } = await import("node:fs");
  log(
    "settings.json",
    JSON.parse(readFileSync(`${it.data}/settings.json`, "utf8")).providerInstances,
  );
};
