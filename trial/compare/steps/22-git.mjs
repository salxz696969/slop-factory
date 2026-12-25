// The buttons for Git above a thread and in the panel for changes, and choosing another branch.
export const options = { alone: true };
export default async ({ it, look, page, openThread, sleep, log, newThread }) => {
  const { execFileSync } = await import("node:child_process");
  const branch = () =>
    execFileSync("git", ["branch", "--show-current"], { cwd: it.project, encoding: "utf8" }).trim();
  await openThread("use tools");
  await page.keyboard.press("Control+d");
  await sleep(1200);
  await look("git-buttons");
  await newThread();
  const branches = page.getByRole("combobox", { name: /^Branch/ });
  await branches.click();
  await sleep(900);
  await look("branches");
  await page.keyboard.type("made-up-branch", { delay: 20 });
  await sleep(700);
  await look("branch-new");
  await page
    .getByRole("option", { name: /made-up-branch/ })
    .first()
    .click();
  await sleep(1500);
  await look("branch-made");
  log("branch:", branch());
};
