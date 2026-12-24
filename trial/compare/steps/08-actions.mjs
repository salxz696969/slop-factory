// What a person does with a thread. It changes the list that other steps look at.
export const options = { alone: true };
export default async ({ look, page, openThread, sleep, store }) => {
  const menu = async (thread, item) => {
    await page.getByRole("button", { name: `Thread actions for ${thread}` }).click();
    await page.getByRole("menuitem", { name: item }).first().click();
    await sleep(500);
  };
  await openThread("About hello there");
  await menu("About hello there", "Rename thread");
  await page.keyboard.press("Control+a");
  await page.keyboard.type("A new name");
  await page.keyboard.press("Enter");
  await sleep(800);
  await look("renamed", { list: true });
  await page.keyboard.press("Control+Alt+p");
  await sleep(500);
  await look("pinned", { list: true });
  await page.keyboard.press("Control+Alt+p");
  await sleep(500);
  await page.keyboard.press("Control+Shift+s");
  await sleep(800);
  await look("archived", { list: true });
  await page.keyboard.press("Control+z");
  await sleep(800);
  await look("brought-back", { list: true });
  await openThread("A new name");
  await menu("A new name", "Mark unread");
  await look("unread", { list: true });
  await openThread("A new name");
  store("actions");
  await menu("A new name", "Delete");
  await page.getByRole("button", { name: "Confirm" }).click();
  await sleep(1200);
  await look("deleted", { list: true });
};
