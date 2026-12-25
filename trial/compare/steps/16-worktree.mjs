// A thread in a folder and on a branch of its own.
export default async ({ look, page, send, done, store, sleep }) => {
  await page.getByRole("combobox", { name: "Workspace" }).click();
  await page
    .getByRole("option", { name: /worktree/i })
    .or(page.getByRole("menuitemradio", { name: /worktree/i }))
    .first()
    .click();
  await look("new-worktree");
  await send("use tools");
  await sleep(2500);
  await done();
  await look("worktree-finished");
  store("worktree");
};
