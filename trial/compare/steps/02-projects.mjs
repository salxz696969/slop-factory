// Adds a folder as a project, gives it an icon and removes it again.
export const options = { alone: true };
export default async ({ it, look, page, sleep }) => {
  await page.getByRole("button", { name: "Add a project to this window" }).click();
  await page.getByRole("menuitem", { name: "New project…" }).click();
  await page.getByRole("option", { name: /Local folder/ }).click();
  await sleep(800);
  await page.keyboard.press("Control+a");
  await page.keyboard.type(`${it.other}/`, { delay: 5 });
  await sleep(1200);
  await look("folder-chosen");
  await page.keyboard.press("Control+Enter");
  await sleep(2500);
  await look("project-added", { list: true });
  await page.getByRole("button", { name: "Add a project to this window" }).click();
  const known = page.getByRole("menuitem", { name: "empty-folder" });
  if (await known.count()) await known.click();
  else await page.keyboard.press("Escape");
  await sleep(800);
  await look("project-open", { list: true });
  await page.getByRole("button", { name: "Options for empty-folder" }).click();
  await page.getByRole("menuitem", { name: "Remove project" }).click();
  await sleep(800);
  await look("project-remove-asked");
  await page.getByRole("alertdialog").getByRole("button").last().click();
  await sleep(1500);
  await look("project-removed", { list: true });
};
