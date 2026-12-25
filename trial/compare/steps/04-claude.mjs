// A conversation with Claude: tools, a to-do list, a reached limit, a program that ends by itself.
export default async ({ look, page, pickModel, send, done, store, sleep }) => {
  await pickModel("Claude", /Sonnet 5.6/);
  await send("use tools");
  await done();
  await page
    .getByRole("button", { name: /Worked for/ })
    .first()
    .click();
  await look("claude-tools");
  await send("make a todo");
  await done();
  await look("claude-todo");
  await send("hit the limit");
  await done();
  await send("please die");
  await sleep(1500);
  await done();
  await look("claude-end");
  store("claude");
};
