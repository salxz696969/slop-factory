// A project with a place to push to: commit and push with the buttons of the app.
export const options = { alone: true };
export default async ({ it, look, page, openThread, sleep, log, reload }) => {
  const { execFileSync } = await import("node:child_process");
  const git = (...args) => execFileSync("git", args, { cwd: it.project, encoding: "utf8" }).trim();
  const remote = `${it.project}-remote.git`;
  execFileSync("git", ["init", "-q", "--bare", remote]);
  git("config", "user.name", "Test");
  git("config", "user.email", "test@example.com");
  git("remote", "add", "origin", remote);
  git("push", "-q", "-u", "origin", "HEAD");
  await reload();
  await sleep(2500);
  await openThread("use tools");
  await page.keyboard.press("Control+d");
  await sleep(2500);
  await look("remote-changes");
  const names = await page
    .getByRole("button")
    .evaluateAll((buttons) =>
      buttons.map((button) => button.getAttribute("aria-label") || button.textContent.trim()),
    );
  log(names.filter((name) => /commit|push|pull|git/i.test(name)));
  const commit = page.getByRole("button", { name: /^Commit/ });
  if (await commit.count()) {
    await commit.first().click();
    await sleep(1500);
    await look("commit-asked");
  }
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+Shift+p");
  await page.keyboard.type("commit", { delay: 20 });
  await sleep(800);
  await look("palette-commit");
};
