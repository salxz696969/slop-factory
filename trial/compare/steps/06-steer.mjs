// Another message while a reply runs, and stopping one.
export default async ({ look, page, send, done, store, sleep }) => {
  await send("be slow");
  await sleep(3000);
  await send("look here please");
  await sleep(1200);
  await done(30_000);
  await look("steered");
  store("steer");
  await send("be slow");
  await sleep(3000);
  await page
    .getByRole("button", { name: /^(Stop|Interrupt)/ })
    .first()
    .click();
  await done();
  await send("hello again");
  await done();
  await look("stopped-goes-on");
};
