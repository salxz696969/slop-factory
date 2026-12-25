// Going back to an earlier message, without and with the files of that moment.
export const options = { alone: true };
export default async ({ it, look, page, send, done, store, sleep, pickModel, log }) => {
  const { globSync } = await import("node:fs");
  // Files only go back in a folder that no other thread uses, so in a worktree.
  const made = () => globSync(`${it.home}/worktrees/demo-shop/*/standin.txt`).length;
  await page.getByRole("combobox", { name: "Workspace" }).click();
  await page
    .getByRole("option", { name: /worktree/i })
    .or(page.getByRole("menuitemradio", { name: /worktree/i }))
    .first()
    .click();
  const before = made();
  await pickModel("Claude", /Sonnet 5.6/);
  await send("hello first");
  await sleep(1500);
  await done();
  await send("use tools");
  await done();
  log("the file is there after the reply:", made() - before);
  const goBack = async (button) => {
    await page.getByRole("button", { name: "Edit from here" }).last().click({ force: true });
    await page.getByRole("button", { name: button }).click();
    await sleep(2500);
  };
  await goBack("Revert files too");
  await look("edit-with-files");
  log("and after going back:", made() - before);
  await page.locator("[contenteditable=true]").first().click();
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Delete");
  await send("hello changed");
  await done();
  await look("edit-goes-on");
  await goBack("Revert and keep changes");
  await look("edit-without-files");
  store("edit");
};
