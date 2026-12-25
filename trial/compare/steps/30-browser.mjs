// Opening the in-app browser from the panel on the right, on a page of this computer.
import * as NodeHttp from "node:http";

export const options = { alone: true };
export default async ({ look, page, openThread, sleep, log }) => {
  const site = NodeHttp.createServer((_, answer) => {
    answer.setHeader("content-type", "text/html");
    answer.end("<title>Made-up shop</title><h1>Tea 3</h1>");
  });
  await new Promise((resolve) => site.listen(0, "127.0.0.1", resolve));
  await openThread("ask a question");
  await page.keyboard.press("Control+Alt+b");
  await sleep(1200);
  await look("browser-panel");
  const open = page.getByRole("button", { name: /^Browser/ }).first();
  log("the button can be clicked:", (await open.count()) > 0 && (await open.isEnabled()));
  if ((await open.count()) && (await open.isEnabled())) {
    await open.click();
    await sleep(3000);
    await look("browser-open");
    const address = page.getByRole("textbox", { name: /address|url/i }).first();
    if (await address.count()) {
      await address.fill(`http://127.0.0.1:${site.address().port}/`);
      await page.keyboard.press("Enter");
      await sleep(6000);
      await look("browser-page");
    }
  }
  site.closeAllConnections();
  site.close();
};
