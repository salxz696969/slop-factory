// The menus of the message box, and the `!` command.
export default async ({ look, page, composer, sleep, done }) => {
  await composer.click();
  for (const [name, text] of [
    ["files", "@cart"],
    ["commands", "/"],
    ["skills", "$"],
  ]) {
    await page.keyboard.type(text, { delay: 30 });
    await sleep(900);
    await look(`menu-${name}`);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Control+a");
    await page.keyboard.press("Backspace");
  }
  await page.keyboard.type("!echo from-shell; ls", { delay: 10 });
  await page.keyboard.press("Enter");
  await sleep(1500);
  await done();
  await look("shell-command");
};
