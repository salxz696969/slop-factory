// Going back to an earlier message, with the files of that moment.
export default async ({ it, look, page, send, done, store, sleep, pickModel, log }) => {
  const { existsSync } = await import("node:fs");
  await pickModel("Claude", /Sonnet 5.6/);
  await send("hello first");
  await done();
  await send("hello second");
  await done();
  await page.getByRole("button", { name: "Edit from here" }).last().click({ force: true });
  await sleep(800);
  await look("edit-asked");
  await page.keyboard.press("Control+a");
  await page.keyboard.type("hello changed");
  await page.keyboard.press("Enter");
  await sleep(800);
  await look("edit-sent", { still: false });
  const sure = page.getByRole("alertdialog").getByRole("button").last();
  if (await sure.count()) await sure.click();
  await sleep(1500);
  await done();
  await look("edit-finished");
  store("edit");
  log("standin.txt", existsSync(`${it.project}/standin.txt`));
};
