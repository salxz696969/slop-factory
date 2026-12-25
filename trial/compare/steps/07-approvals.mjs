// Approving, declining, and answering a question.
export default async ({ look, page, send, done, store, sleep, newThread }) => {
  await page
    .getByRole("button", { name: /^Permissions/ })
    .first()
    .click();
  await look("access-modes");
  await page
    .getByRole("menuitemradio", { name: /Supervised/i })
    .or(page.getByRole("option", { name: /Supervised/i }))
    .first()
    .click();
  await send("approve this please");
  await page.getByRole("button", { name: "More approval options" }).click();
  await look("approval");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Approve", exact: true }).click();
  await done();
  await send("approve this again");
  await page.getByRole("button", { name: "Decline" }).click();
  await done();
  await look("declined");
  store("approvals");
  await newThread();
  await send("ask a question");
  await page.getByRole("button", { name: /^Blue/ }).waitFor();
  await look("question");
  await page.getByRole("button", { name: /^Blue/ }).click();
  await sleep(1000);
  await done();
  await look("question-answered");
  store("question");
};
