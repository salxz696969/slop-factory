// "My laptop": a thread that belongs to no project, with its own folder.
export const options = { project: "My laptop" };
export default async ({ look, page, send, done, store, sleep }) => {
  await look("laptop");
  await send("use tools");
  await done();
  await look("laptop-tools");
  store("laptop");
  await page.keyboard.press("Control+Alt+b");
  await page.getByRole("button", { name: "Files F" }).click();
  await sleep(1000);
  await look("laptop-files");
  await page.keyboard.press("Control+j");
  await sleep(1500);
  await look("laptop-terminal");
};
