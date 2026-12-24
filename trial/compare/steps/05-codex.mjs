// A conversation with Codex: an answer, tools, an error, and the title that a model makes.
export default async ({ look, page, send, done, store }) => {
  await send("hello codex");
  await done();
  await look("codex-first");
  await send("use tools");
  await done();
  await page
    .getByRole("button", { name: /Worked for/ })
    .first()
    .click();
  await look("codex-tools");
  await send("give an error");
  await done();
  await look("codex-error");
  store("codex");
};
