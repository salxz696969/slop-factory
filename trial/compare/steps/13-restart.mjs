// Stops the servers in the middle of a reply: once in the normal way and once by force.
export const options = { alone: true };
export default async (tools) => {
  const { look, page, send, done, store, sleep, restart, newThread, pickModel } = tools;
  // The first words are stored a moment after they are shown.
  const words = async () => {
    await page
      .getByText(/word10\b/)
      .last()
      .waitFor({ timeout: 20_000 });
    await sleep(700);
  };
  await send("be slow");
  await words();
  await restart("SIGTERM");
  await sleep(4000);
  await look("after-stop", { list: true });
  await done(30_000);
  await send("hello after the stop");
  await done();
  await look("after-stop-goes-on", { list: true });
  store("stopped");
  await newThread();
  await pickModel("Claude", /Sonnet 5.6/);
  await send("be slow");
  await words();
  await restart("SIGKILL");
  await sleep(4000);
  await look("after-kill", { list: true });
  await done(30_000);
  await send("hello after the kill");
  await done();
  await look("after-kill-goes-on", { list: true });
  store("killed");
};
