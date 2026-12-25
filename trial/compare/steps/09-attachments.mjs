// A picture and a text file with a message.
export default async ({ it, look, page, send, done, store, sleep }) => {
  await page
    .locator("input[type=file]")
    .first()
    .setInputFiles([`${it.project}/docs/logo.png`, `${it.project}/notes.txt`]);
  await sleep(1200);
  await look("attached");
  await send("see the picture");
  await done();
  await look("attachments-sent");
  store("attachments");
  await page
    .getByRole("button", { name: /^Preview/ })
    .first()
    .click();
  await sleep(700);
  await look("attachment-open");
};
