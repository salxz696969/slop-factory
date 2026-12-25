// The changes of a project, with every choice of what to compare.
export default async ({ look, page, openThread, sleep }) => {
  await openThread("use tools");
  await page.keyboard.press("Control+d");
  await sleep(1200);
  await look("changes");
  await page.getByRole("button", { name: "Expand src/cart.ts" }).click();
  await look("changes-open");
  for (const scope of ["Uncommitted", "Latest turn", "Turn", "Commits"]) {
    await page.getByRole("button", { name: /^Diff scope/ }).click();
    await page
      .getByRole("menuitemradio", { name: new RegExp(`^${scope}`) })
      .or(page.getByRole("menuitem", { name: new RegExp(`^${scope}`) }))
      .first()
      .click();
    await sleep(900);
    await look(`changes-${scope}`);
    // Turn and Commits open another menu.
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await sleep(200);
  }
};
