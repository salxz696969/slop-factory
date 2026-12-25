// A new thread from a reply, and a side chat.
export default async ({ look, page, openThread, sleep, settle, send, done, store }) => {
  await openThread("ask a question");
  await page.getByRole("button", { name: "Fork from this response" }).last().click({ force: true });
  await sleep(1500);
  await settle();
  await look("forked");
  await send("hello fork");
  await done();
  await look("fork-goes-on");
  store("fork");
  await openThread("ask a question");
  await page.keyboard.press("Control+Alt+b");
  await page.getByRole("button", { name: "Side chat S" }).click();
  await sleep(1200);
  await look("side-chat");
};
