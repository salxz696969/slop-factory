// A long thread, its older messages, and finding a word in it.
export default async ({ look, page, openThread, sleep }) => {
  await openThread("A long talk");
  await look("long");
  await page.getByRole("region", { name: "Conversation" }).hover();
  for (let turn = 0; turn < 50; turn += 1) {
    await page.mouse.wheel(0, -5000);
    await sleep(80);
  }
  await look("long-top");
  await page.keyboard.press("Control+f");
  await sleep(500);
  await page.keyboard.type("Step 9", { delay: 20 });
  await sleep(1200);
  await look("long-find");
};
