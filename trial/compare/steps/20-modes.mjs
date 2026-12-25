// Plan mode, an automatic title again, and unread and undo from the keyboard.
export default async ({ look, page, send, done, store, sleep, composer }) => {
  await composer.click();
  await page.keyboard.press("Control+Shift+a");
  await sleep(500);
  await look("mode-changed");
  await page.keyboard.press("Escape");
  await sleep(300);
  await page.keyboard.press("Escape");
  await send("hello plan");
  await done();
  await look("plan-answer");
  const title = page.getByRole("button", { name: /^Thread actions/ });
  await title.click();
  await page.getByRole("menuitem", { name: "Regenerate title" }).click();
  await sleep(2000);
  await look("title-again");
  await title.click();
  await page.getByRole("menuitem", { name: "Copy other" }).hover();
  await sleep(600);
  await look("copy-other");
  store("modes");
};
