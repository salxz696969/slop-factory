// The same thread goes on with the other agent, and comes back.
export default async ({ look, send, done, store, pickModel }) => {
  await send("hello codex");
  await done();
  await pickModel("Claude", /Sonnet 5.6/);
  await look("switch-chosen");
  await send("now you");
  await done();
  await look("switch-claude");
  await pickModel("Codex", /Luna/);
  await send("and you again");
  await done();
  await look("switch-back");
  store("switch");
};
