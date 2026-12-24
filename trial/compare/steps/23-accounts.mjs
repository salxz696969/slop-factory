// A second account of an agent, and the shortcuts the owner changed.
export const options = { alone: true };
export default async ({ it, look, page, send, done, store, sleep, reload }) => {
  const { readFileSync, writeFileSync } = await import("node:fs");
  const file = `${it.data}/settings.json`;
  const settings = JSON.parse(readFileSync(file, "utf8"));
  const { codex } = settings.providerInstances;
  settings.providerInstances.codex_work = { ...codex, displayName: "Codex at work" };
  writeFileSync(file, JSON.stringify(settings, null, 2));
  writeFileSync(
    `${it.data}/keybindings.json`,
    JSON.stringify([{ key: "mod+alt+k", command: "terminal.toggle" }]),
  );
  await sleep(4000);
  await reload();
  await sleep(2500);
  await page
    .getByRole("main")
    .getByRole("button", { name: /, (Low|Medium|High)$/ })
    .first()
    .click();
  await look("second-account");
  await page
    .getByRole("toolbar", { name: "Providers" })
    .getByRole("button", { name: "Codex at work" })
    .click();
  await page.getByRole("option", { name: /Luna/ }).first().click();
  await page.keyboard.press("Escape");
  await send("hello from work");
  await done();
  await look("second-account-answer");
  store("account");
  await page.keyboard.press("Control+Alt+k");
  await sleep(1500);
  await look("own-shortcut");
};
