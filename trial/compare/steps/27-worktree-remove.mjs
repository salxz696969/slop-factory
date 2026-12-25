// Deleting a thread that has a worktree of its own, together with the worktree.
import * as NodeFS from "node:fs";

export const options = { alone: true };
export default async ({ it, look, page, send, done, sleep, log }) => {
  const folders = () => NodeFS.globSync(`${it.home}/worktrees/demo-shop/*`).length;
  await page.getByRole("combobox", { name: "Workspace" }).click();
  await page
    .getByRole("option", { name: /worktree/i })
    .or(page.getByRole("menuitemradio", { name: /worktree/i }))
    .first()
    .click();
  const before = folders();
  await send("hello for now");
  await sleep(1500);
  await done();
  log("a new folder:", folders() - before);
  await page.getByRole("button", { name: /^Thread actions/ }).click();
  await page.getByRole("menuitem", { name: "Delete" }).first().click();
  await sleep(800);
  await look("remove-asked");
  for (let asked = 0; asked < 2; asked += 1) {
    const yes = page.getByRole("button", { name: /^(Confirm|Delete)/ });
    if (!(await yes.count())) break;
    await yes.last().click();
    await sleep(2000);
    await look(`remove-${asked}`, { list: true });
  }
  log("folders left:", folders() - before);
};
