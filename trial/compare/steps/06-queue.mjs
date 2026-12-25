// A message that waits for its turn.
export default async ({ look, page, send, done, store, sleep, composer }) => {
  await send("stream 60 80");
  await sleep(2500);
  await composer.click();
  await page.keyboard.type("queued one");
  await page.keyboard.press("Control+Enter");
  await sleep(500);
  await look("queued", { still: false });
  await done(25_000);
  await sleep(2000);
  await done();
  await look("queue-finished");
  store("queue");
};
