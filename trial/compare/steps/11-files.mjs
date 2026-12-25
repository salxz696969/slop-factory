// The file viewer.
export default async ({ look, page, sleep }) => {
  await page.keyboard.press("Control+Alt+b");
  await page.getByRole("button", { name: "Files F" }).click();
  await sleep(800);
  await page.getByRole("button", { name: "Expand all folders" }).click();
  await look("files");
  for (const name of [
    "README.md",
    "notes.txt",
    "package.json",
    "logo.png",
    "order.pdf",
    "cart.ts",
  ]) {
    await page.getByRole("treeitem", { name, exact: true }).click();
    await sleep(1200);
    await look(`file-${name}`);
  }
  await page.keyboard.press("Control+p");
  await sleep(300);
  await page.keyboard.type("cart", { delay: 20 });
  await sleep(700);
  await look("file-picker");
};
