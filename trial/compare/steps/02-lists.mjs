// Projects and threads in their groups, the menus around them, and Settings.
export const options = { answers: true };
export default async ({ look, page, threads, openThread, sleep }) => {
  await threads.getByRole("button", { name: "Expand Archive" }).click();
  await look("list", { list: true });
  await openThread("ask a question");
  await page.getByRole("button", { name: "Thread actions for ask a question" }).click();
  await look("thread-menu");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Options for demo-shop" }).click();
  await look("project-menu");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+Shift+p");
  await sleep(500);
  await look("palette");
  await page.keyboard.type("word45", { delay: 20 });
  await sleep(1200);
  await look("palette-search");
};
