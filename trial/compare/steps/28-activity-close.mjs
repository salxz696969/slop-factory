// What a person did in the last moment before closing a window is still in the activity log.
// It uses another shortcut than `23-accounts`, which changes the one of the terminal.
import * as NodeFS from "node:fs";

export const options = { alone: true };
export default async ({ it, page, openThread, openWindow, sleep, log }) => {
  const toggles = () => {
    const [month] = NodeFS.readdirSync(`${it.data}/activity`);
    return (
      NodeFS.readFileSync(`${it.data}/activity/${month}`, "utf8").split('"rightPanel.toggle"')
        .length - 1
    );
  };
  await openThread("ask a question");
  await page.keyboard.press("Control+Alt+b");
  await sleep(6000);
  const before = toggles();
  for (let count = 0; count < 5; count += 1) {
    const window = await openWindow();
    await window.goto(page.url());
    await window.locator("[contenteditable=true]").first().click({ timeout: 45_000 });
    await window.keyboard.press("Control+Alt+b");
    await sleep(300);
    await window.close();
    await sleep(700);
  }
  log("kept of 5:", toggles() - before);
};
