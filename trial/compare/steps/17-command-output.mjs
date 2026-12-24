// What a stopped reply, an open tool call and a second window show.
export default async ({ it, look, page, openThread, sleep, send, done, context = it.context }) => {
  await openThread("use tools");
  await page
    .getByRole("button", { name: /Worked for/ })
    .first()
    .click();
  await sleep(500);
  for (const group of await page.getByRole("button", { name: /^Ran \d+ command/ }).all()) {
    await group.click();
    await sleep(500);
  }
  await look("tool-group");
  const item = page
    .getByRole("region", { name: "Activity" })
    .getByRole("button", { name: /ls|npm|standin/ });
  for (let index = 0; index < Math.min(await item.count(), 3); index += 1) {
    await item.nth(index).click();
    await sleep(700);
    await look(`tool-${index}`);
  }
  // A reply that is on its way when a second window opens the same thread.
  await send("stream 80 80");
  await sleep(2000);
  const second = await context.newPage();
  await second.goto(page.url());
  await second.getByText("finished.").last().waitFor({ timeout: 30_000 });
  await done();
  await look("second-window");
};
